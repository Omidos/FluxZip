use fluxzip_core::{
    ArchiveEngine, ArchiveError, ArchiveFormat, ArchiveListing, CancelToken, CompressionSettings,
    ExtractOptions, OperationSummary, ProgressCallback, Result, detect_format,
};
use fluxzip_sevenzip_engine::SevenZipEngine;
use fluxzip_zip_engine::ParallelZipEngine;
use std::path::{Path, PathBuf};

/// Routes archive operations to the optimal backend:
/// - `.zip` / `.zip64` -> `ParallelZipEngine` (FluxZip native multi-threaded Rust engine)
/// - `.tar.zst` -> native multi-threaded Rust Zstd engine
/// - `.7z`, `.tar.*`, `.rar`, `.iso`, `.wim`, `.cab`, legacy Deflate64/ZipCrypto -> `SevenZipEngine`
#[derive(Debug, Clone, Default)]
pub struct FluxZipRouter {
    zip: ParallelZipEngine,
    sevenzip: SevenZipEngine,
}

impl FluxZipRouter {
    pub fn new() -> Self {
        Self {
            zip: ParallelZipEngine::new(),
            sevenzip: SevenZipEngine::new(),
        }
    }

    pub fn has_sevenzip(&self) -> bool {
        self.sevenzip.binary_path().is_some()
    }

    pub fn sevenzip_path(&self) -> Option<&Path> {
        self.sevenzip.binary_path()
    }
}

impl ArchiveEngine for FluxZipRouter {
    fn name(&self) -> &'static str {
        "fluxzip-router"
    }

    fn compress(
        &self,
        inputs: &[PathBuf],
        output: &Path,
        settings: &CompressionSettings,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        match settings.format {
            ArchiveFormat::Zip => self.zip.compress(inputs, output, settings, cancel, on_progress),
            _ => self
                .sevenzip
                .compress(inputs, output, settings, cancel, on_progress),
        }
    }

    fn extract(
        &self,
        archive: &Path,
        options: &ExtractOptions,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        match detect_format(archive) {
            ArchiveFormat::Zip => {
                match self.zip.extract(archive, options, cancel, on_progress) {
                    // Automatically fall back to 7-Zip for legacy Deflate64 or ZipCrypto ZIPs
                    Err(ArchiveError::Unsupported(_)) if self.has_sevenzip() => {
                        self.sevenzip.extract(archive, options, cancel, on_progress)
                    }
                    other => other,
                }
            }
            _ => self.sevenzip.extract(archive, options, cancel, on_progress),
        }
    }

    fn list(&self, archive: &Path, password: Option<&str>) -> Result<ArchiveListing> {
        match detect_format(archive) {
            ArchiveFormat::Zip => match self.zip.list(archive, password) {
                Ok(listing) => Ok(listing),
                Err(_) if self.has_sevenzip() => self.sevenzip.list(archive, password),
                Err(e) => Err(e),
            },
            _ => self.sevenzip.list(archive, password),
        }
    }

    fn test(
        &self,
        archive: &Path,
        password: Option<&str>,
        threads: usize,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        match detect_format(archive) {
            ArchiveFormat::Zip => {
                match self.zip.test(archive, password, threads, cancel, on_progress) {
                    Err(ArchiveError::Unsupported(_)) if self.has_sevenzip() => {
                        self.sevenzip
                            .test(archive, password, threads, cancel, on_progress)
                    }
                    other => other,
                }
            }
            _ => self
                .sevenzip
                .test(archive, password, threads, cancel, on_progress),
        }
    }
}
