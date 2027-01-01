use chrono::{DateTime, Utc};
use fluxzip_core::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveListing, CancelToken, CompressionSettings,
    ExtractOptions, OperationSummary, OverwritePolicy, ProgressCallback, ProgressEvent, Result,
};
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    ArchiveEntry as SzArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration,
    EncoderMethod, EntryDecision, Error as SzError, NtTime, Password,
};
use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

const ENGINE_NAME: &str = "fluxzip-7z-native";

/// sevenz-rust2 0.30.0 sets file attributes in `from_path` only on Unix.
/// On native Windows writes, 7z's technical listing otherwise lacks both
/// Folder and Attributes, so directories are indistinguishable from empty files
/// to our external listing parser. Retain all existing (including Unix mode)
/// metadata and supply the minimal DOS type bits only if absent.
fn ensure_type_attributes(mut entry: SzArchiveEntry) -> SzArchiveEntry {
    if !entry.has_windows_attributes {
        entry.has_windows_attributes = true;
        entry.windows_attributes = if entry.is_directory { 0x10 } else { 0x20 };
    }
    entry
}

/// Pure-Rust `.7z` compression via `sevenz-rust2` (used when no external `7z` binary is present, e.g. Android).
pub fn compress_7z_native(
    inputs: &[PathBuf],
    output: &Path,
    settings: &CompressionSettings,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    settings.validate_format_options()?;
    if settings.format != ArchiveFormat::SevenZip {
        return Err(ArchiveError::Unsupported("7z writer requires 7z format".into()));
    }
    if inputs.is_empty() {
        return Err(ArchiveError::InvalidInput("No input files specified".into()));
    }
    if settings.volume_size.is_some() {
        return Err(ArchiveError::Unsupported(
            "Split volumes are not supported by the built-in 7z engine".into(),
        ));
    }
    if output.exists() {
        match settings.overwrite {
            OverwritePolicy::Error | OverwritePolicy::Skip => {
                return Err(ArchiveError::AlreadyExists(output.display().to_string()));
            }
            OverwritePolicy::Overwrite => {}
        }
    }
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let start = Instant::now();
    let mut items = Vec::new();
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
            items.push((input.clone(), base, false, sz));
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
                items.push((p.to_path_buf(), name, is_dir, sz));
            }
        }
    }

    let pid = std::process::id();
    let tmp_path = PathBuf::from(format!("{}.fluxzip.{pid}.tmp", output.display()));

    let res = (|| -> Result<u64> {
        let mut writer = ArchiveWriter::create(&tmp_path).map_err(|e| map_sz_error(e, false))?;
        let level = settings.level.min(9);
        let threads = settings.effective_threads().max(1) as u32;
        let chunk_size = settings.block_size.max(1024 * 1024) as u64;
        let lzma2_cfg: EncoderConfiguration = if threads > 1 {
            Lzma2Options::from_level_mt(level, threads, chunk_size).into()
        } else {
            Lzma2Options::from_level(level).into()
        };

        if let Some(pw) = settings.password.as_deref()
            && !pw.is_empty()
        {
            let password = Password::from(pw);
            writer.set_encrypt_header(settings.encrypt_headers);
            writer.set_content_methods(vec![AesEncoderOptions::new(password).into(), lzma2_cfg]);
        } else {
            writer.set_encrypt_header(false);
            writer.set_content_methods(vec![lzma2_cfg]);
        }

        let mut bytes_processed = 0u64;
        let mut files_processed = 0u64;
        let mut last_emit = Instant::now();

        for (fs_path, archive_name, is_dir, size) in &items {
            if cancel.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            let entry = ensure_type_attributes(SzArchiveEntry::from_path(fs_path, archive_name.clone()));
            if *is_dir {
                writer
                    .push_archive_entry::<File>(entry, None)
                    .map_err(|e| map_sz_error(e, false))?;
            } else {
                let file = File::open(fs_path)?;
                writer
                    .push_archive_entry(entry, Some(file))
                    .map_err(|e| map_sz_error(e, false))?;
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
                    let eta = if pct > 1.0 && pct < 100.0 {
                        Some(elapsed * (100.0 - pct) / pct)
                    } else {
                        None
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
                        eta_seconds: eta,
                        percent: pct,
                        engine: ENGINE_NAME.into(),
                        blocks_completed: files_processed,
                        blocks_total: total_files.max(1),
                    });
                }
            }
        }

        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }

        writer.finish()?;
        Ok(fs::metadata(&tmp_path)?.len())
    })();

    let output_bytes = match res {
        Ok(sz) => {
            if output.exists() {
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

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    let speed = total_bytes as f64 / (elapsed_ms as f64 / 1000.0);
    let ratio = if total_bytes > 0 {
        output_bytes as f64 / total_bytes as f64 * 100.0
    } else {
        100.0
    };

    if let Some(cb) = on_progress {
        cb(ProgressEvent {
            phase: "compress".into(),
            bytes_processed: total_bytes,
            total_bytes,
            compressed_bytes: output_bytes,
            files_processed: total_files,
            total_files,
            current_entry: None,
            speed_bytes_per_sec: speed,
            eta_seconds: None,
            percent: 100.0,
            engine: ENGINE_NAME.into(),
            blocks_completed: total_files.max(1),
            blocks_total: total_files.max(1),
        });
    }

    Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
        engine: ENGINE_NAME.into(),
        format: ArchiveFormat::SevenZip,
        files_count: total_files,
        input_bytes: total_bytes,
        output_bytes,
        elapsed_ms,
        speed_bytes_per_sec: speed,
        ratio_percent: ratio,
        output_paths: vec![output.to_path_buf()],
    })
}

/// Pure-Rust `.7z` extraction via `sevenz-rust2`.
pub fn extract_7z_native(
    archive: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    let start = Instant::now();
    let archive_size = fs::metadata(archive)?.len();
    let has_password = options.password.as_deref().is_some_and(|p| !p.is_empty());
    let password = make_password(options.password.as_deref());

    let mut reader = ArchiveReader::open(archive, password)
        .map_err(|e| map_sz_error(e, has_password))?;
    reader.set_thread_count(options.effective_threads().max(1) as u32);

    let total_bytes: u64 = reader
        .archive()
        .files
        .iter()
        .filter(|e| !e.is_directory)
        .map(|e| e.size)
        .sum();
    let total_files: u64 = reader
        .archive()
        .files
        .iter()
        .filter(|e| !e.is_directory)
        .count() as u64;
    let encrypted = (0..reader.archive().files.len())
        .any(|i| reader.archive().is_file_encrypted(i));

    fs::create_dir_all(&options.output_dir)?;

    let mut bytes_processed = 0u64;
    let mut files_processed = 0u64;
    let mut last_emit = Instant::now();
    let mut cancelled = false;
    let mut io_err: Option<ArchiveError> = None;

    let include = &options.include;
    let overwrite = options.overwrite;
    let out_dir = &options.output_dir;

    let iter_res = reader.for_each_entries_with_decision(|entry, entry_reader| {
        if cancel.is_cancelled() {
            cancelled = true;
            return Ok(EntryDecision::Stop);
        }

        let norm_name = entry.name.replace('\\', "/");
        if !matches_include(&norm_name, include) {
            return Ok(EntryDecision::Continue);
        }

        let Some(rel_path) = sanitize_entry_path(&norm_name) else {
            io_err = Some(ArchiveError::CorruptArchive(format!("Unsafe path in archive: {norm_name}")));
            return Ok(EntryDecision::Stop);
        };
        let dest = out_dir.join(rel_path);

        if entry.is_directory {
            if let Err(e) = fs::create_dir_all(&dest) {
                io_err = Some(ArchiveError::Io(e));
                return Ok(EntryDecision::Stop);
            }
            return Ok(EntryDecision::Continue);
        }

        if dest.exists() {
            match overwrite {
                OverwritePolicy::Skip => return Ok(EntryDecision::Continue),
                OverwritePolicy::Error => {
                    io_err = Some(ArchiveError::AlreadyExists(dest.display().to_string()));
                    return Ok(EntryDecision::Stop);
                }
                OverwritePolicy::Overwrite => {}
            }
        }

        if let Some(parent) = dest.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            io_err = Some(ArchiveError::Io(e));
            return Ok(EntryDecision::Stop);
        }

        let file = match File::create(&dest) {
            Ok(f) => f,
            Err(e) => {
                io_err = Some(ArchiveError::Io(e));
                return Ok(EntryDecision::Stop);
            }
        };
        let mut writer = BufWriter::with_capacity(256 * 1024, file);
        let mut file_bytes = 0u64;
        let mut buf = [0u8; 128 * 1024];
        loop {
            if cancel.is_cancelled() {
                cancelled = true;
                let _ = fs::remove_file(&dest);
                return Ok(EntryDecision::Stop);
            }
            match entry_reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    file_bytes = file_bytes.saturating_add(n as u64);
                    if file_bytes > entry.size { io_err = Some(ArchiveError::CorruptArchive("7z entry exceeds declared size".into())); return Ok(EntryDecision::Stop); }
                    if let Err(e) = std::io::Write::write_all(&mut writer, &buf[..n]) {
                        io_err = Some(ArchiveError::Io(e));
                        return Ok(EntryDecision::Stop);
                    }
                    bytes_processed += n as u64;
                }
                Err(e) => {
                    let _ = fs::remove_file(&dest);
                    return Err(SzError::Io(e, norm_name.into()));
                }
            }
        }
        if let Err(e) = std::io::Write::flush(&mut writer) {
            io_err = Some(ArchiveError::Io(e));
            return Ok(EntryDecision::Stop);
        }

        files_processed += 1;
        if let Some(cb) = on_progress
            && last_emit.elapsed().as_millis() >= 60
        {
            last_emit = Instant::now();
            let elapsed = start.elapsed().as_secs_f64().max(0.001);
            let pct = if total_bytes > 0 {
                (bytes_processed as f64 / total_bytes as f64 * 100.0).min(100.0)
            } else {
                100.0
            };
            cb(ProgressEvent {
                phase: "extract".into(),
                bytes_processed,
                total_bytes,
                compressed_bytes: archive_size,
                files_processed,
                total_files,
                current_entry: Some(norm_name),
                speed_bytes_per_sec: bytes_processed as f64 / elapsed,
                eta_seconds: if pct > 1.0 && pct < 100.0 {
                    Some(elapsed * (100.0 - pct) / pct)
                } else {
                    None
                },
                percent: pct,
                engine: ENGINE_NAME.into(),
                blocks_completed: files_processed,
                blocks_total: total_files.max(1),
            });
        }

        Ok(EntryDecision::Continue)
    });

    if cancelled {
        return Err(ArchiveError::Cancelled);
    }
    if let Some(e) = io_err {
        return Err(e);
    }
    iter_res.map_err(|e| map_sz_error(e, encrypted || has_password))?;

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    let speed = bytes_processed as f64 / (elapsed_ms as f64 / 1000.0);

    if let Some(cb) = on_progress {
        cb(ProgressEvent {
            phase: "extract".into(),
            bytes_processed: total_bytes.max(bytes_processed),
            total_bytes: total_bytes.max(bytes_processed),
            compressed_bytes: archive_size,
            files_processed,
            total_files,
            current_entry: None,
            speed_bytes_per_sec: speed,
            eta_seconds: None,
            percent: 100.0,
            engine: ENGINE_NAME.into(),
            blocks_completed: total_files.max(1),
            blocks_total: total_files.max(1),
        });
    }

    Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
        engine: ENGINE_NAME.into(),
        format: ArchiveFormat::SevenZip,
        files_count: files_processed,
        input_bytes: archive_size,
        output_bytes: bytes_processed,
        elapsed_ms,
        speed_bytes_per_sec: speed,
        ratio_percent: if bytes_processed > 0 {
            archive_size as f64 / bytes_processed as f64 * 100.0
        } else {
            100.0
        },
        output_paths: vec![options.output_dir.clone()],
    })
}

/// Pure-Rust `.7z` listing via `sevenz-rust2`.
pub fn list_7z_native(archive: &Path, password: Option<&str>) -> Result<ArchiveListing> {
    let has_password = password.is_some_and(|p| !p.is_empty());
    let reader = ArchiveReader::open(archive, make_password(password))
        .map_err(|e| map_sz_error(e, has_password))?;

    let sz_arch = reader.archive();
    let mut entries = Vec::with_capacity(sz_arch.files.len());
    let mut any_encrypted = false;

    for (idx, e) in sz_arch.files.iter().enumerate() {
        let encrypted = sz_arch.is_file_encrypted(idx);
        if encrypted {
            any_encrypted = true;
        }
        let method = describe_entry_method(sz_arch, idx, encrypted);
        let modified = if e.has_last_modified_date {
            nt_time_to_utc(e.last_modified_date)
        } else {
            None
        };
        entries.push(ArchiveEntry {
            path: e.name.replace('\\', "/"),
            is_dir: e.is_directory,
            uncompressed_size: e.size,
            compressed_size: e.compressed_size,
            modified,
            crc32: if e.has_crc { Some(e.crc as u32) } else { None },
            encrypted,
            method,
            has_block_index: false,
        });
    }

    let total_uncompressed = entries.iter().fold(0u64, |sum,e| sum.saturating_add(e.uncompressed_size));
    let total_compressed: u64 = sz_arch.pack_sizes().iter().fold(0u64, |sum,n| sum.saturating_add(*n));

    Ok(ArchiveListing {
        path: archive.to_path_buf(),
        format: ArchiveFormat::SevenZip,
        engine: ENGINE_NAME.into(),
        encrypted: any_encrypted,
        total_uncompressed,
        total_compressed,
        entries,
    })
}

/// Match a native 7z member by canonical name. No external process, temporary
/// extraction, wildcard selector, or unchecked memory allocation is involved.
pub fn preview_7z_native(archive: &Path, canonical: &str, password: Option<&str>, cancel: &CancelToken) -> Result<Vec<u8>> {
    if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
    preview_7z_open(File::open(archive)?,canonical,password,cancel)
}
pub fn preview_7z_open(file:File,canonical:&str,password:Option<&str>,cancel:&CancelToken)->Result<Vec<u8>>{
    use fluxzip_core::safety::{PREVIEW_BYTE_LIMIT, vfs_name, vfs_validate};
    use std::collections::HashSet;
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    let has_password = password.is_some_and(|p| !p.is_empty());
    let mut reader = ArchiveReader::new_with_memory_limit(file, make_password(password), 128 * 1024)
        .map_err(|e| map_sz_error(e, has_password))?;
    reader.set_thread_count(1);
    let sz = reader.archive();
    for file in &sz.files { validate_vfs_7z_entry(file)?; }
    vfs_validate(sz.files.iter().map(|e| (e.name.as_str(), e.is_directory)))?;
    let selected = sz.files.iter().position(|f| vfs_name(&f.name).is_ok_and(|n| n == canonical))
        .ok_or_else(|| ArchiveError::InvalidInput("Archive entry is no longer available".into()))?;
    let file = &sz.files[selected];
    let expected = file.size;
    if file.is_directory || expected > PREVIEW_BYTE_LIMIT {
        return Err(ArchiveError::InvalidInput("Preview supports regular files up to 4 MiB".into()));
    }
    if !file.has_stream {
        return if expected == 0 { Ok(Vec::new()) } else { Err(ArchiveError::CorruptArchive("Missing 7z file data".into())) };
    }
    let block = sz.stream_map.file_block_index.get(selected).copied().flatten()
        .ok_or_else(|| ArchiveError::CorruptArchive("Missing 7z block index".into()))?;
    let first = *sz.stream_map.block_first_file_index.get(block)
        .ok_or_else(|| ArchiveError::CorruptArchive("Missing 7z first file index".into()))?;
    let before = sz.files.get(first..selected).ok_or_else(|| ArchiveError::CorruptArchive("Invalid solid block range".into()))?;
    let scan = before.iter().try_fold(0u64, |sum, f| sum.checked_add(f.size))
        .ok_or_else(|| ArchiveError::CorruptArchive("Solid block size overflow".into()))?;
    if scan > 128 * 1024 * 1024 {
        return Err(ArchiveError::InvalidInput("Preview would decode too much preceding solid archive data; extract this file instead".into()));
    }
    let preceding: HashSet<String> = before.iter().map(|f| f.name.clone()).collect();
    let raw_name = file.name.clone();
    let mut bytes = Vec::with_capacity(expected as usize);
    let mut found = false;
    let mut failure = None;
    let result = reader.for_each_entries_with_decision(|member, input| {
        if cancel.is_cancelled() {
            failure = Some(ArchiveError::Cancelled);
            return Ok(EntryDecision::Stop);
        }
        if found { return Ok(EntryDecision::Stop); }
        let target = member.name == raw_name;
        if !target && !preceding.contains(&member.name) { return Ok(EntryDecision::SkipBlock); }
        let mut buf = [0u8; 64 * 1024];
        let mut size = 0u64;
        loop {
            if cancel.is_cancelled() {
                failure = Some(ArchiveError::Cancelled);
                return Ok(EntryDecision::Stop);
            }
            let n = input.read(&mut buf).map_err(|e| SzError::Io(e, member.name.clone().into()))?;
            if n == 0 { break; }
            size = size.saturating_add(n as u64);
            if size > member.size || (target && size > PREVIEW_BYTE_LIMIT) {
                failure = Some(ArchiveError::CorruptArchive("7z member exceeds declared size".into()));
                return Ok(EntryDecision::Stop);
            }
            if target { bytes.extend_from_slice(&buf[..n]); }
        }
        if size != member.size {
            failure = Some(ArchiveError::CorruptArchive("7z member size mismatch".into()));
            return Ok(EntryDecision::Stop);
        }
        if target { found = true; }
        // Finish the member to let the decoder perform integrity checks, then stop
        // before any further member data is read.
        Ok(EntryDecision::Continue)
    });
    if let Some(error) = failure { return Err(error); }
    result.map_err(|e| map_sz_error(e, has_password))?;
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    if !found || bytes.len() as u64 != expected { return Err(ArchiveError::CorruptArchive("Could not read the selected 7z entry".into())); }
    Ok(bytes)
}

fn validate_vfs_7z_entry(file: &SzArchiveEntry) -> Result<()> {
    let unix_kind = (file.windows_attributes >> 16) & 0xF000;
    if file.is_anti_item || (file.has_windows_attributes &&
        (file.windows_attributes & 0x400 != 0 || !matches!(unix_kind, 0 | 0x4000 | 0x8000))) {
        return Err(ArchiveError::CorruptArchive("Links or special entries in 7z archives are not supported".into()));
    }
    Ok(())
}

pub fn list_7z_vfs(archive: &Path, password: Option<&str>, cancel: &CancelToken) -> Result<ArchiveListing> {
    if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
    list_7z_open(archive,File::open(archive)?,password,cancel)
}
pub fn list_7z_open(archive:&Path,file:File,password:Option<&str>,cancel:&CancelToken)->Result<ArchiveListing>{
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    let has_password = password.is_some_and(|p| !p.is_empty());
    let reader = ArchiveReader::new_with_memory_limit(file, make_password(password), 128 * 1024)
        .map_err(|e| map_sz_error(e, has_password))?;
    let sz = reader.archive();
    for e in &sz.files {
        if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
        validate_vfs_7z_entry(e)?;
    }
    fluxzip_core::safety::vfs_validate(sz.files.iter().map(|e| (e.name.as_str(),e.is_directory)))?;
    let entries = sz.files.iter().enumerate().map(|(i,e)| ArchiveEntry {
        path: e.name.replace('\\', "/"), is_dir: e.is_directory, uncompressed_size: e.size,
        compressed_size: e.compressed_size, modified: if e.has_last_modified_date { nt_time_to_utc(e.last_modified_date) } else { None },
        crc32: if e.has_crc { Some(e.crc as u32) } else { None }, encrypted: sz.is_file_encrypted(i),
        method: describe_entry_method(sz, i, sz.is_file_encrypted(i)), has_block_index: false,
    }).collect::<Vec<_>>();
    let total_uncompressed=entries.iter().try_fold(0u64, |sum,e| sum.checked_add(e.uncompressed_size))
        .ok_or_else(|| ArchiveError::CorruptArchive("7z size overflow".into()))?;
    let total_compressed=sz.pack_sizes().iter().fold(0u64, |sum,n| sum.saturating_add(*n));
    Ok(ArchiveListing {path: archive.to_path_buf(), format: ArchiveFormat::SevenZip, engine: ENGINE_NAME.into(),
        encrypted: entries.iter().any(|e|e.encrypted), total_uncompressed, total_compressed, entries})
}

/// Pure-Rust `.7z` integrity test via `sevenz-rust2`.
pub fn test_7z_native(
    archive: &Path,
    password: Option<&str>,
    threads: usize,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    let start = Instant::now();
    let archive_size = fs::metadata(archive)?.len();
    let has_password = password.is_some_and(|p| !p.is_empty());

    let mut reader = ArchiveReader::open(archive, make_password(password))
        .map_err(|e| map_sz_error(e, has_password))?;
    let eff_threads = if threads == 0 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
    } else {
        threads.max(1)
    };
    reader.set_thread_count(eff_threads as u32);

    let total_bytes: u64 = reader
        .archive()
        .files
        .iter()
        .filter(|e| !e.is_directory)
        .map(|e| e.size)
        .sum();
    let total_files: u64 = reader
        .archive()
        .files
        .iter()
        .filter(|e| !e.is_directory)
        .count() as u64;
    let encrypted = (0..reader.archive().files.len())
        .any(|i| reader.archive().is_file_encrypted(i));

    let mut bytes_processed = 0u64;
    let mut files_processed = 0u64;
    let mut last_emit = Instant::now();
    let mut cancelled = false;

    let iter_res = reader.for_each_entries_with_decision(|entry, entry_reader| {
        if cancel.is_cancelled() {
            cancelled = true;
            return Ok(EntryDecision::Stop);
        }
        if !entry.is_directory {
            let n = io::copy(entry_reader, &mut io::sink())
                .map_err(|e| SzError::Io(e, entry.name.clone().into()))?;
            bytes_processed += n;
            files_processed += 1;

            if let Some(cb) = on_progress
                && last_emit.elapsed().as_millis() >= 60
            {
                last_emit = Instant::now();
                let elapsed = start.elapsed().as_secs_f64().max(0.001);
                let pct = if total_bytes > 0 {
                    (bytes_processed as f64 / total_bytes as f64 * 100.0).min(100.0)
                } else {
                    100.0
                };
                cb(ProgressEvent {
                    phase: "test".into(),
                    bytes_processed,
                    total_bytes,
                    compressed_bytes: archive_size,
                    files_processed,
                    total_files,
                    current_entry: Some(entry.name.replace('\\', "/")),
                    speed_bytes_per_sec: bytes_processed as f64 / elapsed,
                    eta_seconds: None,
                    percent: pct,
                    engine: ENGINE_NAME.into(),
                    blocks_completed: files_processed,
                    blocks_total: total_files.max(1),
                });
            }
        }
        Ok(EntryDecision::Continue)
    });

    if cancelled {
        return Err(ArchiveError::Cancelled);
    }
    iter_res.map_err(|e| map_sz_error(e, encrypted || has_password))?;

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    let speed = bytes_processed as f64 / (elapsed_ms as f64 / 1000.0);

    if let Some(cb) = on_progress {
        cb(ProgressEvent {
            phase: "test".into(),
            bytes_processed: total_bytes.max(bytes_processed),
            total_bytes: total_bytes.max(bytes_processed),
            compressed_bytes: archive_size,
            files_processed,
            total_files,
            current_entry: None,
            speed_bytes_per_sec: speed,
            eta_seconds: None,
            percent: 100.0,
            engine: ENGINE_NAME.into(),
            blocks_completed: total_files.max(1),
            blocks_total: total_files.max(1),
        });
    }

    Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
        engine: ENGINE_NAME.into(),
        format: ArchiveFormat::SevenZip,
        files_count: files_processed,
        input_bytes: archive_size,
        output_bytes: bytes_processed,
        elapsed_ms,
        speed_bytes_per_sec: speed,
        ratio_percent: 100.0,
        output_paths: vec![],
    })
}

fn make_password(pw: Option<&str>) -> Password {
    match pw {
        Some(s) if !s.is_empty() => Password::from(s),
        _ => Password::empty(),
    }
}

fn nt_time_to_utc(nt: NtTime) -> Option<DateTime<Utc>> {
    let st: SystemTime = nt.into();
    Some(DateTime::<Utc>::from(st))
}

fn describe_entry_method(arch: &sevenz_rust2::Archive, idx: usize, encrypted: bool) -> String {
    let block_idx = arch.stream_map.file_block_index.get(idx).copied().flatten();
    if let Some(bi) = block_idx
        && let Some(block) = arch.blocks.get(bi)
    {
        let mut names = Vec::new();
        for coder in &block.coders {
            let id = coder.encoder_method_id();
            let label = if id == EncoderMethod::ID_LZMA2 {
                "LZMA2"
            } else if id == EncoderMethod::ID_LZMA {
                "LZMA"
            } else if id == EncoderMethod::ID_COPY {
                "Copy"
            } else if id == EncoderMethod::ID_BZIP2 {
                "BZip2"
            } else if id == EncoderMethod::ID_PPMD {
                "PPMd"
            } else if id == EncoderMethod::ID_AES256_SHA256 {
                "AES-256"
            } else {
                continue;
            };
            if !names.contains(&label) {
                names.push(label);
            }
        }
        if !names.is_empty() {
            return names.join(" + ");
        }
    }
    if encrypted {
        "7z + AES-256".into()
    } else {
        "7z".into()
    }
}

fn matches_include(entry_path: &str, include: &[String]) -> bool {
    if include.is_empty() {
        return true;
    }
    include.iter().any(|inc| {
        let norm = inc.replace('\\', "/").trim_end_matches('/').to_string();
        entry_path == norm || entry_path.starts_with(&format!("{norm}/"))
    })
}

fn sanitize_entry_path(raw: &str) -> Option<PathBuf> {
    fluxzip_core::safety::safe_archive_path(raw).ok().filter(|p| !p.as_os_str().is_empty())
}

fn map_sz_error(err: SzError, encrypted_or_pw: bool) -> ArchiveError {
    match err {
        SzError::PasswordRequired => ArchiveError::PasswordRequired,
        SzError::MaybeBadPassword(_) => ArchiveError::WrongPassword,
        SzError::ChecksumVerificationFailed if encrypted_or_pw => ArchiveError::WrongPassword,
        SzError::ChecksumVerificationFailed => {
            ArchiveError::CorruptArchive("CRC verification failed".into())
        }
        SzError::NextHeaderCrcMismatch if encrypted_or_pw => ArchiveError::WrongPassword,
        SzError::NextHeaderCrcMismatch => {
            ArchiveError::CorruptArchive("Header CRC mismatch".into())
        }
        SzError::BadSignature(_) => {
            ArchiveError::CorruptArchive("Invalid 7z archive signature".into())
        }
        SzError::UnsupportedCompressionMethod(m) => {
            ArchiveError::Unsupported(format!("Unsupported 7z method: {m}"))
        }
        SzError::Unsupported(msg) => ArchiveError::Unsupported(msg.into_owned()),
        SzError::Io(e, ctx) => {
            let msg = format!("{ctx}: {e}").to_ascii_lowercase();
            if encrypted_or_pw
                && (msg.contains("password") || msg.contains("crc") || msg.contains("corrupt"))
            {
                ArchiveError::WrongPassword
            } else {
                ArchiveError::Io(e)
            }
        }
        SzError::FileOpen(e, _) => ArchiveError::Io(e),
        other => ArchiveError::Other(other.to_string()),
    }
}


#[cfg(test)]
mod type_attribute_tests {
    use super::*;

    #[test]
    fn synthetic_windows_entries_keep_directory_and_empty_file_distinct() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("folder");
        let empty = temp.path().join("empty.txt");
        fs::create_dir(&folder).unwrap();
        fs::write(&empty, b"").unwrap();
        let mut d = SzArchiveEntry::from_path(&folder, "folder".into());
        let mut f = SzArchiveEntry::from_path(&empty, "empty.txt".into());
        // Force the representation sevenz-rust2's from_path yields on Windows,
        // including when this test runs on Unix.
        for entry in [&mut d, &mut f] {
            entry.has_windows_attributes = false;
            entry.windows_attributes = 0;
        }
        let d = ensure_type_attributes(d);
        let f = ensure_type_attributes(f);
        assert!(d.has_windows_attributes && f.has_windows_attributes);
        assert_eq!(d.windows_attributes, 0x10);
        assert_eq!(f.windows_attributes, 0x20);

        let mut prior = SzArchiveEntry::from_path(&folder, "folder".into());
        prior.has_windows_attributes = true;
        prior.windows_attributes = 0x41ED_8010; // POSIX dir mode + flag + DOS dir bit
        assert_eq!(ensure_type_attributes(prior).windows_attributes, 0x41ED_8010);

        let archive = temp.path().join("synthetic.7z");
        let mut writer = ArchiveWriter::create(&archive).unwrap();
        writer.push_archive_entry::<File>(d, None).unwrap();
        writer.push_archive_entry(f, Some(File::open(empty).unwrap())).unwrap();
        writer.finish().unwrap();
        let native = list_7z_native(&archive, None).unwrap();
        assert!(native.entries.iter().any(|e| e.path == "folder" && e.is_dir));
        assert!(native.entries.iter().any(|e| e.path == "empty.txt" && !e.is_dir && e.uncompressed_size == 0));
        // The application also lists native archives via its external engine
        // when installed. Both physical CI platforms have 7-Zip configured.
        let external = crate::SevenZipEngine::new();
        if external.binary_path().is_some() {
            use fluxzip_core::ArchiveEngine;
            let listing = external.list(&archive, None).unwrap();
            assert_eq!(listing.entries.iter().filter(|e| e.is_dir).count(), 1);
            assert!(listing.entries.iter().any(|e| e.path == "folder" && e.is_dir));
            assert!(listing.entries.iter().any(|e| e.path == "empty.txt" && !e.is_dir && e.uncompressed_size == 0));
        }
    }
}
