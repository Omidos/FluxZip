use chrono::{DateTime, Utc};
use fluxzip_core::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveListing, CancelToken, CompressionSettings,
    ExtractOptions, OperationSummary, OverwritePolicy, ProgressCallback, ProgressEvent, Result,
};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use walkdir::WalkDir;

/// Multi-threaded native Rust `.tar.zst` compression, extraction, listing, and testing.
pub fn compress_tar_zst(
    inputs: &[PathBuf],
    output: &Path,
    settings: &CompressionSettings,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    settings.validate_format_options()?;
    if inputs.is_empty() {
        return Err(ArchiveError::InvalidInput("No input files specified".into()));
    }
    if output.exists() && settings.overwrite == OverwritePolicy::Error {
        return Err(ArchiveError::AlreadyExists(output.display().to_string()));
    }
    if output.exists() && settings.overwrite == OverwritePolicy::Skip {
        return Err(ArchiveError::AlreadyExists(output.display().to_string()));
    }
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let start = Instant::now();
    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    let mut total_files = 0u64;

    for input in inputs {
        if !input.exists() {
            return Err(ArchiveError::InvalidInput(format!(
                "Input path does not exist: {}",
                input.display()
            )));
        }
        let base = input
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("archive")
            .to_string();
        if input.is_file() {
            let sz = fs::metadata(input)?.len();
            total_bytes += sz;
            total_files += 1;
            files.push((input.clone(), base, false, sz));
        } else {
            for entry in WalkDir::new(input) {
                let entry = entry.map_err(|e| ArchiveError::Other(e.to_string()))?;
                let p = entry.path();
                if settings.excludes_input(p) { continue; }
                let rel = p.strip_prefix(input).unwrap_or(p);
                let name = if rel.as_os_str().is_empty() {
                    base.clone()
                } else {
                    format!("{}/{}", base, rel.to_string_lossy().replace('\\', "/"))
                };
                let is_dir = entry.file_type().is_dir();
                let sz = if is_dir {
                    0
                } else {
                    entry.metadata().map(|m| m.len()).unwrap_or(0)
                };
                if !is_dir {
                    total_bytes += sz;
                    total_files += 1;
                }
                files.push((p.to_path_buf(), name, is_dir, sz));
            }
        }
    }

    let pid = std::process::id();
    let tmp_path = PathBuf::from(format!("{}.fluxzip.{pid}.tmp", output.display()));

    let res = (|| -> Result<u64> {
        let out_file = File::create(&tmp_path)?;
        let zstd_level = map_level_to_zstd(settings.level);
        let mut encoder = zstd::stream::write::Encoder::new(BufWriter::with_capacity(256 * 1024, out_file), zstd_level)?;
        let threads = settings.effective_threads() as u32;
        let _ = encoder.multithread(threads);

        let mut tar_builder = tar::Builder::new(encoder);
        let mut bytes_processed = 0u64;
        let mut files_processed = 0u64;
        let mut last_emit = Instant::now();

        for (fs_path, archive_name, is_dir, size) in &files {
            if cancel.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            if *is_dir {
                tar_builder.append_dir(archive_name, fs_path)?;
            } else {
                let mut f = File::open(fs_path)?;
                tar_builder.append_file(archive_name, &mut f)?;
                bytes_processed += *size;
                files_processed += 1;

                if let Some(cb) = on_progress
                    && last_emit.elapsed().as_millis() >= 60
                {
                    last_emit = Instant::now();
                    let elapsed = start.elapsed().as_secs_f64().max(0.001);
                    let speed = bytes_processed as f64 / elapsed;
                    let pct = if total_bytes > 0 {
                        (bytes_processed as f64 / total_bytes as f64 * 100.0).min(100.0)
                    } else {
                        100.0
                    };
                    cb(ProgressEvent {
                        phase: "compress".into(),
                        bytes_processed,
                        total_bytes,
                        compressed_bytes: 0,
                        files_processed,
                        total_files,
                        current_entry: Some(archive_name.clone()),
                        speed_bytes_per_sec: speed,
                        eta_seconds: if speed > 1.0 && bytes_processed < total_bytes {
                            Some((total_bytes - bytes_processed) as f64 / speed)
                        } else {
                            None
                        },
                        percent: pct,
                        engine: "fluxzip-zstd".into(),
                        blocks_completed: (pct as u64).min(100),
                        blocks_total: 100,
                    });
                }
            }
        }

        let encoder = tar_builder.into_inner()?;
        let mut writer = encoder.finish()?;
        writer.flush()?;
        drop(writer);
        Ok(fs::metadata(&tmp_path)?.len())
    })();

    let output_bytes = match res {
        Ok(sz) => {
            if output.exists() && settings.overwrite == OverwritePolicy::Overwrite {
                let _ = fs::remove_file(output);
            }
            fs::rename(&tmp_path, output)?;
            sz
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }
    };

    if let Some(cb) = on_progress {
        let elapsed = start.elapsed().as_secs_f64().max(0.001);
        cb(ProgressEvent {
            phase: "compress".into(),
            bytes_processed: total_bytes,
            total_bytes,
            compressed_bytes: output_bytes,
            files_processed: total_files,
            total_files,
            current_entry: None,
            speed_bytes_per_sec: total_bytes as f64 / elapsed,
            eta_seconds: None,
            percent: 100.0,
            engine: "fluxzip-zstd".into(),
            blocks_completed: 100,
            blocks_total: 100,
        });
    }

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    let speed = total_bytes as f64 / (elapsed_ms as f64 / 1000.0);
    let ratio = if total_bytes > 0 {
        output_bytes as f64 / total_bytes as f64 * 100.0
    } else {
        100.0
    };

    Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
        engine: "fluxzip-zstd".into(),
        format: ArchiveFormat::TarZst,
        files_count: total_files,
        input_bytes: total_bytes,
        output_bytes,
        elapsed_ms,
        speed_bytes_per_sec: speed,
        ratio_percent: ratio,
        output_paths: vec![output.to_path_buf()],
    })
}

pub fn list_tar_zst(archive: &Path) -> Result<ArchiveListing> {
    let file = File::open(archive)?;
    let archive_size = file.metadata()?.len();
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))?;
    let mut tar = tar::Archive::new(decoder);

    let mut entries = Vec::new();
    let mut total_uncompressed = 0u64;

    for entry in tar.entries()? {
        let entry = entry.map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?;
        let path = entry
            .path()
            .map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        let is_dir = entry.header().entry_type().is_dir();
        let size = if is_dir { 0 } else { entry.size() };
        if !is_dir && !entry.header().entry_type().is_file() { return Err(ArchiveError::CorruptArchive(format!("Links or special entry in TAR: {path}"))); }
        fluxzip_core::safety::safe_archive_path(&path)?;
        total_uncompressed = total_uncompressed.checked_add(size).ok_or_else(|| ArchiveError::CorruptArchive("TAR size overflow".into()))?;
        fluxzip_core::safety::check_archive_size(total_uncompressed, archive_size)?;
        if entries.len() >= 1_000_000 { return Err(ArchiveError::InvalidInput("Archive contains too many entries".into())); }
        let modified = entry
            .header()
            .mtime()
            .ok()
            .and_then(|ts| DateTime::<Utc>::from_timestamp(ts as i64, 0));

        entries.push(ArchiveEntry {
            path,
            is_dir,
            uncompressed_size: size,
            compressed_size: 0,
            modified,
            crc32: None,
            encrypted: false,
            method: "Zstd".into(),
            has_block_index: false,
        });
    }

    Ok(ArchiveListing {
        path: archive.to_path_buf(),
        format: ArchiveFormat::TarZst,
        engine: "fluxzip-zstd".into(),
        encrypted: false,
        total_uncompressed,
        total_compressed: archive_size,
        entries,
    })
}

pub fn extract_tar_zst(
    archive: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    let start = Instant::now();
    let file = File::open(archive)?;
    let archive_size = file.metadata()?.len();
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))?;
    let mut tar = tar::Archive::new(decoder);

    fs::create_dir_all(&options.output_dir)?;

    let mut files_count = 0u64;
    let mut output_bytes = 0u64;
    let mut output_paths = Vec::new();

    for entry in tar.entries()? {
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        let mut entry = entry.map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?;
        let rel_path = entry
            .path()
            .map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?
            .to_path_buf();
        let rel_str = rel_path.to_string_lossy().replace('\\', "/");

        if !options.include.is_empty()
            && !options.include.iter().any(|inc| {
                let norm = inc.trim_end_matches('/');
                rel_str == norm || rel_str.starts_with(&format!("{norm}/"))
            })
        {
            continue;
        }

        let safe_rel = fluxzip_core::safety::safe_archive_path(&rel_str)?;
        if !entry.header().entry_type().is_dir() && !entry.header().entry_type().is_file() { return Err(ArchiveError::CorruptArchive(format!("Links or special entry in TAR: {rel_str}"))); }
        let dest = options.output_dir.join(&safe_rel);
        if entry.header().entry_type().is_dir() {
            fs::create_dir_all(&dest)?;
            continue;
        }

        if dest.exists() {
            match options.overwrite {
                OverwritePolicy::Error => {
                    return Err(ArchiveError::AlreadyExists(dest.display().to_string()));
                }
                OverwritePolicy::Skip => continue,
                OverwritePolicy::Overwrite => {}
            }
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut out = File::create(&dest)?;
        let mut n = 0u64;
        let mut buffer = vec![0u8; 128 * 1024];
        loop {
            if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
            let read = entry.read(&mut buffer)?;
            if read == 0 { break; }
            n += read as u64;
            fluxzip_core::safety::check_archive_size(output_bytes.saturating_add(n), archive_size)?;
            out.write_all(&buffer[..read])?;
        }
        output_bytes += n;
        files_count += 1;
        output_paths.push(dest);
    }

    if let Some(cb) = on_progress {
        let elapsed = start.elapsed().as_secs_f64().max(0.001);
        cb(ProgressEvent {
            phase: "extract".into(),
            bytes_processed: output_bytes,
            total_bytes: output_bytes,
            compressed_bytes: archive_size,
            files_processed: files_count,
            total_files: files_count,
            current_entry: None,
            speed_bytes_per_sec: output_bytes as f64 / elapsed,
            eta_seconds: None,
            percent: 100.0,
            engine: "fluxzip-zstd".into(),
            blocks_completed: 100,
            blocks_total: 100,
        });
    }

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
        engine: "fluxzip-zstd".into(),
        format: ArchiveFormat::TarZst,
        files_count,
        input_bytes: archive_size,
        output_bytes,
        elapsed_ms,
        speed_bytes_per_sec: output_bytes as f64 / (elapsed_ms as f64 / 1000.0),
        ratio_percent: if output_bytes > 0 {
            archive_size as f64 / output_bytes as f64 * 100.0
        } else {
            100.0
        },
        output_paths,
    })
}

pub fn test_tar_zst(
    archive: &Path,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    let start = Instant::now();
    let file = File::open(archive)?;
    let archive_size = file.metadata()?.len();
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))?;
    let mut tar = tar::Archive::new(decoder);

    let mut files_count = 0u64;
    let mut total_bytes = 0u64;
    let mut buf = vec![0u8; 64 * 1024];

    for entry in tar.entries()? {
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        let mut entry = entry.map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?;
        if !entry.header().entry_type().is_dir() {
            loop {
                let n = entry
                    .read(&mut buf)
                    .map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?;
                if n == 0 {
                    break;
                }
                total_bytes += n as u64;
            }
            files_count += 1;
        }
    }

    if let Some(cb) = on_progress {
        let elapsed = start.elapsed().as_secs_f64().max(0.001);
        cb(ProgressEvent {
            phase: "test".into(),
            bytes_processed: total_bytes,
            total_bytes,
            compressed_bytes: archive_size,
            files_processed: files_count,
            total_files: files_count,
            current_entry: None,
            speed_bytes_per_sec: total_bytes as f64 / elapsed,
            eta_seconds: None,
            percent: 100.0,
            engine: "fluxzip-zstd".into(),
            blocks_completed: 100,
            blocks_total: 100,
        });
    }

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
        engine: "fluxzip-zstd".into(),
        format: ArchiveFormat::TarZst,
        files_count,
        input_bytes: archive_size,
        output_bytes: total_bytes,
        elapsed_ms,
        speed_bytes_per_sec: total_bytes as f64 / (elapsed_ms as f64 / 1000.0),
        ratio_percent: if total_bytes > 0 {
            archive_size as f64 / total_bytes as f64 * 100.0
        } else {
            100.0
        },
        output_paths: vec![],
    })
}

fn map_level_to_zstd(level: u32) -> i32 {
    match level {
        0 => 1,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 5,
        5 => 7,
        6 => 9,
        7 => 12,
        8 => 16,
        _ => 19,
    }
}

/// Bounded, cancellable stream used only by the interactive TAR.ZST index.
/// TAR has no central directory: indexing requires scanning compressed data
/// to the end, but no file is extracted. Large archives can use the normal
/// archive-opening workflow instead of the interactive preview.
struct VfsScanReader<'a, R> { inner: R, consumed: u64, cancel: &'a CancelToken }
impl<R: Read> Read for VfsScanReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(std::io::Error::other("Archive preview cancelled"));
        }
        let remaining = (2u64 * 1024 * 1024 * 1024).saturating_sub(self.consumed);
        if buf.is_empty() { return Ok(0); }
        if remaining == 0 {
            return Err(std::io::Error::other("TAR.ZST interactive scan exceeds 2 GiB"));
        }
        let len = buf.len().min(remaining as usize);
        let read = self.inner.read(&mut buf[..len])?;
        self.consumed += read as u64;
        Ok(read)
    }
}

fn scan_tar_zst_vfs(archive: &Path, canonical: Option<&str>, cancel: &CancelToken) -> Result<(ArchiveListing, Option<Vec<u8>>)> {
    if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
    scan_tar_zst_open(archive,File::open(archive)?,canonical,cancel)
}
pub fn scan_tar_zst_open(archive:&Path,file:File,canonical:Option<&str>,cancel:&CancelToken)->Result<(ArchiveListing,Option<Vec<u8>>)>{
    use fluxzip_core::safety::{PREVIEW_BYTE_LIMIT, VFS_NODE_LIMIT, vfs_name, vfs_validate};
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    let result = (|| {
        let archive_size = file.metadata()?.len();
        let mut decoder = zstd::stream::read::Decoder::new(BufReader::new(file))?;
        decoder.window_log_max(27)?;
        let mut tar = tar::Archive::new(VfsScanReader { inner: decoder, consumed: 0, cancel });
        let mut entries = Vec::new();
        let mut total_uncompressed = 0u64;
        let mut found = None;
        for result in tar.entries()? {
            if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
            let mut entry = result.map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?;
            let path = entry.path().map_err(|e| ArchiveError::CorruptArchive(e.to_string()))?;
            let path = path.to_str().ok_or_else(|| ArchiveError::CorruptArchive("TAR contains a non-UTF-8 entry name".into()))?.replace('\\', "/");
            let is_dir = entry.header().entry_type().is_dir();
            if !is_dir && !entry.header().entry_type().is_file() {
                return Err(ArchiveError::CorruptArchive("TAR contains a link or special file".into()));
            }
            if entries.len() >= VFS_NODE_LIMIT {
                return Err(ArchiveError::InvalidInput("Too many TAR entries for the virtual filesystem".into()));
            }
            let name = vfs_name(&path)?;
            let size = if is_dir { 0 } else { entry.size() };
            total_uncompressed = total_uncompressed.checked_add(size)
                .ok_or_else(|| ArchiveError::CorruptArchive("TAR size overflow".into()))?;
            if total_uncompressed > 2 * 1024 * 1024 * 1024 {
                return Err(ArchiveError::InvalidInput("TAR.ZST interactive scan exceeds 2 GiB".into()));
            }
            let modified = entry.header().mtime().ok().and_then(|ts| i64::try_from(ts).ok()).and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0));
            if canonical.is_some_and(|target| target == name) {
                if found.is_some() || is_dir {
                    return Err(ArchiveError::CorruptArchive("Ambiguous TAR preview entry".into()));
                }
                if size > PREVIEW_BYTE_LIMIT {
                    return Err(ArchiveError::InvalidInput("Preview supports regular files up to 4 MiB".into()));
                }
                let mut bytes = Vec::with_capacity(size as usize);
                entry.by_ref().take(PREVIEW_BYTE_LIMIT + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 != size {
                    return Err(ArchiveError::CorruptArchive("TAR entry size mismatch".into()));
                }
                found = Some(bytes);
            }
            entries.push(ArchiveEntry {
                path, is_dir, uncompressed_size: size, compressed_size: 0, modified,
                crc32: None, encrypted: false, method: "Zstd".into(), has_block_index: false,
            });
        }
        vfs_validate(entries.iter().map(|e| (e.path.as_str(), e.is_dir)))?;
        if canonical.is_some() && found.is_none() {
            return Err(ArchiveError::InvalidInput("Archive entry is no longer available".into()));
        }
        Ok((ArchiveListing {path: archive.to_path_buf(), format: ArchiveFormat::TarZst,
            engine: "fluxzip-zstd".into(), encrypted: false, total_uncompressed,
            total_compressed: archive_size, entries}, found))
    })();
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    result
}

pub fn list_tar_zst_vfs(archive: &Path, cancel: &CancelToken) -> Result<ArchiveListing> {
    scan_tar_zst_vfs(archive, None, cancel).map(|(listing, _)| listing)
}

pub fn preview_tar_zst(archive: &Path, canonical: &str, cancel: &CancelToken) -> Result<Vec<u8>> {
    scan_tar_zst_vfs(archive, Some(canonical), cancel).map(|(_, bytes)| bytes.expect("validated preview"))
}
