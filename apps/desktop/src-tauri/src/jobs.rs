//! Per-job runtime registry candidate. Does not itself perform file I/O.
//! The calling adapter MUST declare every read/write namespace (including staging
//! and dynamic keep-both destinations), validate permissions, and revalidate
//! filesystem identity/paths immediately before I/O and before publication.
//! These are IN-PROCESS cooperative locks, not protection from external programs.

use fluxzip_core::CancelToken;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

const MAX_JOBS: usize = 256;
const MAX_RESOURCES: usize = 64;
const JS_MAX: u64 = 9_007_199_254_740_991;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Phase {
    Queued, Running, Paused, Verifying, Committing, Done, Failed, Cancelled,
}

impl Phase {
    fn active(self) -> bool {
        matches!(self, Self::Running | Self::Paused | Self::Verifying | Self::Committing)
    }
    fn terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct JobSnapshot {
    pub id: String,
    pub seq: u32,
    pub phase: Phase,
    pub bytes: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Read, Write,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resource {
    access: Access,
    scope: Scope,
    origin: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Scope {
    // All opaque/native providers conflict with any active write, including
    // local paths. Never compare unverified SAF or network path strings.
    Global,
    #[cfg(unix)]
    Local {
        path: PathBuf,
        identity: (u64, u64),
        ancestors: Vec<(u64, u64)>,
    },
}

impl Resource {
    pub(crate) fn opaque(access: Access) -> Self {
        Self { access, scope: Scope::Global, origin: None }
    }

    /// Resolve BEFORE registry access; strict absolute paths only.
    /// For a nonexistent single leaf, claim the entire existing parent namespace.
    /// An adapter that may create an arbitrary filename must explicitly declare
    /// that parent namespace even if its planned destination already exists.
    pub(crate) fn local(path: &Path, access: Access) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "absolute path required"));
        }
        let canonical = match fs::canonicalize(path) {
            Ok(p) => p,
            Err(e) if e.kind() == io::ErrorKind::NotFound
                && access == Access::Write
                && matches!(fs::symlink_metadata(path), Err(ref error) if error.kind() == io::ErrorKind::NotFound)
                && path.file_name().is_some() =>
            {
                let parent = path.parent().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "destination parent missing")
                })?;
                let parent = fs::canonicalize(parent)?;
                if !fs::metadata(&parent)?.is_dir() {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "destination parent is not a directory"));
                }
                parent
            },
            Err(e) => return Err(e),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let metadata = fs::metadata(&canonical)?;
            let identity = (metadata.dev(), metadata.ino());
            let mut ancestors = Vec::new();
            for parent in canonical.ancestors().skip(1) {
                let metadata = fs::metadata(parent)?;
                ancestors.push((metadata.dev(), metadata.ino()));
            }
            // Conservative when native identity is not available (e.g. a provider
            // reports an unusable inode): serialize rather than miss an alias.
            if identity.1 == 0 || ancestors.iter().any(|id| id.1 == 0) {
                return Ok(Self { access, scope: Scope::Global, origin: Some(path.to_path_buf()) });
            }
            Ok(Self { access, scope: Scope::Local { path: canonical, identity, ancestors }, origin: Some(path.to_path_buf()) })
        }
        #[cfg(not(unix))]
        {
            // Windows native file IDs/reparse points/volume case semantics
            // require a platform adapter. Until verified, serialize writes.
            let _ = canonical;
            Ok(Self { access, scope: Scope::Global, origin: Some(path.to_path_buf()) })
        }
    }

    fn refresh(&self) -> io::Result<Self> {
        match &self.origin { Some(path) => Self::local(path, self.access), None => Ok(self.clone()) }
    }

    fn conflicts(&self, other: &Self) -> bool {
        if self.access == Access::Read && other.access == Access::Read { return false; }
        match (&self.scope, &other.scope) {
            (Scope::Global, _) | (_, Scope::Global) => true,
            #[cfg(unix)]
            (Scope::Local { path: a, identity: ai, ancestors: aa },
             Scope::Local { path: b, identity: bi, ancestors: ba }) => {
                a.starts_with(b) || b.starts_with(a) || ai == bi ||
                    aa.contains(bi) || ba.contains(ai)
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JobError {
    Missing,
    Busy,
    Capacity,
    InvalidResources,
    StaleResources,
    InvalidProgress,
    InvalidPhase,
    Cancelled,
    TooLate,
    Poisoned,
    SequenceExhausted,
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self)
    }
}
impl std::error::Error for JobError {}

type Result<T> = std::result::Result<T, JobError>;

struct Entry {
    snapshot: JobSnapshot,
    resources: Vec<Resource>,
    cancel: CancelToken,
    pause_requested: bool,
}

impl Entry {
    fn bump(&mut self) -> Result<()> {
        self.snapshot.seq = self.snapshot.seq.checked_add(1).ok_or(JobError::SequenceExhausted)?;
        Ok(())
    }

    fn change_phase(&mut self, phase: Phase) -> Result<()> {
        self.bump()?;
        self.snapshot.phase = phase;
        Ok(())
    }

    fn terminal(&mut self, phase: Phase) -> Result<()> {
        // Even a theoretical sequence overflow must not leak held locks.
        let result = self.bump();
        self.snapshot.phase = phase;
        self.resources.clear();
        self.pause_requested = false;
        result
    }
}

#[derive(Default)]
struct RegistryState {
    next_id: u64,
    // Any worker start or terminal release invalidates off-lock resolution.
    generation: u64,
    jobs: BTreeMap<String, Entry>,
}

/// Register before connecting a Tauri progress channel. Start only after the
/// receiver is ready. Snapshots contain no paths, credentials or other input.
#[derive(Default)]
pub(crate) struct JobRegistry {
    state: Mutex<RegistryState>,
    changed: Condvar,
}

impl JobRegistry {
    fn state(&self) -> Result<MutexGuard<'_, RegistryState>> {
        self.state.lock().map_err(|_| JobError::Poisoned)
    }

    pub(crate) fn register(&self, resources: Vec<Resource>, total: Option<u64>) -> Result<JobSnapshot> {
        if resources.is_empty() || resources.len() > MAX_RESOURCES {
            return Err(JobError::InvalidResources);
        }
        if total.is_some_and(|n| n > JS_MAX) { return Err(JobError::InvalidProgress); }
        let mut state = self.state()?;
        if state.jobs.len() >= MAX_JOBS { return Err(JobError::Capacity); }
        state.next_id = state.next_id.checked_add(1).ok_or(JobError::Capacity)?;
        let snapshot = JobSnapshot {
            id: state.next_id.to_string(), seq: 0, phase: Phase::Queued, bytes: 0, total,
        };
        state.jobs.insert(snapshot.id.clone(), Entry {
            snapshot: snapshot.clone(), resources, cancel: CancelToken::new(), pause_requested: false,
        });
        Ok(snapshot)
    }

    pub(crate) fn snapshot(&self, id: &str) -> Result<JobSnapshot> {
        let state = self.state()?;
        Ok(state.jobs.get(id).ok_or(JobError::Missing)?.snapshot.clone())
    }

    pub(crate) fn try_start(self: &Arc<Self>, id: &str) -> Result<JobLease> {
        // Canonicalization/metadata may block. Capture immutable queued claims
        // and active-set generation, release mutex, refresh every path, then
        // atomically compare both claims and generation before acquiring locks.
        let (original, generation) = {
            let state = self.state()?;
            let candidate = state.jobs.get(id).ok_or(JobError::Missing)?;
            if candidate.snapshot.phase != Phase::Queued { return Err(JobError::InvalidPhase); }
            // Avoid resolving a namespace while our own conflicting worker is
            // actively changing it. The caller retries after that job exits.
            let conflict = state.jobs.values().filter(|e| e.snapshot.phase.active()).any(|active| {
                active.resources.iter().any(|a| candidate.resources.iter().any(|b| a.conflicts(b)))
            });
            if conflict { return Err(JobError::Busy); }
            (candidate.resources.clone(), state.generation)
        };
        let refreshed = original.iter().map(Resource::refresh).collect::<io::Result<Vec<_>>>();
        let mut state = self.state()?;
        let candidate = state.jobs.get(id).ok_or(JobError::Missing)?;
        if candidate.snapshot.phase != Phase::Queued { return Err(JobError::InvalidPhase); }
        // A worker might have finished mutating a namespace after our stat.
        // Never start from that potentially stale observation; retry later.
        if state.generation != generation { return Err(JobError::Busy); }
        if candidate.resources != original { return Err(JobError::InvalidResources); }
        if !matches!(refreshed, Ok(ref fresh) if fresh == &original) {
            let entry = state.jobs.get_mut(id).ok_or(JobError::Missing)?;
            entry.terminal(Phase::Failed)?;
            return Err(JobError::StaleResources);
        }
        let conflict = state.jobs.values().filter(|e| e.snapshot.phase.active()).any(|active| {
            active.resources.iter().any(|a| original.iter().any(|b| a.conflicts(b)))
        });
        if conflict { return Err(JobError::Busy); }
        let entry = state.jobs.get_mut(id).ok_or(JobError::Missing)?;
        entry.change_phase(Phase::Running)?;
        let token = entry.cancel.clone();
        state.generation = state.generation.wrapping_add(1);
        Ok(JobLease { registry: self.clone(), id: id.into(), token })
    }

    /// Pause is acknowledged at a cooperative checkpoint. It is not a claim
    /// that an engine currently inside a blocking system call is already paused.
    pub(crate) fn pause(&self, id: &str, paused: bool) -> Result<JobSnapshot> {
        let mut state = self.state()?;
        let e = state.jobs.get_mut(id).ok_or(JobError::Missing)?;
        if e.cancel.is_cancelled() { return Err(JobError::Cancelled); }
        if !matches!(e.snapshot.phase, Phase::Running | Phase::Paused) {
            return Err(JobError::InvalidPhase);
        }
        if !paused && e.snapshot.phase == Phase::Paused { e.change_phase(Phase::Running)?; }
        e.pause_requested = paused;
        self.changed.notify_all();
        Ok(e.snapshot.clone())
    }

    /// A successful call requests cancellation. Running jobs retain their
    /// locks until the worker has finished cleanup and acknowledges termination.
    pub(crate) fn cancel(&self, id: &str) -> Result<JobSnapshot> {
        let mut state = self.state()?;
        let e = state.jobs.get_mut(id).ok_or(JobError::Missing)?;
        match e.snapshot.phase {
            Phase::Queued => {
                e.cancel.cancel();
                e.terminal(Phase::Cancelled)?;
            },
            Phase::Running | Phase::Paused | Phase::Verifying => {
                e.cancel.cancel();
                e.pause_requested = false;
            },
            Phase::Cancelled => {},
            Phase::Committing | Phase::Done => return Err(JobError::TooLate),
            Phase::Failed => return Err(JobError::InvalidPhase),
        }
        self.changed.notify_all();
        Ok(e.snapshot.clone())
    }

    /// UI may discard bounded historical snapshots after acknowledging them.
    /// Active and queued entries can never be removed through this API.
    pub(crate) fn forget_terminal(&self, id: &str) -> Result<()> {
        let mut state = self.state()?;
        let e = state.jobs.get(id).ok_or(JobError::Missing)?;
        if !e.snapshot.phase.terminal() { return Err(JobError::InvalidPhase); }
        state.jobs.remove(id);
        Ok(())
    }
}

/// Exactly one worker root owns this lease. All worker threads should join
/// before it is consumed; never detach work beyond this scope.
pub(crate) struct JobLease {
    registry: Arc<JobRegistry>,
    id: String,
    token: CancelToken,
}

impl JobLease {
    /// Reuse existing engine cancellation; callers must not cancel the token
    /// directly or pass it into the noncancellable publication/commit step.
    pub(crate) fn token(&self) -> &CancelToken { &self.token }

    /// Called between bounded worker chunks, or from the engine progress
    /// callback. Enforce monotonic bytes and block cooperatively while paused.
    /// Worker returns on cancellation and cleans staging BEFORE finish_cancelled.
    pub(crate) fn checkpoint(&self, bytes: u64) -> Result<JobSnapshot> {
        let mut state = self.registry.state()?;
        loop {
            let e = state.jobs.get_mut(&self.id).ok_or(JobError::Missing)?;
            if e.cancel.is_cancelled() { return Err(JobError::Cancelled); }
            if !matches!(e.snapshot.phase, Phase::Running | Phase::Paused | Phase::Verifying) {
                return Err(JobError::InvalidPhase);
            }
            if bytes > JS_MAX || bytes < e.snapshot.bytes || e.snapshot.total.is_some_and(|n| bytes > n) {
                // Out-of-order callbacks from parallel engines must be filtered
                // by their adapter, never overwrite a later snapshot.
                return Err(JobError::InvalidProgress);
            }
            if bytes != e.snapshot.bytes {
                e.bump()?;
                e.snapshot.bytes = bytes;
            }
            if e.pause_requested {
                if e.snapshot.phase == Phase::Running { e.change_phase(Phase::Paused)?; }
                state = self.registry.changed.wait_timeout(state, Duration::from_millis(100))
                    .map_err(|_| JobError::Poisoned)?.0;
            } else {
                return Ok(e.snapshot.clone());
            }
        }
    }

    pub(crate) fn begin_verification(&self) -> Result<JobSnapshot> {
        let mut state = self.registry.state()?;
        loop {
            let e = state.jobs.get_mut(&self.id).ok_or(JobError::Missing)?;
            if e.cancel.is_cancelled() { return Err(JobError::Cancelled); }
            if !matches!(e.snapshot.phase, Phase::Running | Phase::Paused) {
                return Err(JobError::InvalidPhase);
            }
            if e.pause_requested {
                if e.snapshot.phase == Phase::Running { e.change_phase(Phase::Paused)?; }
                state = self.registry.changed.wait_timeout(state, Duration::from_millis(100))
                    .map_err(|_| JobError::Poisoned)?.0;
                continue;
            }
            e.change_phase(Phase::Verifying)?;
            return Ok(e.snapshot.clone());
        }
    }

    /// The cancellation/commit race is serialized by the same registry mutex.
    /// Call ONLY once all output is validated and just before publication.
    /// No filesystem I/O here; caller performs an atomic safe publish outside
    /// the lock. A later cancel request must return TooLate, not fake success.
    pub(crate) fn begin_commit(&self) -> Result<JobSnapshot> {
        let mut state = self.registry.state()?;
        let e = state.jobs.get_mut(&self.id).ok_or(JobError::Missing)?;
        if e.cancel.is_cancelled() { return Err(JobError::Cancelled); }
        if e.snapshot.phase != Phase::Verifying { return Err(JobError::InvalidPhase); }
        if e.snapshot.total.is_some_and(|n| n != e.snapshot.bytes) {
            return Err(JobError::InvalidProgress);
        }
        e.change_phase(Phase::Committing)?;
        Ok(e.snapshot.clone())
    }

    pub(crate) fn finish_success(self) -> Result<JobSnapshot> {
        let mut state = self.registry.state()?;
        let e = state.jobs.get_mut(&self.id).ok_or(JobError::Missing)?;
        if e.snapshot.phase != Phase::Committing { return Err(JobError::InvalidPhase); }
        let result = e.terminal(Phase::Done);
        let snapshot = e.snapshot.clone();
        state.generation = state.generation.wrapping_add(1);
        self.registry.changed.notify_all();
        result?;
        Ok(snapshot)
    }

    /// Only call once cleanup is confirmed. Cleanup failures are failures,
    /// not successful cancellations; the adapter owns recovery information.
    pub(crate) fn finish_cancelled(self) -> Result<JobSnapshot> {
        let mut state = self.registry.state()?;
        let e = state.jobs.get_mut(&self.id).ok_or(JobError::Missing)?;
        if !e.cancel.is_cancelled() ||
            !matches!(e.snapshot.phase, Phase::Running | Phase::Paused | Phase::Verifying) {
            return Err(JobError::InvalidPhase);
        }
        let result = e.terminal(Phase::Cancelled);
        let snapshot = e.snapshot.clone();
        state.generation = state.generation.wrapping_add(1);
        self.registry.changed.notify_all();
        result?;
        Ok(snapshot)
    }

    pub(crate) fn finish_failed(self) -> Result<JobSnapshot> {
        let mut state = self.registry.state()?;
        let e = state.jobs.get_mut(&self.id).ok_or(JobError::Missing)?;
        if !e.snapshot.phase.active() { return Err(JobError::InvalidPhase); }
        let result = e.terminal(Phase::Failed);
        let snapshot = e.snapshot.clone();
        state.generation = state.generation.wrapping_add(1);
        self.registry.changed.notify_all();
        result?;
        Ok(snapshot)
    }
}

impl Drop for JobLease {
    fn drop(&mut self) {
        // A panic/early return is NOT proof of successful cancellation. Release
        // the dead worker's lock and report failure; staging/recovery remains
        // the calling adapter's responsibility.
        if let Ok(mut state) = self.registry.state() {
            if let Some(e) = state.jobs.get_mut(&self.id) {
                if e.snapshot.phase.active() {
                    let _ = e.terminal(Phase::Failed);
                    state.generation = state.generation.wrapping_add(1);
                    self.registry.changed.notify_all();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::{Duration, Instant};

    fn registry() -> Arc<JobRegistry> { Arc::new(JobRegistry::default()) }
    fn local(reg: &JobRegistry, path: &Path, access: Access, total: Option<u64>) -> JobSnapshot {
        reg.register(vec![Resource::local(path, access).unwrap()], total).unwrap()
    }
    fn wait_phase(reg: &JobRegistry, id: &str, phase: Phase) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while reg.snapshot(id).unwrap().phase != phase {
            assert!(Instant::now() < deadline, "timed out waiting for {phase:?}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn queued_cancel_and_unique_ids_and_bounds() {
        let reg = registry();
        let a = reg.register(vec![Resource::opaque(Access::Read)], Some(0)).unwrap();
        assert_eq!(reg.cancel(&a.id).unwrap().phase, Phase::Cancelled);
        assert!(matches!(reg.try_start(&a.id), Err(JobError::InvalidPhase)));
        reg.forget_terminal(&a.id).unwrap();
        let b = reg.register(vec![Resource::opaque(Access::Read)], None).unwrap();
        assert_ne!(a.id, b.id);
        assert!(matches!(reg.forget_terminal(&b.id), Err(JobError::InvalidPhase)));
        assert_eq!(reg.register(vec![], None), Err(JobError::InvalidResources));
        assert_eq!(reg.register(vec![Resource::opaque(Access::Read)], Some(JS_MAX + 1)), Err(JobError::InvalidProgress));
    }

    #[test]
    fn cancel_during_work_retains_conflicting_lock() {
        let reg = registry();
        let a = reg.register(vec![Resource::opaque(Access::Write)], Some(10)).unwrap();
        let b = reg.register(vec![Resource::opaque(Access::Read)], None).unwrap();
        let lease = reg.try_start(&a.id).unwrap();
        assert!(matches!(reg.try_start(&b.id), Err(JobError::Busy)));
        assert_eq!(reg.cancel(&a.id).unwrap().phase, Phase::Running);
        assert!(lease.token().is_cancelled());
        assert_eq!(lease.checkpoint(2), Err(JobError::Cancelled));
        assert!(matches!(reg.try_start(&b.id), Err(JobError::Busy)));
        assert_eq!(lease.finish_cancelled().unwrap().phase, Phase::Cancelled);
        let b_lease = reg.try_start(&b.id).unwrap();
        assert_eq!(b_lease.finish_failed().unwrap().phase, Phase::Failed);
    }

    #[test]
    fn monotonic_progress_and_commit_gate() {
        let reg = registry();
        let a = reg.register(vec![Resource::opaque(Access::Write)], Some(10)).unwrap();
        let lease = reg.try_start(&a.id).unwrap();
        assert_eq!(lease.checkpoint(5).unwrap().bytes, 5);
        assert_eq!(lease.checkpoint(4), Err(JobError::InvalidProgress));
        assert_eq!(lease.checkpoint(11), Err(JobError::InvalidProgress));
        assert_eq!(lease.begin_verification().unwrap().phase, Phase::Verifying);
        assert_eq!(lease.begin_commit(), Err(JobError::InvalidProgress));
        let p = lease.checkpoint(10).unwrap();
        let commit = lease.begin_commit().unwrap();
        assert!(commit.seq > p.seq);
        assert_eq!(reg.cancel(&a.id), Err(JobError::TooLate));
        assert!(!lease.token().is_cancelled());
        assert_eq!(lease.finish_success().unwrap().phase, Phase::Done);
    }

    #[test]
    fn cancellation_wins_before_commit() {
        let reg = registry();
        let a = reg.register(vec![Resource::opaque(Access::Write)], Some(1)).unwrap();
        let lease = reg.try_start(&a.id).unwrap();
        lease.checkpoint(1).unwrap();
        lease.begin_verification().unwrap();
        reg.cancel(&a.id).unwrap();
        assert_eq!(lease.begin_commit(), Err(JobError::Cancelled));
        assert_eq!(lease.finish_cancelled().unwrap().phase, Phase::Cancelled);
    }

    #[test]
    fn concurrent_cancel_and_commit_have_exactly_one_winner() {
        use std::sync::Barrier;
        for _ in 0..64 {
            let reg = registry();
            let a = reg.register(vec![Resource::opaque(Access::Write)], Some(0)).unwrap();
            let lease = reg.try_start(&a.id).unwrap();
            lease.begin_verification().unwrap();
            let barrier = Arc::new(Barrier::new(2));
            let (other_reg, other_barrier, id) = (reg.clone(), barrier.clone(), a.id.clone());
            let cancel = thread::spawn(move || {
                other_barrier.wait();
                other_reg.cancel(&id)
            });
            barrier.wait();
            let commit = lease.begin_commit();
            let cancel = cancel.join().unwrap();
            match commit {
                Ok(snapshot) => {
                    assert_eq!(snapshot.phase, Phase::Committing);
                    assert_eq!(cancel, Err(JobError::TooLate));
                    assert_eq!(lease.finish_success().unwrap().phase, Phase::Done);
                }
                Err(JobError::Cancelled) => {
                    assert_eq!(cancel.unwrap().phase, Phase::Verifying);
                    assert_eq!(lease.finish_cancelled().unwrap().phase, Phase::Cancelled);
                }
                other => panic!("unexpected commit result: {other:?}"),
            }
        }
    }

    #[test]
    fn worker_drop_is_failure_not_fake_cancellation() {
        let reg = registry();
        let a = reg.register(vec![Resource::opaque(Access::Write)], None).unwrap();
        let lease = reg.try_start(&a.id).unwrap();
        reg.cancel(&a.id).unwrap();
        drop(lease);
        assert_eq!(reg.snapshot(&a.id).unwrap().phase, Phase::Failed);
    }

    #[test]
    fn overlapping_namespace_and_alias_conflicts() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("a");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("x");
        fs::write(&file, b"one").unwrap();
        let reg = registry();
        let a = local(&reg, &dir, Access::Write, None);
        let b = local(&reg, &file, Access::Read, None);
        let lease = reg.try_start(&a.id).unwrap();
        assert!(matches!(reg.try_start(&b.id), Err(JobError::Busy)));
        lease.finish_failed().unwrap();
        #[cfg(unix)] {
            let alias = temp.path().join("other");
            fs::hard_link(&file, &alias).unwrap();
            let c = local(&reg, &file, Access::Write, None);
            let d = local(&reg, &alias, Access::Read, None);
            let c_lease = reg.try_start(&c.id).unwrap();
            assert!(matches!(reg.try_start(&d.id), Err(JobError::Busy)));
            c_lease.finish_failed().unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn queued_lock_cannot_use_an_old_inode_after_another_job_replaces_it() {
        let temp = tempfile::tempdir().unwrap();
        let a_dir = temp.path().join("a");
        let b_dir = temp.path().join("b");
        fs::create_dir(&a_dir).unwrap();
        fs::create_dir(&b_dir).unwrap();
        let a = a_dir.join("file");
        let b = b_dir.join("file");
        fs::write(&a, b"old a").unwrap();
        fs::write(&b, b"b").unwrap();
        let reg = registry();
        let queued = local(&reg, &a, Access::Read, None);
        let replace = local(&reg, &a_dir, Access::Write, None);
        let replacer = reg.try_start(&replace.id).unwrap();
        assert!(matches!(reg.try_start(&queued.id), Err(JobError::Busy)));
        replacer.begin_verification().unwrap();
        replacer.begin_commit().unwrap();
        fs::remove_file(&a).unwrap();
        fs::hard_link(&b, &a).unwrap();
        replacer.finish_success().unwrap();
        let writer = local(&reg, &b, Access::Write, None);
        let writing = reg.try_start(&writer.id).unwrap();
        assert!(matches!(reg.try_start(&queued.id), Err(JobError::StaleResources)));
        assert_eq!(reg.snapshot(&queued.id).unwrap().phase, Phase::Failed);
        let refreshed = local(&reg, &a, Access::Read, None);
        assert!(matches!(reg.try_start(&refreshed.id), Err(JobError::Busy)));
        writing.finish_failed().unwrap();
        reg.try_start(&refreshed.id).unwrap().finish_failed().unwrap();
    }

    #[test]
    fn directly_cancelled_token_cannot_leave_paused_worker_asleep_forever() {
        let reg = registry();
        let a = reg.register(vec![Resource::opaque(Access::Write)], None).unwrap();
        let lease = reg.try_start(&a.id).unwrap();
        let token = lease.token().clone();
        reg.pause(&a.id, true).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            assert_eq!(lease.checkpoint(0), Err(JobError::Cancelled));
            tx.send(lease.finish_cancelled().unwrap().phase).unwrap();
        });
        wait_phase(&reg, &a.id, Phase::Paused);
        // Existing engine token is exposed for cooperative use. The normal
        // cancellation path remains registry.cancel, which also notifies.
        token.cancel();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Phase::Cancelled);
        worker.join().unwrap();
    }

    #[test]
    fn new_destinations_claim_parent_namespace() {
        let temp = tempfile::tempdir().unwrap();
        let reg = registry();
        let a = local(&reg, &temp.path().join("future-a"), Access::Write, None);
        let b = local(&reg, &temp.path().join("future-b"), Access::Write, None);
        let lease = reg.try_start(&a.id).unwrap();
        assert!(matches!(reg.try_start(&b.id), Err(JobError::Busy)));
        lease.finish_failed().unwrap();
    }

    #[test]
    fn read_sharing_and_resume_at_checkpoint() {
        use std::sync::mpsc;
        let reg = registry();
        let a = reg.register(vec![Resource::opaque(Access::Read)], Some(2)).unwrap();
        let b = reg.register(vec![Resource::opaque(Access::Read)], Some(1)).unwrap();
        let lease = reg.try_start(&a.id).unwrap();
        let other = reg.try_start(&b.id).unwrap();
        let (go_tx, go_rx) = mpsc::channel();
        let (resumed_tx, resumed_rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            go_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            let running = lease.checkpoint(1).unwrap();
            assert_eq!(running.phase, Phase::Running);
            resumed_tx.send(running.seq).unwrap();
            lease.checkpoint(2).unwrap();
            lease.begin_verification().unwrap();
            lease.begin_commit().unwrap();
            lease.finish_success().unwrap()
        });
        reg.pause(&a.id, true).unwrap();
        go_tx.send(()).unwrap();
        wait_phase(&reg, &a.id, Phase::Paused);
        let paused_seq = reg.snapshot(&a.id).unwrap().seq;
        assert!(resumed_rx.try_recv().is_err());
        other.checkpoint(1).unwrap();
        other.begin_verification().unwrap();
        other.begin_commit().unwrap();
        other.finish_success().unwrap();
        let resume = reg.pause(&a.id, false).unwrap();
        assert_eq!(resume.phase, Phase::Running);
        assert!(resume.seq > paused_seq);
        assert!(resumed_rx.recv_timeout(Duration::from_secs(3)).unwrap() >= resume.seq);
        assert_eq!(worker.join().unwrap().phase, Phase::Done);
    }

    #[cfg(unix)]
    #[test]
    fn disjoint_real_file_copy_pause_and_cancel() {
        use std::io::{Read, Write};
        use std::sync::mpsc;
        let temp = tempfile::tempdir().unwrap();
        let a_dir = temp.path().join("a");
        let b_dir = temp.path().join("b");
        fs::create_dir(&a_dir).unwrap();
        fs::create_dir(&b_dir).unwrap();
        fs::write(a_dir.join("source"), b"AAAA").unwrap();
        fs::write(b_dir.join("source"), b"BBBB").unwrap();
        let reg = registry();
        let a = local(&reg, &a_dir, Access::Write, Some(4));
        let b = local(&reg, &b_dir, Access::Write, Some(4));
        let lease = reg.try_start(&a.id).unwrap();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (go_tx, go_rx) = mpsc::channel();
        let worker_dir = a_dir.clone();
        let worker = thread::spawn(move || {
            let mut input = fs::File::open(worker_dir.join("source")).unwrap();
            let stage = worker_dir.join("stage");
            let mut output = fs::File::create(&stage).unwrap();
            let mut buf = [0; 2];
            input.read_exact(&mut buf).unwrap();
            output.write_all(&buf).unwrap();
            ready_tx.send(()).unwrap();
            go_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(lease.checkpoint(2), Err(JobError::Cancelled));
            drop(output);
            fs::remove_file(stage).unwrap();
            lease.finish_cancelled().unwrap()
        });
        ready_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        reg.pause(&a.id, true).unwrap();
        go_tx.send(()).unwrap();
        wait_phase(&reg, &a.id, Phase::Paused);

        let other = reg.try_start(&b.id).unwrap();
        let data = fs::read(b_dir.join("source")).unwrap();
        fs::write(b_dir.join("stage"), &data).unwrap();
        other.checkpoint(4).unwrap();
        other.begin_verification().unwrap();
        assert_eq!(fs::read(b_dir.join("stage")).unwrap(), data);
        other.begin_commit().unwrap();
        fs::rename(b_dir.join("stage"), b_dir.join("target")).unwrap();
        assert_eq!(other.finish_success().unwrap().phase, Phase::Done);

        reg.cancel(&a.id).unwrap();
        assert_eq!(worker.join().unwrap().phase, Phase::Cancelled);
        assert_eq!(fs::read(a_dir.join("source")).unwrap(), b"AAAA");
        assert!(!a_dir.join("target").exists());
        assert!(!a_dir.join("stage").exists());
        assert_eq!(fs::read(b_dir.join("target")).unwrap(), b"BBBB");
    }
}
