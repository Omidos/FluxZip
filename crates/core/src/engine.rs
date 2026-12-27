use crate::error::Result;
use crate::model::{
    ArchiveListing, CompressionSettings, ExtractOptions, OperationSummary, ProgressEvent,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Cooperative cancellation token shared across worker threads and sub-processes.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

pub type ProgressCallback<'a> = &'a (dyn Fn(ProgressEvent) + Send + Sync);

/// Unified archive engine trait implemented by both `zip-engine` and `sevenzip-engine`.
pub trait ArchiveEngine: Send + Sync {
    fn name(&self) -> &'static str;

    fn compress(
        &self,
        inputs: &[PathBuf],
        output: &Path,
        settings: &CompressionSettings,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary>;

    fn extract(
        &self,
        archive: &Path,
        options: &ExtractOptions,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary>;

    fn list(&self, archive: &Path, password: Option<&str>) -> Result<ArchiveListing>;

    fn test(
        &self,
        archive: &Path,
        password: Option<&str>,
        threads: usize,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary>;
}
