//! Per-job cancellation, pause and resource locking.
//!
//! A job started without an id keeps the old behaviour: it runs alone. Jobs with
//! ids may run side by side as long as neither writes where the other reads or writes.
//! No I/O or waiting happens while the registry lock is held (paths are resolved first).

use fluxzip_core::CancelToken;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, atomic::{AtomicBool, Ordering}};

#[derive(Debug, Clone)]
pub struct Resource { path: PathBuf, write: bool }

impl Resource {
    pub fn read(path: impl AsRef<Path>) -> Self { Self { path: resolve(path.as_ref()), write: false } }
    pub fn write(path: impl AsRef<Path>) -> Self { Self { path: resolve(path.as_ref()), write: true } }

    fn clashes(&self, other: &Self) -> bool {
        (self.write || other.write) && (self.path.starts_with(&other.path) || other.path.starts_with(&self.path))
    }
}

/// Resolve symlinks and `..` in the deepest existing ancestor, so aliases of one
/// target compare equal even before the target exists.
fn resolve(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut current = path;
    let mut out = loop {
        if let Ok(real) = current.canonicalize() { break real; }
        match (current.parent(), current.file_name()) {
            (Some(parent), Some(name)) => { missing.push(name); current = parent; }
            _ => break current.to_path_buf(),
        }
    };
    out.extend(missing.into_iter().rev());
    // Default Windows and macOS volumes ignore case; erring towards "busy" is the safe side.
    if cfg!(any(windows, target_os = "macos")) {
        out = PathBuf::from(out.to_string_lossy().to_lowercase());
    }
    out
}

struct Entry { cancel: CancelToken, paused: Arc<AtomicBool>, resources: Vec<Resource>, exclusive: bool }

#[derive(Default)]
struct Inner { next: u64, jobs: HashMap<String, Entry> }

#[derive(Clone, Default)]
pub struct JobRegistry(Arc<Mutex<Inner>>);

#[derive(Debug, PartialEq, Eq)]
pub struct Busy;

/// Removes the job when dropped, including on panic and early return.
pub struct Job { registry: JobRegistry, id: String, pub cancel: CancelToken, pub paused: Arc<AtomicBool> }

impl Drop for Job {
    fn drop(&mut self) { self.registry.lock().jobs.remove(&self.id); }
}

impl JobRegistry {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // The map stays consistent across a panic: every change is a single insert or remove.
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn begin(&self, id: Option<String>, resources: Vec<Resource>) -> Result<Job, Busy> {
        let mut inner = self.lock();
        let exclusive = id.is_none();
        let clash = inner.jobs.values().any(|job| {
            exclusive || job.exclusive
                || job.resources.iter().any(|a| resources.iter().any(|b| a.clashes(b)))
        });
        if clash { return Err(Busy); }
        let id = id.unwrap_or_else(|| { inner.next += 1; format!("\0{}", inner.next) });
        if inner.jobs.contains_key(&id) { return Err(Busy); }
        let cancel = CancelToken::new();
        let paused = Arc::new(AtomicBool::new(false));
        inner.jobs.insert(id.clone(), Entry { cancel: cancel.clone(), paused: paused.clone(), resources, exclusive });
        Ok(Job { registry: self.clone(), id, cancel, paused })
    }

    /// `None` addresses every job, which is what callers without ids expect.
    pub fn cancel(&self, id: Option<&str>) {
        for (key, job) in &self.lock().jobs {
            if id.is_none_or(|id| id == key) { job.cancel.cancel(); }
        }
    }

    pub fn pause(&self, id: Option<&str>, paused: bool) {
        for (key, job) in &self.lock().jobs {
            if id.is_none_or(|id| id == key) { job.paused.store(paused, Ordering::Relaxed); }
        }
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn is_idle(&self) -> bool { self.lock().jobs.is_empty() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> Option<String> { Some(s.into()) }

    #[test]
    fn separate_targets_run_together_and_are_controlled_separately() {
        let registry = JobRegistry::default();
        let a = registry.begin(id("a"), vec![Resource::write("/t/a")]).unwrap();
        let b = registry.begin(id("b"), vec![Resource::write("/t/b")]).unwrap();
        registry.pause(Some("a"), true);
        registry.cancel(Some("a"));
        assert!(a.paused.load(Ordering::Relaxed) && a.cancel.is_cancelled());
        assert!(!b.paused.load(Ordering::Relaxed) && !b.cancel.is_cancelled());
    }

    #[test]
    fn overlapping_writes_are_refused_but_shared_reads_are_not() {
        let registry = JobRegistry::default();
        let _a = registry.begin(id("a"), vec![Resource::read("/t/src"), Resource::write("/t/out")]).unwrap();
        assert!(registry.begin(id("b"), vec![Resource::write("/t/out/x")]).is_err());
        assert!(registry.begin(id("c"), vec![Resource::write("/t")]).is_err());
        assert!(registry.begin(id("d"), vec![Resource::read("/t/out")]).is_err());
        assert!(registry.begin(id("a"), vec![]).is_err());
        assert!(registry.begin(id("e"), vec![Resource::read("/t/src"), Resource::write("/t/outer")]).is_ok());
    }

    #[test]
    fn jobs_without_id_stay_exclusive() {
        let registry = JobRegistry::default();
        let legacy = registry.begin(None, vec![]).unwrap();
        assert!(registry.begin(None, vec![]).is_err());
        assert!(registry.begin(id("a"), vec![]).is_err());
        registry.cancel(None);
        assert!(legacy.cancel.is_cancelled());
        drop(legacy);
        assert!(registry.is_idle());
        let _a = registry.begin(id("a"), vec![]).unwrap();
        assert!(registry.begin(None, vec![]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_alias_is_the_same_target() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("real")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("alias")).unwrap();
        let registry = JobRegistry::default();
        let _a = registry.begin(id("a"), vec![Resource::write(dir.path().join("real/new"))]).unwrap();
        assert!(registry.begin(id("b"), vec![Resource::write(dir.path().join("alias/new"))]).is_err());
    }
}
