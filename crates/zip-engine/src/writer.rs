use crate::crc32_combine::crc32_combine;
use crate::crypto::{AES256_AUTH_CODE_LEN, AES256_PW_VERIFY_LEN, AES256_SALT_LEN, WinZipAesEncryptor};
use crate::deflate_sync::make_non_final_sync;
use crate::volumes::VolumeWriter;
use crate::zip_format::*;
use chrono::{DateTime, Utc};
use crossbeam_channel::bounded;
use flate2::{Compress, Compression, FlushCompress};
use fluxzip_core::{
    ArchiveError, ArchiveFormat, CancelToken, CompressionSettings, OperationSummary,
    ProgressCallback, ProgressEvent, Result,
};
use libdeflater::{CompressionLvl, Compressor};
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use walkdir::WalkDir;

/// Target raw payload bytes per large-file batch, not a total-memory limit.
/// Preserve up to four parallel blocks even at the 16 MiB maximum block size:
/// at most 64 MiB raw payload per batch. In-flight batches, lookahead, compressed
/// output, allocator capacity and worker scratch memory are additional.
const BATCH_BYTE_TARGET: usize = 32 * 1024 * 1024;

fn large_batch_blocks(threads: usize, block_size: usize) -> usize {
    let wanted = threads.saturating_mul(2).clamp(4, 16);
    // Preserve up to four simultaneous blocks even when the target is exceeded.
    debug_assert!((64 * 1024..=16 * 1024 * 1024).contains(&block_size));
    let floor = threads.clamp(1, 4);
    wanted.min((BATCH_BYTE_TARGET / block_size).max(floor))
}

const SMALL_FILE_THRESHOLD: u64 = 2 * 1024 * 1024; // 2 MiB — whole-file parallel SIMD libdeflater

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

struct PreparedSmallFile {
    index: usize,
    data: Vec<u8>,
    uncompressed_len: u64,
    crc32: u32,
    actual_method: u16,
}

pub fn compress_zip(
    inputs: &[PathBuf],
    output: &Path,
    settings: &CompressionSettings,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    settings.validate_format_options()?;
    if settings.format != ArchiveFormat::Zip {
        return Err(ArchiveError::Unsupported("ZIP writer requires ZIP format".into()));
    }
    if inputs.is_empty() {
        return Err(ArchiveError::InvalidInput("No input files specified".into()));
    }

    let start = Instant::now();
    let items = collect_inputs(inputs, settings)?;
    let total_files = items.iter().filter(|i| !i.is_dir).count() as u64;
    let total_bytes: u64 = items.iter().map(|i| i.size).sum();

    let block_size = settings.effective_block_size();
    let threads = settings.effective_threads();
    let level = settings.level.min(9);
    let encrypted = settings.password.as_ref().is_some_and(|p| !p.is_empty());

    let total_blocks: u64 = items
        .iter()
        .filter(|i| !i.is_dir)
        .map(|i| {
            if i.size == 0 || i.size <= SMALL_FILE_THRESHOLD {
                1
            } else {
                i.size.div_ceil(block_size as u64)
            }
        })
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

    let small_batch_count = (threads * 8).clamp(16, 128);
    let large_batch_blocks = large_batch_blocks(threads, block_size);

    let mut idx = 0usize;
    while idx < items.len() {
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }

        let item = &items[idx];

        if item.is_dir || item.size == 0 {
            write_dir_or_empty(
                &mut writer,
                &mut central_records,
                item,
                encrypted,
                settings.password.as_deref(),
            )?;
            if !item.is_dir {
                files_processed += 1;
                blocks_completed += 1;
            }
            idx += 1;
            continue;
        }

        // Fast Path A: Contiguous batch of small/medium files compressed in parallel via SIMD libdeflater
        if item.size <= SMALL_FILE_THRESHOLD {
            let run_start = idx;
            let mut run_bytes = 0u64;
            while idx < items.len()
                && !items[idx].is_dir
                && items[idx].size > 0
                && items[idx].size <= SMALL_FILE_THRESHOLD
                && (idx - run_start) < small_batch_count
                && run_bytes < 32 * 1024 * 1024
            {
                run_bytes += items[idx].size;
                idx += 1;
            }
            let slice = &items[run_start..idx];

            let prepared: Result<Vec<PreparedSmallFile>> = pool.install(|| {
                slice
                    .par_iter()
                    .enumerate()
                    .map_init(
                        || {
                            let lvl = CompressionLvl::new(map_level_libdeflate(level))
                                .unwrap_or_default();
                            Compressor::new(lvl)
                        },
                        |compressor, (local_idx, it)| {
                            let raw = fs::read(&it.fs_path)?;
                            let crc = crc32fast::hash(&raw);
                            let uncomp_len = raw.len() as u64;
                            if level == 0 {
                                return Ok(PreparedSmallFile {
                                    index: local_idx,
                                    data: raw,
                                    uncompressed_len: uncomp_len,
                                    crc32: crc,
                                    actual_method: METHOD_STORE,
                                });
                            }
                            let max_sz = compressor.deflate_compress_bound(raw.len());
                            let mut comp = vec![0u8; max_sz];
                            match compressor.deflate_compress(&raw, &mut comp) {
                                Ok(written) if written < raw.len() => {
                                    comp.truncate(written);
                                    Ok(PreparedSmallFile {
                                        index: local_idx,
                                        data: comp,
                                        uncompressed_len: uncomp_len,
                                        crc32: crc,
                                        actual_method: METHOD_DEFLATE,
                                    })
                                }
                                _ => Ok(PreparedSmallFile {
                                    index: local_idx,
                                    data: raw,
                                    uncompressed_len: uncomp_len,
                                    crc32: crc,
                                    actual_method: METHOD_STORE,
                                }),
                            }
                        },
                    )
                    .collect()
            });

            for p in prepared? {
                if cancel.is_cancelled() {
                    return Err(ArchiveError::Cancelled);
                }
                let it = &slice[p.index];
                let local_header_offset = writer.position();
                let name_bytes = it.archive_name.as_bytes().to_vec();
                let (dos_time, dos_date) = datetime_to_dos(it.modified);
                let header_method = if encrypted {
                    METHOD_WINZIP_AES
                } else {
                    p.actual_method
                };
                let mut flags = FLAG_UTF8 | FLAG_DATA_DESCRIPTOR;
                if encrypted {
                    flags |= FLAG_ENCRYPTED;
                }
                let aes_extra = if encrypted {
                    Some(encode_winzip_aes_extra(p.actual_method))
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
                    false,
                    aes_extra.as_deref(),
                )?;

                let mut comp_len = p.data.len() as u64;
                if encrypted {
                    let mut enc = WinZipAesEncryptor::new(settings.password.as_deref().unwrap_or(""));
                    writer.write_all(&enc.header())?;
                    let mut buf = p.data;
                    enc.encrypt_in_place(&mut buf);
                    writer.write_all(&buf)?;
                    let auth = enc.finalize();
                    writer.write_all(&auth)?;
                    comp_len +=
                        (AES256_SALT_LEN + AES256_PW_VERIFY_LEN + AES256_AUTH_CODE_LEN) as u64;
                } else {
                    writer.write_all(&p.data)?;
                }

                let header_crc = if encrypted { 0 } else { p.crc32 };
                writer.write_all(&SIG_DATA_DESCRIPTOR.to_le_bytes())?;
                writer.write_all(&header_crc.to_le_bytes())?;
                writer.write_all(&(comp_len as u32).to_le_bytes())?;
                writer.write_all(&(p.uncompressed_len as u32).to_le_bytes())?;

                central_records.push(CentralDirRecord {
                    name_bytes,
                    method: header_method,
                    actual_method: p.actual_method,
                    flags,
                    dos_time,
                    dos_date,
                    crc32: header_crc,
                    compressed_size: comp_len,
                    uncompressed_size: p.uncompressed_len,
                    local_header_offset,
                    unix_mode: it.unix_mode,
                    is_dir: false,
                    encrypted,
                    block_spans: Vec::new(),
                });

                bytes_processed += p.uncompressed_len;
                files_processed += 1;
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
                        Some(&it.archive_name),
                        start,
                        blocks_completed,
                        total_blocks,
                    );
                }
            }
            continue;
        }

        // Fast Path B: Large file (> 2 MiB) — 3-stage bounded overlapping pipeline with thread-local reused Compress!
        // Raw payload per batch targets 32 MiB (up to 64 MiB for large blocks).
        let local_header_offset = writer.position();
        let name_bytes = item.archive_name.as_bytes().to_vec();
        let (dos_time, dos_date) = datetime_to_dos(item.modified);
        let actual_method = if level == 0 {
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

        let mut entry_crc = 0u32;
        let mut entry_compressed_payload = 0u64;
        let mut entry_uncompressed = 0u64;
        let mut block_spans = Vec::new();

        let mut saw_final = false;
        let saw_final_ref = &mut saw_final;
        let (tx_raw, rx_raw) = bounded::<Result<Vec<(Vec<u8>, bool)>>>(2);
        let (tx_comp, rx_comp) = bounded::<Result<Vec<(CompressedChunk, bool)>>>(2);
        let fs_path = item.fs_path.clone();
        let pool_ref = &pool;
        let archive_name = &item.archive_name;

        std::thread::scope(|s| -> Result<()> {
            // Stage 1: Dedicated sequential reader thread
            let reader_handle = s.spawn(move || {
                let mut file = match File::open(&fs_path) {
                    Ok(f) => f,
                    Err(e) => {
                        let _ = tx_raw.send(Err(ArchiveError::Io(e)));
                        return;
                    }
                };
                let mut eof = false;
                let mut next_pending: Option<Vec<u8>> = None;

                while !eof {
                    if cancel.is_cancelled() {
                        let _ = tx_raw.send(Err(ArchiveError::Cancelled));
                        return;
                    }
                    let mut batch: Vec<(Vec<u8>, bool)> = Vec::with_capacity(large_batch_blocks);
                    for _ in 0..large_batch_blocks {
                        let mut buf = if let Some(prev) = next_pending.take() {
                            prev
                        } else {
                            match read_exact_or_eof(&mut file, block_size) {
                                Ok(Some(b)) => b,
                                Ok(None) => {
                                    eof = true;
                                    if let Some(last) = batch.last_mut() {
                                        last.1 = true;
                                    }
                                    break;
                                }
                                Err(e) => {
                                    let _ = tx_raw.send(Err(ArchiveError::Io(e)));
                                    return;
                                }
                            }
                        };

                        if buf.len() < block_size {
                            eof = true;
                            batch.push((buf, true));
                            break;
                        }

                        // Look ahead one chunk boundary only at end of batch to flag BFINAL accurately
                        if batch.len() + 1 == large_batch_blocks {
                            match read_exact_or_eof(&mut file, block_size) {
                                Ok(Some(peek)) => {
                                    next_pending = Some(peek);
                                    batch.push((buf, false));
                                }
                                Ok(None) => {
                                    eof = true;
                                    batch.push((buf, true));
                                }
                                Err(e) => {
                                    let _ = tx_raw.send(Err(ArchiveError::Io(e)));
                                    return;
                                }
                            }
                        } else {
                            // We'll know on next iteration if EOF happened
                            buf.shrink_to_fit();
                            batch.push((buf, false));
                        }
                    }

                    if batch.is_empty() {
                        break;
                    }
                    if tx_raw.send(Ok(batch)).is_err() {
                        return;
                    }
                }
            });

            // Stage 2: Parallel Rayon compressor with thread-local reused Compress (zero hash-table realloc!)
            let comp_handle = s.spawn(move || {
                for raw_res in rx_raw {
                    let raw_chunks = match raw_res {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = tx_comp.send(Err(e));
                            return;
                        }
                    };
                    let comp_res: Result<Vec<(CompressedChunk, bool)>> = pool_ref.install(|| {
                        raw_chunks
                            .into_par_iter()
                            .map_init(
                                || {
                                    let lvl = CompressionLvl::new(map_level_libdeflate(level))
                                        .unwrap_or_default();
                                    (
                                        Compressor::new(lvl),
                                        Compress::new(Compression::new(level), false),
                                        Vec::with_capacity(block_size + 1024),
                                    )
                                },
                                |(ld_comp, fl_comp, scratch), (chunk, is_final)| {
                                    let crc = crc32fast::hash(&chunk);
                                    let uncomp_len = chunk.len();
                                    let data = if actual_method == METHOD_STORE {
                                        chunk
                                    } else {
                                        compress_block_libdeflate(
                                            ld_comp,
                                            fl_comp,
                                            scratch,
                                            &chunk,
                                            is_final,
                                        )?
                                    };
                                    Ok((
                                        CompressedChunk {
                                            data,
                                            uncompressed_len: uncomp_len,
                                            crc32: crc,
                                        },
                                        is_final,
                                    ))
                                },
                            )
                            .collect()
                    });
                    let is_err = comp_res.is_err();
                    if tx_comp.send(comp_res).is_err() || is_err {
                        return;
                    }
                }
            });

            // Stage 3: Ordered writer + CRC32 combiner + optional AES-256 encryptor
            let mut write_err: Option<ArchiveError> = None;
            for comp_res in rx_comp {
                let chunks = match comp_res {
                    Ok(c) => c,
                    Err(e) => {
                        write_err = Some(e);
                        break;
                    }
                };
                for (mut chunk, is_final) in chunks {
                    if cancel.is_cancelled() {
                        write_err = Some(ArchiveError::Cancelled);
                        break;
                    }
                    if is_final {
                        *saw_final_ref = true;
                    }
                    if !encrypted && actual_method == METHOD_DEFLATE {
                        block_spans.push(BlockSpan {
                            compressed_len: chunk.data.len() as u32,
                            uncompressed_len: chunk.uncompressed_len as u32,
                        });
                    }
                    if let Some(enc) = encryptor.as_mut() {
                        enc.encrypt_in_place(&mut chunk.data);
                    }
                    if let Err(e) = writer.write_all(&chunk.data) {
                        write_err = Some(ArchiveError::Io(e));
                        break;
                    }
                    entry_compressed_payload += chunk.data.len() as u64;
                    entry_uncompressed += chunk.uncompressed_len as u64;
                    entry_crc =
                        crc32_combine(entry_crc, chunk.crc32, chunk.uncompressed_len as u64);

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
                            Some(archive_name),
                            start,
                            blocks_completed,
                            total_blocks,
                        );
                    }
                }
                if write_err.is_some() {
                    break;
                }
            }

            let _ = reader_handle.join();
            let _ = comp_handle.join();
            if let Some(e) = write_err {
                return Err(e);
            }
            Ok(())
        })?;

        // Append empty final fixed-Huffman block only if Stage 1 ended before seeing EOF on the last chunk.
        if actual_method == METHOD_DEFLATE && !saw_final {
            let mut end_block = [0x03u8, 0x00u8];
            if !encrypted {
                block_spans.push(BlockSpan {
                    compressed_len: 2,
                    uncompressed_len: 0,
                });
            }
            if let Some(enc) = encryptor.as_mut() {
                enc.encrypt_in_place(&mut end_block);
            }
            writer.write_all(&end_block)?;
            entry_compressed_payload += 2;
        }

        let mut total_compressed_size = entry_compressed_payload;
        if let Some(enc) = encryptor {
            let auth = enc.finalize();
            writer.write_all(&auth)?;
            total_compressed_size +=
                (AES256_SALT_LEN + AES256_PW_VERIFY_LEN + AES256_AUTH_CODE_LEN) as u64;
        }

        let header_crc = if encrypted { 0 } else { entry_crc };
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
        idx += 1;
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
        writer.write_all(&SIG_ZIP64_EOCD.to_le_bytes())?;
        writer.write_all(&44u64.to_le_bytes())?;
        writer.write_all(&((3u16 << 8) | 45u16).to_le_bytes())?;
        writer.write_all(&45u16.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?;
        writer.write_all(&entry_count.to_le_bytes())?;
        writer.write_all(&entry_count.to_le_bytes())?;
        writer.write_all(&cd_size.to_le_bytes())?;
        writer.write_all(&cd_offset.to_le_bytes())?;

        writer.write_all(&SIG_ZIP64_EOCD_LOCATOR.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?;
        writer.write_all(&zip64_eocd_offset.to_le_bytes())?;
        writer.write_all(&1u32.to_le_bytes())?;
    }

    let eocd_entries = entry_count.min(ZIP64_LIMIT_U16 as u64) as u16;
    let eocd_cd_size = cd_size.min(ZIP64_LIMIT_U32) as u32;
    let eocd_cd_offset = cd_offset.min(ZIP64_LIMIT_U32) as u32;

    writer.write_all(&SIG_EOCD.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?;
    writer.write_all(&eocd_entries.to_le_bytes())?;
    writer.write_all(&eocd_entries.to_le_bytes())?;
    writer.write_all(&eocd_cd_size.to_le_bytes())?;
    writer.write_all(&eocd_cd_offset.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?;

    let final_output_bytes = writer.position();
    let output_paths = writer.commit(cancel)?;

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
            directories_count: None,
            destination_dir: None,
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

fn read_exact_or_eof(file: &mut File, size: usize) -> std::io::Result<Option<Vec<u8>>> {
    let mut buf = vec![0u8; size];
    let mut filled = 0usize;
    while filled < size {
        let n = file.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    if filled == 0 {
        return Ok(None);
    }
    buf.truncate(filled);
    Ok(Some(buf))
}

/// Compress a single independent block using SIMD `libdeflater`, converting non-final blocks
/// into byte-aligned sync-flushed Deflate sequences (`BFINAL=0` + `00 00 FF FF`).
/// Falls back cleanly to `flate2` only if `libdeflater` produces an unparseable block.
fn compress_block_libdeflate(
    ld_comp: &mut Compressor,
    fl_comp: &mut Compress,
    scratch: &mut Vec<u8>,
    input: &[u8],
    is_final: bool,
) -> Result<Vec<u8>> {
    let bound = ld_comp.deflate_compress_bound(input.len());
    if scratch.len() < bound {
        scratch.resize(bound, 0);
    }
    match ld_comp.deflate_compress(input, &mut scratch[..bound]) {
        Ok(written) if written <= input.len() => {
            let mut out = Vec::with_capacity(written + if is_final { 0 } else { 6 });
            out.extend_from_slice(&scratch[..written]);
            if is_final || make_non_final_sync(&mut out) {
                return Ok(out);
            }
        }
        // Incompressible block -> emit raw stored RFC 1951 block(s) directly (max speed, ~0% overhead)
        Ok(_) | Err(_) => {
            let mut stored = Vec::with_capacity(input.len() + (input.len() / 65535 + 1) * 5 + 4);
            let mut offset = 0usize;
            while offset < input.len() {
                let len = (input.len() - offset).min(65535);
                let is_last_sub = offset + len == input.len();
                let header = if is_final && is_last_sub { 0x01u8 } else { 0x00u8 };
                let l = len as u16;
                let nl = !l;
                stored.push(header);
                stored.extend_from_slice(&l.to_le_bytes());
                stored.extend_from_slice(&nl.to_le_bytes());
                stored.extend_from_slice(&input[offset..offset + len]);
                offset += len;
            }
            if !is_final {
                stored.extend_from_slice(&[0x00, 0x00, 0x00, 0xFF, 0xFF]);
            }
            return Ok(stored);
        }
    }
    compress_deflate_block_reused(fl_comp, input, is_final)
}

/// Compress a single independent block into raw Deflate reusing a thread-local `Compress`.
fn compress_deflate_block_reused(
    comp: &mut Compress,
    input: &[u8],
    is_final: bool,
) -> Result<Vec<u8>> {
    comp.reset();
    let mut out = Vec::with_capacity(input.len() / 2 + 128);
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

fn write_dir_or_empty(
    writer: &mut VolumeWriter,
    central_records: &mut Vec<CentralDirRecord>,
    item: &InputItem,
    encrypted: bool,
    password: Option<&str>,
) -> Result<()> {
    let local_header_offset = writer.position();
    let name_bytes = item.archive_name.as_bytes().to_vec();
    let (dos_time, dos_date) = datetime_to_dos(item.modified);

    if item.is_dir {
        write_local_header(
            writer,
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
        return Ok(());
    }

    let header_method = if encrypted {
        METHOD_WINZIP_AES
    } else {
        METHOD_STORE
    };
    let mut flags = FLAG_UTF8 | FLAG_DATA_DESCRIPTOR;
    if encrypted {
        flags |= FLAG_ENCRYPTED;
    }
    let aes_extra = if encrypted {
        Some(encode_winzip_aes_extra(METHOD_STORE))
    } else {
        None
    };

    write_local_header(
        writer,
        &name_bytes,
        header_method,
        flags,
        dos_time,
        dos_date,
        0,
        0,
        0,
        false,
        aes_extra.as_deref(),
    )?;

    let mut comp_len = 0u64;
    if encrypted {
        let enc = WinZipAesEncryptor::new(password.unwrap_or(""));
        writer.write_all(&enc.header())?;
        let auth = enc.finalize();
        writer.write_all(&auth)?;
        comp_len = (AES256_SALT_LEN + AES256_PW_VERIFY_LEN + AES256_AUTH_CODE_LEN) as u64;
    }

    writer.write_all(&SIG_DATA_DESCRIPTOR.to_le_bytes())?;
    writer.write_all(&0u32.to_le_bytes())?;
    writer.write_all(&(comp_len as u32).to_le_bytes())?;
    writer.write_all(&0u32.to_le_bytes())?;

    central_records.push(CentralDirRecord {
        name_bytes,
        method: header_method,
        actual_method: METHOD_STORE,
        flags,
        dos_time,
        dos_date,
        crc32: 0,
        compressed_size: comp_len,
        uncompressed_size: 0,
        local_header_offset,
        unix_mode: item.unix_mode,
        is_dir: false,
        encrypted,
        block_spans: Vec::new(),
    });
    Ok(())
}

fn map_level_libdeflate(level: u32) -> i32 {
    match level {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 5,
        6 => 6,
        7 => 7,
        8 => 9,
        _ => 12,
    }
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

    let version_made_by: u16 = (3 << 8) | 45;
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
    writer.write_all(&0u16.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?;
    writer.write_all(&0u16.to_le_bytes())?;
    writer.write_all(&ext_attr.to_le_bytes())?;
    writer.write_all(&cd_off.to_le_bytes())?;
    writer.write_all(&rec.name_bytes)?;
    writer.write_all(&extra)?;
    Ok(())
}

fn collect_inputs(inputs: &[PathBuf], settings: &CompressionSettings) -> Result<Vec<InputItem>> {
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
                if settings.excludes_input(path) { continue; }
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

#[cfg(test)]
mod budget_tests {
    use super::*;

    #[test]
    fn batch_targets_32_mib_and_caps_raw_payload_at_64_mib() {
        for threads in [1, 2, 8, 64, usize::MAX] {
            for block in [64 * 1024, 2 << 20, 3 << 20, 16 << 20] {
                let blocks = large_batch_blocks(threads, block);
                assert!((1..=16).contains(&blocks));
                assert!(blocks * block <= BATCH_BYTE_TARGET.max(threads.clamp(1, 4) * block));
                assert!(blocks * block <= 64 * 1024 * 1024);
            }
        }
        // The default 2 MiB block keeps its previous batch size.
        assert_eq!(large_batch_blocks(8, 2 << 20), 16);
        assert_eq!(large_batch_blocks(16, 16 << 20), 4);
        assert_eq!(large_batch_blocks(1, 16 << 20), 2);
        for block in (64 * 1024..=16 * 1024 * 1024).step_by(1023) {
            for threads in [1, 3, 8, 64, usize::MAX] {
                let blocks = large_batch_blocks(threads, block);
                assert!((1..=16).contains(&blocks));
                assert!(blocks * block <= BATCH_BYTE_TARGET.max(threads.clamp(1, 4) * block));
                assert!(blocks * block <= 64 * 1024 * 1024);
            }
        }
    }
}
