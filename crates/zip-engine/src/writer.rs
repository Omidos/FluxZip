use crate::crc32_combine::crc32_combine;
use crate::crypto::{AES256_AUTH_CODE_LEN, AES256_PW_VERIFY_LEN, AES256_SALT_LEN, WinZipAesEncryptor};
use crate::volumes::VolumeWriter;
use crate::zip_format::*;
use chrono::{DateTime, Utc};
use flate2::{Compress, Compression, FlushCompress};
use fluxzip_core::{
    ArchiveError, ArchiveFormat, CancelToken, CompressionSettings, OperationSummary,
    ProgressCallback, ProgressEvent, Result,
};
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use walkdir::WalkDir;

struct InputItem {
    fs_path: PathBuf,
    archive_name: String,
    is_dir: bool,
    size: u64,
    modified: DateTime<Utc>,
    unix_mode: u32,
}

struct CentralDirRecord {
    name_bytes: Vec<u8>,
    method: u16,
    actual_method: u16,
    flags: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
    unix_mode: u32,
    is_dir: bool,
    encrypted: bool,
    block_spans: Vec<BlockSpan>,
}

struct CompressedChunk {
    data: Vec<u8>,
    uncompressed_len: usize,
    crc32: u32,
}

pub fn compress_zip(
    inputs: &[PathBuf],
    output: &Path,
    settings: &CompressionSettings,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    if inputs.is_empty() {
        return Err(ArchiveError::InvalidInput("No input files specified".into()));
    }

    let start = Instant::now();
    let items = collect_inputs(inputs)?;
    let total_files = items.iter().filter(|i| !i.is_dir).count() as u64;
    let total_bytes: u64 = items.iter().map(|i| i.size).sum();

    let block_size = settings.effective_block_size();
    let threads = settings.effective_threads();
    let level = settings.level.min(9);

    let total_blocks: u64 = items
        .iter()
        .filter(|i| !i.is_dir)
        .map(|i| if i.size == 0 { 1 } else { i.size.div_ceil(block_size as u64) })
        .sum::<u64>()
        .max(1);

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| ArchiveError::Other(format!("Failed to build thread pool: {e}")))?;

    let mut writer = VolumeWriter::new(output, settings.volume_size, settings.overwrite)?;
    let mut central_records = Vec::with_capacity(items.len());

    let mut bytes_processed = 0u64;
    let mut files_processed = 0u64;
    let mut blocks_completed = 0u64;
    let mut last_emit = Instant::now();

    let batch_blocks = (threads * 2).clamp(4, 32);

    for item in &items {
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }

        let local_header_offset = writer.position();
        let name_bytes = item.archive_name.as_bytes().to_vec();
        let (dos_time, dos_date) = datetime_to_dos(item.modified);

        if item.is_dir {
            write_local_header(
                &mut writer,
                &name_bytes,
                METHOD_STORE,
                FLAG_UTF8,
                dos_time,
                dos_date,
                0,
                0,
                0,
                false,
                None,
            )?;
            central_records.push(CentralDirRecord {
                name_bytes,
                method: METHOD_STORE,
                actual_method: METHOD_STORE,
                flags: FLAG_UTF8,
                dos_time,
                dos_date,
                crc32: 0,
                compressed_size: 0,
                uncompressed_size: 0,
                local_header_offset,
                unix_mode: item.unix_mode,
                is_dir: true,
                encrypted: false,
                block_spans: Vec::new(),
            });
            continue;
        }

        let encrypted = settings.password.as_ref().is_some_and(|p| !p.is_empty());
        let actual_method = if level == 0 || item.size == 0 {
            METHOD_STORE
        } else {
            METHOD_DEFLATE
        };
        let header_method = if encrypted {
            METHOD_WINZIP_AES
        } else {
            actual_method
        };

        let use_zip64_dd = item.size >= 0xFFFF_0000;
        let mut flags = FLAG_UTF8 | FLAG_DATA_DESCRIPTOR;
        if encrypted {
            flags |= FLAG_ENCRYPTED;
        }

        let aes_extra = if encrypted {
            Some(encode_winzip_aes_extra(actual_method))
        } else {
            None
        };

        write_local_header(
            &mut writer,
            &name_bytes,
            header_method,
            flags,
            dos_time,
            dos_date,
            0,
            0,
            0,
            use_zip64_dd,
            aes_extra.as_deref(),
        )?;

        let mut encryptor = if encrypted {
            let enc = WinZipAesEncryptor::new(settings.password.as_deref().unwrap_or(""));
            writer.write_all(&enc.header())?;
            Some(enc)
        } else {
            None
        };

        let mut file = File::open(&item.fs_path)?;
        let mut entry_crc = 0u32;
        let mut entry_compressed_payload = 0u64;
        let mut entry_uncompressed = 0u64;
        let mut block_spans = Vec::new();

        if item.size == 0 {
            blocks_completed += 1;
        } else {
            let mut eof = false;
            while !eof {
                if cancel.is_cancelled() {
                    return Err(ArchiveError::Cancelled);
                }

                // Read a bounded batch of blocks into memory (max batch_blocks * block_size)
                let mut raw_chunks: Vec<(Vec<u8>, bool)> = Vec::with_capacity(batch_blocks);
                for _ in 0..batch_blocks {
                    let mut buf = vec![0u8; block_size];
                    let mut filled = 0;
                    while filled < block_size {
                        let n = file.read(&mut buf[filled..])?;
                        if n == 0 {
                            eof = true;
                            break;
                        }
                        filled += n;
                    }
                    if filled == 0 {
                        break;
                    }
                    buf.truncate(filled);
                    // Peek if we are at EOF by checking if filled < block_size or entry_uncompressed + sum == item.size
                    raw_chunks.push((buf, false));
                    if eof {
                        break;
                    }
                }

                if raw_chunks.is_empty() {
                    break;
                }

                // Mark the very last chunk of the file if we reached EOF or exact known file size
                let batch_raw_bytes: u64 = raw_chunks.iter().map(|(b, _)| b.len() as u64).sum();
                let is_last_batch = eof || (entry_uncompressed + batch_raw_bytes >= item.size);
                if is_last_batch && let Some(last) = raw_chunks.last_mut() {
                    // Check for sure if there's any more data when file grew
                    if !eof {
                        let mut probe = [0u8; 1];
                        let n = file.read(&mut probe)?;
                        if n == 0 {
                            eof = true;
                            last.1 = true;
                        } else {
                            // File grew while reading; append the probed byte to a new chunk
                            raw_chunks.push((vec![probe[0]], false));
                        }
                    } else {
                        last.1 = true;
                    }
                }

                // Compress the batch in parallel across worker threads
                let compressed_batch: Result<Vec<CompressedChunk>> = pool.install(|| {
                    raw_chunks
                        .into_par_iter()
                        .map(|(chunk, is_final)| {
                            let crc = crc32fast::hash(&chunk);
                            let uncomp_len = chunk.len();
                            let data = if actual_method == METHOD_STORE {
                                chunk
                            } else {
                                compress_deflate_block(&chunk, level, is_final)?
                            };
                            Ok(CompressedChunk {
                                data,
                                uncompressed_len: uncomp_len,
                                crc32: crc,
                            })
                        })
                        .collect()
                });

                for mut chunk in compressed_batch? {
                    if !encrypted && actual_method == METHOD_DEFLATE {
                        block_spans.push(BlockSpan {
                            compressed_len: chunk.data.len() as u32,
                            uncompressed_len: chunk.uncompressed_len as u32,
                        });
                    }
                    if let Some(enc) = encryptor.as_mut() {
                        enc.encrypt_in_place(&mut chunk.data);
                    }
                    writer.write_all(&chunk.data)?;
                    entry_compressed_payload += chunk.data.len() as u64;
                    entry_uncompressed += chunk.uncompressed_len as u64;
                    entry_crc = crc32_combine(entry_crc, chunk.crc32, chunk.uncompressed_len as u64);

                    bytes_processed += chunk.uncompressed_len as u64;
                    blocks_completed += 1;

                    if let Some(cb) = on_progress
                        && last_emit.elapsed().as_millis() >= 60
                    {
                        last_emit = Instant::now();
                        emit_progress(
                            cb,
                            "compress",
                            bytes_processed,
                            total_bytes,
                            writer.position(),
                            files_processed,
                            total_files,
                            Some(&item.archive_name),
                            start,
                            blocks_completed,
                            total_blocks,
                        );
                    }
                }
            }
        }

        let mut total_compressed_size = entry_compressed_payload;
        if let Some(enc) = encryptor {
            let auth = enc.finalize();
            writer.write_all(&auth)?;
            total_compressed_size +=
                (AES256_SALT_LEN + AES256_PW_VERIFY_LEN + AES256_AUTH_CODE_LEN) as u64;
        }

        // WinZip AE-2 spec requires CRC=0 in headers & data descriptor
        let header_crc = if encrypted { 0 } else { entry_crc };

        // Write Data Descriptor
        writer.write_all(&SIG_DATA_DESCRIPTOR.to_le_bytes())?;
        writer.write_all(&header_crc.to_le_bytes())?;
        if use_zip64_dd {
            writer.write_all(&total_compressed_size.to_le_bytes())?;
            writer.write_all(&entry_uncompressed.to_le_bytes())?;
        } else {
            writer.write_all(&(total_compressed_size as u32).to_le_bytes())?;
            writer.write_all(&(entry_uncompressed as u32).to_le_bytes())?;
        }

        central_records.push(CentralDirRecord {
            name_bytes,
            method: header_method,
            actual_method,
            flags,
            dos_time,
            dos_date,
            crc32: header_crc,
            compressed_size: total_compressed_size,
            uncompressed_size: entry_uncompressed,
            local_header_offset,
            unix_mode: item.unix_mode,
            is_dir: false,
            encrypted,
            block_spans,
        });

        files_processed += 1;
    }

    // Write Central Directory
    let cd_offset = writer.position();
    for rec in &central_records {
        write_central_dir_header(&mut writer, rec)?;
    }
    let cd_size = writer.position() - cd_offset;

    let entry_count = central_records.len() as u64;
    let need_zip64_eocd = entry_count >= ZIP64_LIMIT_U16 as u64
        || cd_size >= ZIP64_LIMIT_U32
        || cd_offset >= ZIP64_LIMIT_U32;

    if need_zip64_eocd {
        let zip64_eocd_offset = writer.position();
        // Zip64 End of Central Directory Record (56 bytes)
        writer.write_all(&SIG_ZIP64_EOCD.to_le_bytes())?;
        writer.write_all(&44u64.to_le_bytes())?; // size of remaining record
        writer.write_all(&((3u16 << 8) | 45u16).to_le_bytes())?; // version made by
        writer.write_all(&45u16.to_le_bytes())?; // version needed
        writer.write_all(&0u32.to_le_bytes())?; // disk number
        writer.write_all(&0u32.to_le_bytes())?; // cd start disk
        writer.write_all(&entry_count.to_le_bytes())?;
        writer.write_all(&entry_count.to_le_bytes())?;
        writer.write_all(&cd_size.to_le_bytes())?;
        writer.write_all(&cd_offset.to_le_bytes())?;

        // Zip64 EOCD Locator (20 bytes)
        writer.write_all(&SIG_ZIP64_EOCD_LOCATOR.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?; // disk with zip64 eocd
        writer.write_all(&zip64_eocd_offset.to_le_bytes())?;
        writer.write_all(&1u32.to_le_bytes())?; // total disks
    }

    // Standard EOCD (22 bytes)
    let eocd_entries = entry_count.min(ZIP64_LIMIT_U16 as u64) as u16;
    let eocd_cd_size = cd_size.min(ZIP64_LIMIT_U32) as u32;
    let eocd_cd_offset = cd_offset.min(ZIP64_LIMIT_U32) as u32;

    writer.write_all(&SIG_EOCD.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?; // disk number
    writer.write_all(&0u16.to_le_bytes())?; // cd disk
    writer.write_all(&eocd_entries.to_le_bytes())?;
    writer.write_all(&eocd_entries.to_le_bytes())?;
    writer.write_all(&eocd_cd_size.to_le_bytes())?;
    writer.write_all(&eocd_cd_offset.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?; // comment len

    let final_output_bytes = writer.position();
    let output_paths = writer.commit()?;

    if let Some(cb) = on_progress {
        emit_progress(
            cb,
            "compress",
            total_bytes,
            total_bytes,
            final_output_bytes,
            total_files,
            total_files,
            None,
            start,
            total_blocks,
            total_blocks,
        );
    }

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    let speed = (total_bytes as f64) / (elapsed_ms as f64 / 1000.0);
    let ratio = if total_bytes > 0 {
        (final_output_bytes as f64 / total_bytes as f64) * 100.0
    } else {
        100.0
    };

    Ok(OperationSummary {
        engine: "fluxzip-zip".to_string(),
        format: ArchiveFormat::Zip,
        files_count: total_files,
        input_bytes: total_bytes,
        output_bytes: final_output_bytes,
        elapsed_ms,
        speed_bytes_per_sec: speed,
        ratio_percent: ratio,
        output_paths,
    })
}

/// Compress a single independent block into raw Deflate.
/// Non-final blocks use `FlushCompress::Sync` so they end on a clean byte boundary with `BFINAL=0`,
/// allowing lock-free parallel compression AND parallel decompression!
fn compress_deflate_block(input: &[u8], level: u32, is_final: bool) -> Result<Vec<u8>> {
    let mut comp = Compress::new(Compression::new(level), false);
    let mut out = Vec::with_capacity(input.len() / 2 + 64);
    let flush = if is_final {
        FlushCompress::Finish
    } else {
        FlushCompress::Sync
    };

    let mut consumed = 0usize;
    loop {
        if out.capacity() - out.len() < 4096 {
            out.reserve(input.len().min(65536).max(4096));
        }
        let before_in = comp.total_in() as usize;
        let status = comp
            .compress_vec(&input[consumed..], &mut out, flush)
            .map_err(|e| ArchiveError::Other(format!("Deflate error: {e}")))?;
        consumed = comp.total_in() as usize;

        if is_final {
            if status == flate2::Status::StreamEnd {
                break;
            }
        } else if consumed >= input.len() && status == flate2::Status::Ok && consumed == before_in {
            break;
        } else if consumed >= input.len() {
            // One more Sync flush if buffer filled up
            let prev_out = out.len();
            let _ = comp
                .compress_vec(&[], &mut out, FlushCompress::Sync)
                .map_err(|e| ArchiveError::Other(format!("Deflate sync error: {e}")))?;
            if out.len() == prev_out {
                break;
            }
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn write_local_header(
    writer: &mut impl Write,
    name: &[u8],
    method: u16,
    flags: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    use_zip64: bool,
    extra_addon: Option<&[u8]>,
) -> Result<()> {
    let mut extra = Vec::new();
    if use_zip64 {
        extra.extend_from_slice(&EXTRA_ZIP64.to_le_bytes());
        extra.extend_from_slice(&16u16.to_le_bytes());
        extra.extend_from_slice(&uncompressed_size.to_le_bytes());
        extra.extend_from_slice(&compressed_size.to_le_bytes());
    }
    if let Some(addon) = extra_addon {
        extra.extend_from_slice(addon);
    }

    let version_needed: u16 = if use_zip64 {
        45
    } else if method == METHOD_WINZIP_AES {
        51
    } else {
        20
    };

    let lfh_comp = if use_zip64 {
        ZIP64_LIMIT_U32 as u32
    } else {
        compressed_size as u32
    };
    let lfh_uncomp = if use_zip64 {
        ZIP64_LIMIT_U32 as u32
    } else {
        uncompressed_size as u32
    };

    writer.write_all(&SIG_LOCAL_FILE_HEADER.to_le_bytes())?;
    writer.write_all(&version_needed.to_le_bytes())?;
    writer.write_all(&flags.to_le_bytes())?;
    writer.write_all(&method.to_le_bytes())?;
    writer.write_all(&dos_time.to_le_bytes())?;
    writer.write_all(&dos_date.to_le_bytes())?;
    writer.write_all(&crc32.to_le_bytes())?;
    writer.write_all(&lfh_comp.to_le_bytes())?;
    writer.write_all(&lfh_uncomp.to_le_bytes())?;
    writer.write_all(&(name.len() as u16).to_le_bytes())?;
    writer.write_all(&(extra.len() as u16).to_le_bytes())?;
    writer.write_all(name)?;
    writer.write_all(&extra)?;
    Ok(())
}

fn write_central_dir_header(writer: &mut impl Write, rec: &CentralDirRecord) -> Result<()> {
    let need_z64_uncomp = rec.uncompressed_size >= ZIP64_LIMIT_U32;
    let need_z64_comp = rec.compressed_size >= ZIP64_LIMIT_U32;
    let need_z64_off = rec.local_header_offset >= ZIP64_LIMIT_U32;
    let need_z64 = need_z64_uncomp || need_z64_comp || need_z64_off;

    let mut extra = Vec::new();
    if need_z64 {
        let mut z64_payload = Vec::with_capacity(24);
        if need_z64_uncomp {
            z64_payload.extend_from_slice(&rec.uncompressed_size.to_le_bytes());
        }
        if need_z64_comp {
            z64_payload.extend_from_slice(&rec.compressed_size.to_le_bytes());
        }
        if need_z64_off {
            z64_payload.extend_from_slice(&rec.local_header_offset.to_le_bytes());
        }
        extra.extend_from_slice(&EXTRA_ZIP64.to_le_bytes());
        extra.extend_from_slice(&(z64_payload.len() as u16).to_le_bytes());
        extra.extend_from_slice(&z64_payload);
    }

    if rec.encrypted {
        extra.extend_from_slice(&encode_winzip_aes_extra(rec.actual_method));
    }

    if let Some(block_extra) = encode_block_index(&rec.block_spans)
        && extra.len() + block_extra.len() <= u16::MAX as usize
    {
        extra.extend_from_slice(&block_extra);
    }

    let version_made_by: u16 = (3 << 8) | 45; // Unix + Zip64 capable
    let version_needed: u16 = if need_z64 {
        45
    } else if rec.encrypted {
        51
    } else {
        20
    };

    let cd_comp = if need_z64_comp {
        ZIP64_LIMIT_U32 as u32
    } else {
        rec.compressed_size as u32
    };
    let cd_uncomp = if need_z64_uncomp {
        ZIP64_LIMIT_U32 as u32
    } else {
        rec.uncompressed_size as u32
    };
    let cd_off = if need_z64_off {
        ZIP64_LIMIT_U32 as u32
    } else {
        rec.local_header_offset as u32
    };

    let dos_attr: u32 = if rec.is_dir { 0x10 } else { 0x20 };
    let ext_attr: u32 = (rec.unix_mode << 16) | dos_attr;

    writer.write_all(&SIG_CENTRAL_DIR_HEADER.to_le_bytes())?;
    writer.write_all(&version_made_by.to_le_bytes())?;
    writer.write_all(&version_needed.to_le_bytes())?;
    writer.write_all(&rec.flags.to_le_bytes())?;
    writer.write_all(&rec.method.to_le_bytes())?;
    writer.write_all(&rec.dos_time.to_le_bytes())?;
    writer.write_all(&rec.dos_date.to_le_bytes())?;
    writer.write_all(&rec.crc32.to_le_bytes())?;
    writer.write_all(&cd_comp.to_le_bytes())?;
    writer.write_all(&cd_uncomp.to_le_bytes())?;
    writer.write_all(&(rec.name_bytes.len() as u16).to_le_bytes())?;
    writer.write_all(&(extra.len() as u16).to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?; // comment len
    writer.write_all(&0u16.to_le_bytes())?; // disk number start
    writer.write_all(&0u16.to_le_bytes())?; // internal attrs
    writer.write_all(&ext_attr.to_le_bytes())?;
    writer.write_all(&cd_off.to_le_bytes())?;
    writer.write_all(&rec.name_bytes)?;
    writer.write_all(&extra)?;
    Ok(())
}

fn collect_inputs(inputs: &[PathBuf]) -> Result<Vec<InputItem>> {
    let mut items = Vec::new();
    for input in inputs {
        if !input.exists() {
            return Err(ArchiveError::InvalidInput(format!(
                "Input path does not exist: {}",
                input.display()
            )));
        }

        let base_name = input
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| {
                ArchiveError::InvalidInput(format!("Invalid input path: {}", input.display()))
            })?
            .to_string();

        if input.is_file() {
            let meta = fs::metadata(input)?;
            items.push(InputItem {
                fs_path: input.clone(),
                archive_name: base_name,
                is_dir: false,
                size: meta.len(),
                modified: modified_utc(&meta),
                unix_mode: unix_mode_from_meta(&meta, false),
            });
        } else if input.is_dir() {
            for entry in WalkDir::new(input) {
                let entry = entry.map_err(|e| ArchiveError::Other(e.to_string()))?;
                let path = entry.path();
                let rel = path.strip_prefix(input).unwrap_or(path);
                let is_dir = entry.file_type().is_dir();

                let mut archive_name = if rel.as_os_str().is_empty() {
                    base_name.clone()
                } else {
                    format!(
                        "{}/{}",
                        base_name,
                        rel.to_string_lossy().replace('\\', "/")
                    )
                };
                if is_dir && !archive_name.ends_with('/') {
                    archive_name.push('/');
                }

                let meta = entry.metadata().map_err(|e| ArchiveError::Other(e.to_string()))?;
                items.push(InputItem {
                    fs_path: path.to_path_buf(),
                    archive_name,
                    is_dir,
                    size: if is_dir { 0 } else { meta.len() },
                    modified: modified_utc(&meta),
                    unix_mode: unix_mode_from_meta(&meta, is_dir),
                });
            }
        }
    }
    Ok(items)
}

fn modified_utc(meta: &fs::Metadata) -> DateTime<Utc> {
    meta.modified()
        .ok()
        .map(DateTime::<Utc>::from)
        .unwrap_or_else(Utc::now)
}

fn unix_mode_from_meta(meta: &fs::Metadata, is_dir: bool) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        if is_dir {
            0o040000 | (mode & 0o7777)
        } else {
            0o100000 | (mode & 0o7777)
        }
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        if is_dir { 0o040755 } else { 0o100644 }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_progress(
    cb: ProgressCallback<'_>,
    phase: &str,
    bytes_processed: u64,
    total_bytes: u64,
    compressed_bytes: u64,
    files_processed: u64,
    total_files: u64,
    current_entry: Option<&str>,
    start: Instant,
    blocks_completed: u64,
    blocks_total: u64,
) {
    let elapsed = start.elapsed().as_secs_f64().max(0.001);
    let speed = bytes_processed as f64 / elapsed;
    let percent = if total_bytes > 0 {
        (bytes_processed as f64 / total_bytes as f64 * 100.0).min(100.0)
    } else {
        100.0
    };
    let eta = if speed > 1.0 && bytes_processed < total_bytes {
        Some((total_bytes - bytes_processed) as f64 / speed)
    } else {
        None
    };

    cb(ProgressEvent {
        phase: phase.to_string(),
        bytes_processed,
        total_bytes,
        compressed_bytes,
        files_processed,
        total_files,
        current_entry: current_entry.map(|s| s.to_string()),
        speed_bytes_per_sec: speed,
        eta_seconds: eta,
        percent,
        engine: "fluxzip-zip".to_string(),
        blocks_completed,
        blocks_total,
    });
}
