use fluxzip_core::{
    ArchiveEngine, ArchiveError, ArchiveFormat, ArchiveListing, CancelToken, CompressionSettings,
    ExtractOptions, OperationSummary, ProgressCallback, Result, detect_format,
};
use fluxzip_sevenzip_engine::SevenZipEngine;
use fluxzip_zip_engine::ParallelZipEngine;
use std::path::{Path, PathBuf};
use std::time::Instant;
mod staging;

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

    pub fn with_sevenzip_binary(binary: PathBuf) -> Self {
        Self { zip: ParallelZipEngine::new(), sevenzip: SevenZipEngine::with_binary(binary) }
    }

    /// Native metadata and bounded member previews; no extracted files or external programs.
    pub fn list_for_vfs(&self, archive: &Path, password: Option<&str>, cancel: &CancelToken) -> Result<ArchiveListing> {
        if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
        let listing = match detect_format(archive) {
            ArchiveFormat::Zip => self.zip.list_for_vfs(archive, cancel),
            _ => self.sevenzip.list_for_vfs(archive, password, cancel),
        }?;
        fluxzip_core::safety::vfs_validate(listing.entries.iter().map(|e| (e.path.as_str(), e.is_dir)))?;
        if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
        Ok(listing)
    }

    /// Native ZIP-only preview of an already authorized bounded snapshot.
    pub fn preview_zip_snapshot(bytes:&[u8],canonical:&str,cancel:&CancelToken,max_output:u64)->Result<Vec<u8>>{
        ParallelZipEngine::preview_snapshot(bytes,canonical,cancel,max_output)
    }

    pub fn preview_entry(&self, archive: &Path, canonical: &str, password: Option<&str>, cancel: &CancelToken) -> Result<Vec<u8>> {
        let name = fluxzip_core::safety::vfs_name(canonical)?;
        if name != canonical || name.is_empty() { return Err(ArchiveError::InvalidInput("Choose an exact virtual file path".into())); }
        if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
        match detect_format(archive) {
            ArchiveFormat::Zip => self.zip.preview_entry(archive, canonical, password, cancel),
            _ => self.sevenzip.preview_entry(archive, canonical, password, cancel),
        }
    }

    /// Native VFS: all actual bytes come from pinned content handles.
    pub fn list_for_vfs_pinned(&self,archive:&Path,format:ArchiveFormat,files:&[std::sync::Arc<std::sync::Mutex<std::fs::File>>],password:Option<&str>,cancel:&CancelToken)->Result<ArchiveListing>{
        if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
        let listing=if format==ArchiveFormat::Zip{
            self.zip.list_for_vfs_pinned(archive,files.to_vec(),cancel)?
        }else{self.sevenzip.list_for_vfs_open(format,archive,pinned_single(files)?,password,cancel)?};
        fluxzip_core::safety::vfs_validate(listing.entries.iter().map(|e|(e.path.as_str(),e.is_dir)))?;
        if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
        Ok(listing)
    }
    pub fn preview_entry_pinned(&self,archive:&Path,format:ArchiveFormat,files:&[std::sync::Arc<std::sync::Mutex<std::fs::File>>],canonical:&str,password:Option<&str>,cancel:&CancelToken)->Result<Vec<u8>>{
        let name=fluxzip_core::safety::vfs_name(canonical)?;
        if name!=canonical||name.is_empty(){return Err(ArchiveError::InvalidInput("Choose an exact virtual file path".into()))}
        if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
        if format==ArchiveFormat::Zip{self.zip.preview_entry_pinned(files.to_vec(),canonical,password,cancel)}
        else{self.sevenzip.preview_entry_open(format,archive,pinned_single(files)?,canonical,password,cancel)}
    }
    pub fn has_sevenzip(&self) -> bool {
        self.sevenzip.binary_path().is_some()
    }

    pub fn sevenzip_path(&self) -> Option<&Path> {
        self.sevenzip.binary_path()
    }
}

// Caller serializes operations per session. Clone shares cursor; reset it.
fn pinned_single(files:&[std::sync::Arc<std::sync::Mutex<std::fs::File>>])->Result<std::fs::File>{
    use std::io::{Seek,SeekFrom};
    if files.len()!=1{return Err(ArchiveError::Unsupported("Pinned 7z/TAR.ZST preview requires one archive file".into()))}
    let mut handle=files[0].lock().map_err(|_|ArchiveError::Other("Archive handle lock failed".into()))?.try_clone()?;
    handle.seek(SeekFrom::Start(0))?;Ok(handle)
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
        settings.validate_format_options()?;
        let start = Instant::now();
        let mut summary = staging::compress(inputs, output, settings, cancel, |staged, config| {
            match config.format {
                ArchiveFormat::Zip => self.zip.compress(inputs, staged, config, cancel, on_progress),
                _ => self.sevenzip.compress(inputs, staged, config, cancel, on_progress),
            }
        })?;
        summary.elapsed_ms = start.elapsed().as_millis().max(1) as u64;
        summary.speed_bytes_per_sec = summary.input_bytes as f64 / start.elapsed().as_secs_f64().max(0.001);
        Ok(summary)
    }

    fn extract(
        &self,
        archive: &Path,
        options: &ExtractOptions,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        let start = Instant::now();
        let listing = self.list(archive, options.password.as_deref())?;
        let mut summary = staging::extract(&listing, options, cancel, |staged| {
            match detect_format(archive) {
                ArchiveFormat::Zip => {
                    match self.zip.extract(archive, staged, cancel, on_progress) {
                        Err(ArchiveError::Unsupported(_)) if self.has_sevenzip() => {
                            // ZIP errors can occur after some entries were staged. Reset before fallback.
                            staging::clear_stage(&staged.output_dir)?;
                            self.sevenzip.extract(archive, staged, cancel, on_progress)
                        }
                        other => other,
                    }
                }
                _ => self.sevenzip.extract(archive, staged, cancel, on_progress),
            }
        })?;
        summary.elapsed_ms = start.elapsed().as_millis().max(1) as u64;
        summary.speed_bytes_per_sec = summary.output_bytes as f64 / start.elapsed().as_secs_f64().max(0.001);
        Ok(summary)
    }

    fn list(&self, archive: &Path, password: Option<&str>) -> Result<ArchiveListing> {
        match detect_format(archive) {
            ArchiveFormat::Zip => match self.zip.list(archive, password) {
                Ok(listing) => Ok(listing),
                Err(ArchiveError::Unsupported(_)) if self.has_sevenzip() => self.sevenzip.list(archive, password),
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
