//! Shared lock-domain dispatcher candidate. No Tauri types, no native IPC.
//! Legacy blocking worker must own LegacyOperation until it actually returns.
use crate::file_manager::{CopyJobError, FileProgress, LocalCopyJob};
use crate::jobs::{Access, JobError, JobLease, JobRegistry, JobSnapshot, Resource};
use fluxzip_core::CancelToken;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

#[cfg(all(target_os = "linux", feature = "download-review"))]
#[path = "download_dispatch.rs"]
mod download_dispatch;
#[cfg(all(target_os = "linux", feature = "download-review"))]
pub(crate) use download_dispatch::{DownloadDispatchError, DownloadReceipt};

// Leave one registry slot for legacy operations.
const MAX_VISIBLE_COPY_JOBS: usize = 255;

#[derive(Debug)]
pub(crate) enum DispatchError {
    Registry(JobError),
    Copy(CopyJobError),
    Unavailable,
}
impl From<JobError> for DispatchError {
    fn from(error: JobError) -> Self { Self::Registry(error) }
}
impl From<CopyJobError> for DispatchError {
    fn from(error: CopyJobError) -> Self { Self::Copy(error) }
}

#[derive(Default, Clone)]
pub(crate) struct JobDispatch {
    registry: Arc<JobRegistry>,
    owned: Arc<Mutex<BTreeMap<String, OwnedCopy>>>,
    #[cfg(all(target_os = "linux", feature = "download-review"))]
    download_owned: Arc<Mutex<BTreeMap<String, Arc<download_dispatch::OwnedDownload>>>>,
    selection_busy: Arc<AtomicBool>,
}

struct OwnedCopy {
    owner: String,
    copy: Arc<LocalCopyJob>,
}

impl JobDispatch {
    fn owned(&self, owner: &str, id: &str) -> Result<Arc<LocalCopyJob>, DispatchError> {
        let map = self.owned.lock().map_err(|_| DispatchError::Unavailable)?;
        // Missing and other-window IDs return the same error.
        let entry = map.get(id).filter(|entry| entry.owner == owner).ok_or(DispatchError::Unavailable)?;
        Ok(entry.copy.clone())
    }

    /// One in-flight native selection for the main window. The actual picker
    /// stays inside the native blocking worker and cannot be replaced by JSON.
    pub(crate) fn begin_selection(&self, owner: &str) -> Result<SelectionGuard, DispatchError> {
        if owner != "main" { return Err(DispatchError::Unavailable); }
        self.selection_busy.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire)
            .map_err(|_| DispatchError::Registry(JobError::Busy))?;
        // A provisional picker must not consume the last (legacy) slot.
        // Selection is serialized; visible count cannot increase concurrently.
        let visible=(|| -> Result<usize,DispatchError> {
            let copies=self.owned.lock().map_err(|_|DispatchError::Unavailable)?.len();
            #[cfg(all(target_os = "linux", feature = "download-review"))]
            { let downloads=self.download_owned.lock().map_err(|_|DispatchError::Unavailable)?.len(); Ok(copies+downloads) }
            #[cfg(not(all(target_os = "linux", feature = "download-review")))]
            { Ok(copies) }
        })();
        match visible {
            Ok(count) if count < MAX_VISIBLE_COPY_JOBS => {},
            Ok(_) => { self.selection_busy.store(false,Ordering::Release); return Err(JobError::Capacity.into()); },
            Err(e) => { self.selection_busy.store(false,Ordering::Release); return Err(e); }
        }
        let mut nonce=[0u8;16];
        if getrandom::fill(&mut nonce).is_err() {
            self.selection_busy.store(false,Ordering::Release);
            return Err(DispatchError::Unavailable);
        }
        Ok(SelectionGuard { busy: self.selection_busy.clone(), owner: owner.to_owned(),
            nonce, prepared: AtomicBool::new(false) })
    }

    fn validate_selection(&self, selection: &SelectionGuard) -> Result<(), DispatchError> {
        if selection.owner != "main" || !Arc::ptr_eq(&self.selection_busy,&selection.busy) {
            return Err(DispatchError::Unavailable);
        }
        Ok(())
    }

    /// Called only by the native picker after selections; captures original
    /// path/identity before the final confirmation. No external ID yet.
    pub(crate) fn prepare_selected_copy(&self, selection: &SelectionGuard, source: PathBuf,
        destination: PathBuf) -> Result<PreparedCopy, DispatchError> {
        self.validate_selection(selection)?;
        selection.prepared.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire)
            .map_err(|_|DispatchError::Unavailable)?;
        let copy = Arc::new(LocalCopyJob::register(self.registry.clone(), source, destination,
            None, "error".into())?);
        Ok(PreparedCopy { registry: self.registry.clone(), busy: self.selection_busy.clone(),
            owner: selection.owner.clone(), nonce: selection.nonce, copy: Some(copy) })
    }

    /// One-shot native confirmation consumes the prepared request. The public
    /// capability is random, and separate from the registry's internal ID.
    /// No path, name, or conflict policy is accepted from the webview.
    pub(crate) fn confirm_selected_copy(&self, selection: &SelectionGuard, mut prepared: PreparedCopy)
        -> Result<JobSnapshot, DispatchError> {
        self.validate_selection(selection)?;
        if prepared.owner != selection.owner || prepared.nonce != selection.nonce ||
            !Arc::ptr_eq(&prepared.busy, &selection.busy) {
            return Err(DispatchError::Unavailable);
        }
        let copy = prepared.copy.as_ref().ok_or(DispatchError::Unavailable)?.clone();
        let mut bytes=[0u8;16];
        getrandom::fill(&mut bytes).map_err(|_| DispatchError::Unavailable)?;
        let capability=bytes.iter().map(|n|format!("{n:02x}")).collect::<String>();
        let snapshot = public_snapshot(copy.snapshot()?, &capability);
        let mut map=self.owned.lock().map_err(|_| DispatchError::Unavailable)?;
        if map.len() >= MAX_VISIBLE_COPY_JOBS { return Err(JobError::Capacity.into()); }
        if map.contains_key(&capability) { return Err(DispatchError::Unavailable); }
        #[cfg(all(target_os = "linux", feature = "download-review"))]
        if self.download_owned.lock().map_err(|_|DispatchError::Unavailable)?.contains_key(&capability) {
            return Err(DispatchError::Unavailable);
        }
        map.insert(capability, OwnedCopy { owner: selection.owner.clone(), copy });
        prepared.copy.take();
        Ok(snapshot)
    }

    pub(crate) fn run_copy(&self, owner: &str, id: &str, callback: Option<FileProgress<'_>>)
        -> Result<Option<PathBuf>, DispatchError>
    {
        let copy=self.owned(owner,id)?;
        // This guard releases retained native identity handles after completion,
        // including a worker unwind, while preserving terminal snapshot history.
        let _release=TerminalHandles(copy.clone());
        copy.run(callback).map_err(Into::into)
    }

    /// Rehydrate the same trusted owner after a webview reload. Only opaque
    /// public snapshots; no private paths, internal IDs, or legacy leases.
    /// A list is read-only and never starts, cancels, or consumes any job.
    pub(crate) fn list_copies(&self, owner: &str) -> Result<Vec<JobSnapshot>, DispatchError> {
        if owner != "main" { return Err(DispatchError::Unavailable); }
        let map = self.owned.lock().map_err(|_| DispatchError::Unavailable)?;
        map.iter().filter(|(_, entry)| entry.owner == owner)
            .map(|(cap, entry)| Ok(public_snapshot(entry.copy.snapshot()?, cap)))
            .collect()
    }

    pub(crate) fn snapshot(&self, owner: &str, id: &str) -> Result<JobSnapshot, DispatchError> {
        Ok(public_snapshot(self.owned(owner, id)?.snapshot()?, id))
    }

    pub(crate) fn pause(&self, owner: &str, id: &str, paused: bool) -> Result<JobSnapshot, DispatchError> {
        let copy=self.owned(owner,id)?;
        Ok(public_snapshot(self.registry.pause(copy.id(), paused)?,id))
    }

    pub(crate) fn cancel(&self, owner: &str, id: &str) -> Result<JobSnapshot, DispatchError> {
        let copy=self.owned(owner,id)?;
        let snapshot=self.registry.cancel(copy.id())?;
        copy.release_terminal_handles();
        Ok(public_snapshot(snapshot,id))
    }

    pub(crate) fn forget_terminal(&self, owner: &str, id: &str) -> Result<(), DispatchError> {
        let mut map = self.owned.lock().map_err(|_| DispatchError::Unavailable)?;
        let entry=map.get(id).filter(|entry|entry.owner==owner).ok_or(DispatchError::Unavailable)?;
        self.registry.forget_terminal(entry.copy.id())?;
        map.remove(id);
        Ok(())
    }

    /// Existing app commands are globally exclusive until their real adapter
    /// provides precise resource claims. This is the SAME registry as copies.
    /// No legacy reservation becomes an owner-visible job ID.
    pub(crate) fn reserve_legacy(&self) -> Result<LegacyReservation, DispatchError> {
        let snapshot = self.registry.register(vec![Resource::opaque(Access::Write)], None)?;
        match self.registry.try_start(&snapshot.id) {
            Ok(lease) => Ok(LegacyReservation {
                registry: self.registry.clone(), id: snapshot.id, lease: Some(lease),
            }),
            Err(error) => {
                let _ = self.registry.cancel(&snapshot.id);
                let _ = self.registry.forget_terminal(&snapshot.id);
                Err(error.into())
            }
        }
    }

    /// Preserves the old single-cancel API while protecting it with the shared
    /// domain. Assign only the old token; do not make a new copy job visible to
    /// legacy cancel_operation or legacy file pause. Drop this guard ONLY when
    /// the actual blocking worker has ended.
    pub(crate) fn reserve_legacy_operation(&self, slot: Arc<Mutex<Option<CancelToken>>>,
        paused: Option<Arc<AtomicBool>>) -> Result<LegacyOperation, DispatchError> {
        let reservation = self.reserve_legacy()?;
        let token = CancelToken::new();
        {
            let mut active = slot.lock().map_err(|_| DispatchError::Unavailable)?;
            if active.is_some() { return Err(JobError::Busy.into()); }
            *active = Some(token.clone());
        }
        if let Some(flag) = &paused { flag.store(false, Ordering::Relaxed); }
        Ok(LegacyOperation { _reservation: reservation, slot, paused, token })
    }
}

struct TerminalHandles(Arc<LocalCopyJob>);
impl Drop for TerminalHandles {
    fn drop(&mut self) { self.0.release_terminal_handles(); }
}

fn public_snapshot(mut snapshot: JobSnapshot, capability: &str) -> JobSnapshot {
    snapshot.id = capability.to_owned();
    snapshot
}

/// Picker serialization guard, confined to a native blocking selection worker.
pub(crate) struct SelectionGuard {
    busy: Arc<AtomicBool>,
    owner: String,
    nonce: [u8;16],
    prepared: AtomicBool,
}
impl Drop for SelectionGuard {
    fn drop(&mut self) { self.busy.store(false,Ordering::Release); }
}

/// An unconfirmed request has no owner-map capability and cannot run over IPC.
/// Cancel and clean it upon any dialog cancellation/error or worker unwinding.
pub(crate) struct PreparedCopy {
    registry: Arc<JobRegistry>,
    busy: Arc<AtomicBool>,
    owner: String,
    nonce: [u8;16],
    copy: Option<Arc<LocalCopyJob>>,
}
impl Drop for PreparedCopy {
    fn drop(&mut self) {
        if let Some(copy)=self.copy.take() {
            let _=self.registry.cancel(copy.id());
            let _=self.registry.forget_terminal(copy.id());
        }
    }
}

/// Internal resource lease, not an actual registered job result. Dropping
/// closes its invisible reservation and removes its terminal snapshot.
pub(crate) struct LegacyReservation {
    registry: Arc<JobRegistry>,
    id: String,
    lease: Option<JobLease>,
}
/// Scoped cancellation capability for an internal, invisible operation.
#[cfg(target_os="linux")]
#[derive(Clone)]
pub(crate) struct LegacyCancellation { registry: Arc<JobRegistry>, id: String }
#[cfg(target_os="linux")]
impl LegacyCancellation {
    pub(crate) fn cancel(&self) -> Result<(),JobError> { self.registry.cancel(&self.id).map(|_|()) }
}
#[cfg(target_os="linux")]
impl LegacyReservation {
    pub(crate) fn cancellation(&self)->LegacyCancellation { LegacyCancellation {registry:self.registry.clone(),id:self.id.clone()} }
    pub(crate) fn token(&self)->&CancelToken { self.lease.as_ref().expect("live legacy reservation").token() }
    pub(crate) fn begin_verified_commit(&self)->Result<(),JobError>{
        let lease=self.lease.as_ref().ok_or(JobError::InvalidPhase)?;
        lease.begin_verification()?;lease.begin_commit()?;Ok(())
    }
    pub(crate) fn finish_verified_success(&mut self)->Result<(),JobError>{
        self.lease.take().ok_or(JobError::InvalidPhase)?.finish_success().map(|_|())
    }
    pub(crate) fn finish_verified_cancelled(&mut self)->Result<(),JobError>{
        self.lease.take().ok_or(JobError::InvalidPhase)?.finish_cancelled().map(|_|())
    }
}
impl Drop for LegacyReservation {
    fn drop(&mut self) {
        drop(self.lease.take());
        let _ = self.registry.forget_terminal(&self.id);
    }
}

pub(crate) struct LegacyOperation {
    _reservation: LegacyReservation,
    slot: Arc<Mutex<Option<CancelToken>>>,
    paused: Option<Arc<AtomicBool>>,
    token: CancelToken,
}
impl LegacyOperation {
    pub(crate) fn token(&self) -> &CancelToken { &self.token }
}
impl Drop for LegacyOperation {
    fn drop(&mut self) {
        // The reservation is released only AFTER old UI token and pause state
        // reset. Guard lives in spawn_blocking closure, not outer async future.
        if let Some(flag) = &self.paused { flag.store(false, Ordering::Relaxed); }
        if let Ok(mut active) = self.slot.lock() { *active = None; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::Phase;
    use std::{fs, thread, time::{Duration, Instant}};
    fn confirmed(dispatch:&JobDispatch, source:PathBuf,destination:PathBuf)->Result<JobSnapshot,DispatchError>{
        let selection=dispatch.begin_selection("main")?;
        let prepared=dispatch.prepare_selected_copy(&selection,source,destination)?;
        dispatch.confirm_selected_copy(&selection,prepared)
    }

    #[test]
    fn owner_reload_list_hides_provisional_and_legacy_jobs_and_recovers_terminal() {
        let sandbox=tempfile::tempdir().unwrap();
        let src=sandbox.path().join("private-source-name");
        let dst=sandbox.path().join("private-destination");
        fs::write(&src,b"fixture").unwrap();fs::create_dir(&dst).unwrap();
        let dispatch=JobDispatch::default();
        assert!(dispatch.list_copies("other").is_err());
        let selection=dispatch.begin_selection("main").unwrap();
        let prepared=dispatch.prepare_selected_copy(&selection,src.clone(),dst.clone()).unwrap();
        assert!(dispatch.list_copies("main").unwrap().is_empty());
        let legacy=dispatch.reserve_legacy().unwrap();
        assert!(dispatch.list_copies("main").unwrap().is_empty());drop(legacy);
        let request=dispatch.confirm_selected_copy(&selection,prepared).unwrap();drop(selection);
        let reloaded=dispatch.clone();let restored=reloaded.list_copies("main").unwrap();
        assert_eq!(restored.len(),1);assert_eq!(restored[0].id,request.id);assert_eq!(restored[0].phase,Phase::Queued);
        assert!(!serde_json::to_string(&restored).unwrap().contains("private-"));
        assert!(fs::read_dir(&dst).unwrap().next().is_none());
        assert!(reloaded.run_copy("other",&request.id,None).is_err());
        reloaded.run_copy("main",&request.id,None).unwrap();
        assert_eq!(fs::read(dst.join("private-source-name")).unwrap(),b"fixture");
        assert_eq!(reloaded.list_copies("main").unwrap()[0].phase,Phase::Done);
        reloaded.forget_terminal("main",&request.id).unwrap();
        assert!(dispatch.list_copies("main").unwrap().is_empty());
    }

    #[test]
    fn cancelled_preparation_exposes_no_capability_and_releases_capacity() {
        let sandbox=tempfile::tempdir().unwrap();
        let src=sandbox.path().join("file");
        let dst=sandbox.path().join("dst");
        fs::write(&src,b"fixture").unwrap();
        fs::create_dir(&dst).unwrap();
        let dispatch=JobDispatch::default();
        for _ in 0..300 {
            let selection=dispatch.begin_selection("main").unwrap();
            assert!(matches!(dispatch.begin_selection("main"),Err(DispatchError::Registry(JobError::Busy))));
            let prepared=dispatch.prepare_selected_copy(&selection,src.clone(),dst.clone()).unwrap();
            let internal=prepared.copy.as_ref().unwrap().id().to_owned();
            assert!(matches!(dispatch.run_copy("main",&internal,None),Err(DispatchError::Unavailable)));
            drop(prepared);
            assert!(matches!(dispatch.registry.snapshot(&internal),Err(JobError::Missing)));
        }
        assert!(fs::read_dir(dst).unwrap().next().is_none());
    }

    #[test]
    fn native_confirmation_is_owner_bound_opaque_and_one_shot() {
        let sandbox=tempfile::tempdir().unwrap();
        let src=sandbox.path().join("file");
        let dst=sandbox.path().join("dst");
        fs::write(&src,b"fixture").unwrap();
        fs::create_dir(&dst).unwrap();
        let dispatch=JobDispatch::default();
        let other=JobDispatch::default();
        assert!(matches!(dispatch.begin_selection("other"),Err(DispatchError::Unavailable)));
        let selection=dispatch.begin_selection("main").unwrap();
        let prepared=dispatch.prepare_selected_copy(&selection,src.clone(),dst.clone()).unwrap();
        let internal=prepared.copy.as_ref().unwrap().id().to_owned();
        assert!(matches!(other.prepare_selected_copy(&selection,src.clone(),dst.clone()),Err(DispatchError::Unavailable)));
        let request=dispatch.confirm_selected_copy(&selection,prepared).unwrap();
        assert_ne!(request.id,internal);
        assert_eq!(request.id.len(),32);
        assert!(request.id.bytes().all(|n|n.is_ascii_hexdigit()));
        assert!(matches!(dispatch.snapshot("main",&internal),Err(DispatchError::Unavailable)));
        assert!(matches!(dispatch.run_copy("other",&request.id,None),Err(DispatchError::Unavailable)));
        assert_eq!(dispatch.run_copy("main",&request.id,None).unwrap(),Some(dst.canonicalize().unwrap().join("file")));
        assert_eq!(fs::read(dst.join("file")).unwrap(), b"fixture");
        assert!(matches!(dispatch.run_copy("main",&request.id,None),Err(DispatchError::Copy(CopyJobError::Job(JobError::InvalidPhase)))));
        assert_eq!(dispatch.snapshot("main",&request.id).unwrap().id,request.id);
        drop(selection);
        let request2=confirmed(&dispatch,src,dst).unwrap();
        assert_ne!(request2.id,request.id);
    }

    #[test]
    fn old_selection_cannot_confirm_under_later_native_dialog() {
        let sandbox=tempfile::tempdir().unwrap();
        let src=sandbox.path().join("file");
        let dst=sandbox.path().join("dst");
        fs::write(&src,b"fixture").unwrap();
        fs::create_dir(&dst).unwrap();
        let dispatch=JobDispatch::default();
        let first=dispatch.begin_selection("main").unwrap();
        let stale=dispatch.prepare_selected_copy(&first,src.clone(),dst.clone()).unwrap();
        assert!(matches!(dispatch.prepare_selected_copy(&first,src.clone(),dst.clone()),Err(DispatchError::Unavailable)));
        drop(first);
        let second=dispatch.begin_selection("main").unwrap();
        assert!(matches!(dispatch.confirm_selected_copy(&second,stale),Err(DispatchError::Unavailable)));
        drop(second);
        let request=confirmed(&dispatch,src,dst).unwrap();
        assert_eq!(request.phase,Phase::Queued);
    }

    #[test]
    fn native_prepared_source_change_cannot_authorize_new_contents() {
        let sandbox=tempfile::tempdir().unwrap();
        let source=sandbox.path().join("file");
        let target=sandbox.path().join("dst");
        fs::write(&source,b"initial selection").unwrap();
        fs::create_dir(&target).unwrap();
        let dispatch=JobDispatch::default();
        let selection=dispatch.begin_selection("main").unwrap();
        let prepared=dispatch.prepare_selected_copy(&selection,source.clone(),target.clone()).unwrap();
        fs::write(&source,b"different unconfirmed source bytes").unwrap();
        let request=dispatch.confirm_selected_copy(&selection,prepared).unwrap();
        assert!(dispatch.run_copy("main",&request.id,None).is_err());
        assert_eq!(dispatch.snapshot("main",&request.id).unwrap().phase,Phase::Failed);
        assert!(fs::read_dir(target).unwrap().next().is_none());
        assert_eq!(fs::read(source).unwrap(),b"different unconfirmed source bytes");
    }

    #[test]
    fn visible_history_capacity_does_not_permanently_block_legacy() {
        let sandbox=tempfile::tempdir().unwrap();
        let source=sandbox.path().join("file");
        let target=sandbox.path().join("target");
        fs::write(&source,b"fixture").unwrap();
        fs::create_dir(&target).unwrap();
        let dispatch=JobDispatch::default();
        for _ in 0..MAX_VISIBLE_COPY_JOBS {
            confirmed(&dispatch,source.clone(),target.clone()).unwrap();
        }
        assert!(matches!(confirmed(&dispatch,source,target),Err(DispatchError::Registry(JobError::Capacity))));
        drop(dispatch.reserve_legacy().unwrap());
    }

    #[test]
    fn legacy_reservation_and_owner_scoped_commands_share_same_domain() {
        let sandbox = tempfile::tempdir().unwrap();
        let src = sandbox.path().join("file");
        let dst = sandbox.path().join("dst");
        fs::write(&src, b"file data").unwrap();
        fs::create_dir(&dst).unwrap();
        let dispatch = JobDispatch::default();
        let req = confirmed(&dispatch,src,dst.clone()).unwrap();
        assert!(matches!(dispatch.snapshot("other", &req.id), Err(DispatchError::Unavailable)));
        assert!(matches!(dispatch.cancel("other", &req.id), Err(DispatchError::Unavailable)));
        assert!(matches!(dispatch.run_copy("other", &req.id, None), Err(DispatchError::Unavailable)));
        let legacy = dispatch.reserve_legacy().unwrap();
        assert!(matches!(dispatch.run_copy("main", &req.id, None),
            Err(DispatchError::Copy(CopyJobError::Job(JobError::Busy)))));
        assert_eq!(dispatch.snapshot("main", &req.id).unwrap().phase, Phase::Queued);
        assert!(matches!(dispatch.reserve_legacy(), Err(DispatchError::Registry(JobError::Busy))));
        drop(legacy);
        assert_eq!(dispatch.run_copy("main", &req.id, None).unwrap(), Some(dst.canonicalize().unwrap().join("file")));
        assert_eq!(fs::read(dst.join("file")).unwrap(), b"file data");
        assert!(dispatch.forget_terminal("other", &req.id).is_err());
        dispatch.forget_terminal("main", &req.id).unwrap();
        assert!(dispatch.snapshot("main", &req.id).is_err());
    }

    #[test]
    fn old_cancel_token_clears_and_legacy_domain_released_after_blocking_worker() {
        let dispatch = JobDispatch::default();
        let slot = Arc::new(Mutex::new(None));
        let pause = Arc::new(AtomicBool::new(false));
        let op=dispatch.reserve_legacy_operation(slot.clone(), Some(pause.clone())).unwrap();
        let worker=thread::spawn(move || {
            // Simulate actual blocking work. Guard stays in this worker.
            let deadline=Instant::now()+Duration::from_secs(3);
            while !op.token().is_cancelled() {
                assert!(Instant::now()<deadline);
                thread::sleep(Duration::from_millis(1));
            }
            // Drop occurs after blocking work cleanup.
        });
        assert!(matches!(dispatch.reserve_legacy(), Err(DispatchError::Registry(JobError::Busy))));
        pause.store(true, Ordering::Relaxed);
        slot.lock().unwrap().as_ref().unwrap().cancel();
        worker.join().unwrap();
        assert!(slot.lock().unwrap().is_none());
        assert!(!pause.load(Ordering::Relaxed));
        drop(dispatch.reserve_legacy().unwrap());
    }

    #[test]
    fn paused_copy_blocks_legacy_mutation_until_cleanup() {
        use std::sync::mpsc;
        let sandbox = tempfile::tempdir().unwrap();
        let src = sandbox.path().join("file");
        let dst = sandbox.path().join("dst");
        fs::write(&src, vec![7; 512*1024]).unwrap();
        fs::create_dir(&dst).unwrap();
        let dispatch=JobDispatch::default();
        let req=confirmed(&dispatch,src.clone(),dst.clone()).unwrap();
        let worker_dispatch=dispatch.clone();
        let id=req.id.clone();
        let (ready_tx, ready_rx)=mpsc::channel();
        let worker=thread::spawn(move || {
            let callback=|done:u64,_total:u64| {
                if done==256*1024 {
                    worker_dispatch.pause("main",&id,true).unwrap();
                    ready_tx.send(()).unwrap();
                }
            };
            worker_dispatch.run_copy("main",&id,Some(&callback))
        });
        ready_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let deadline=Instant::now()+Duration::from_secs(3);
        while dispatch.snapshot("main",&req.id).unwrap().phase!=Phase::Paused {
            assert!(Instant::now()<deadline);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(matches!(dispatch.reserve_legacy(), Err(DispatchError::Registry(JobError::Busy))));
        dispatch.cancel("main",&req.id).unwrap();
        assert!(worker.join().unwrap().is_err());
        assert_eq!(dispatch.snapshot("main",&req.id).unwrap().phase,Phase::Cancelled);
        assert!(fs::read_dir(dst).unwrap().next().is_none());
        assert_eq!(fs::read(src).unwrap(),vec![7;512*1024]);
        drop(dispatch.reserve_legacy().unwrap());
    }
}
