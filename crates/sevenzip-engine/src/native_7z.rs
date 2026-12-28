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

/// Pure-Rust `.7z` compression via `sevenz-rust2` (used when no external `7z` binary is present, e.g. Android).
pub fn compress_7z_native(
    inputs: &[PathBuf],
    output: &Path,
    settings: &CompressionSettings,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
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
            let entry = SzArchiveEntry::from_path(fs_path, archive_name.clone());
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
