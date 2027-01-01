use crate::crypto::{
    AES256_AUTH_CODE_LEN, AES256_PW_VERIFY_LEN, AES256_SALT_LEN, WinZipAesDecryptor,
};
use crate::volumes::VolumeReader;
use crate::zip_format::*;
use chrono::{DateTime, Utc};
use crossbeam_channel::bounded;
use flate2::read::DeflateDecoder;
use flate2::{Decompress, FlushDecompress};
use fluxzip_core::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveListing, CancelToken, ExtractOptions,
    OperationSummary, OverwritePolicy, ProgressCallback, ProgressEvent, Result,
};
use libdeflater::Decompressor;
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct ParsedEntry {
    pub path: String,
    pub is_dir: bool,
    pub method: u16,
    pub actual_method: u16,
    pub flags: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub local_header_offset: u64,
    pub modified: Option<DateTime<Utc>>,
    pub encrypted: bool,
    pub aes_version: Option<u16>,
    pub aes_strength: Option<u8>,
    pub block_spans: Option<Vec<BlockSpan>>,
}

pub fn list_zip(path: &Path) -> Result<ArchiveListing> {
    let mut reader = VolumeReader::open(path)?;
    let parsed = parse_central_directory(&mut reader)?;
    listing_from_entries(path, parsed)
}

pub fn list_zip_vfs(path: &Path, cancel: &CancelToken) -> Result<ArchiveListing> {
    list_zip_vfs_reader(path,VolumeReader::open(path)?,cancel)
}
pub fn list_zip_vfs_reader(path:&Path,mut reader:VolumeReader,cancel:&CancelToken)->Result<ArchiveListing>{
    let parsed = parse_central_directory_bounded(&mut reader, Some(cancel))?;
    listing_from_entries(path, parsed)
}

fn listing_from_entries(path: &Path, parsed: Vec<ParsedEntry>) -> Result<ArchiveListing> {
    let mut total_uncompressed = 0u64;
    let mut total_compressed = 0u64;
    let mut any_encrypted = false;

    let entries: Vec<ArchiveEntry> = parsed
        .into_iter()
        .map(|e| {
            total_uncompressed = total_uncompressed.saturating_add(e.uncompressed_size);
            total_compressed = total_compressed.saturating_add(e.compressed_size);
            if e.encrypted {
                any_encrypted = true;
            }
            let method = method_name(e.method, e.actual_method, e.aes_strength);
            ArchiveEntry {
                path: e.path,
                is_dir: e.is_dir,
                uncompressed_size: e.uncompressed_size,
                compressed_size: e.compressed_size,
                modified: e.modified,
                crc32: if e.encrypted && e.aes_version == Some(2) {
                    None
                } else {
                    Some(e.crc32)
                },
                encrypted: e.encrypted,
                method,
                has_block_index: e.block_spans.is_some(),
            }
        })
        .collect();

    Ok(ArchiveListing {
        path: path.to_path_buf(),
        format: ArchiveFormat::Zip,
        engine: "fluxzip-zip".to_string(),
        encrypted: any_encrypted,
        total_uncompressed,
        total_compressed,
        entries,
    })
}

/// Decode exactly one member in memory. Uses the same open volume reader for metadata
/// and data, does not trust a previously cached listing, and never creates files.
pub fn preview_zip(archive: &Path, canonical: &str, password: Option<&str>, cancel: &CancelToken) -> Result<Vec<u8>> {
    if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
    preview_zip_reader(VolumeReader::open(archive)?,canonical,password,cancel)
}
pub fn preview_zip_reader(mut reader:VolumeReader,canonical:&str,password:Option<&str>,cancel:&CancelToken)->Result<Vec<u8>>{
    use fluxzip_core::safety::PREVIEW_BYTE_LIMIT;
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    let archive_bytes = reader.total_len();
    preview_member_reader(&mut reader,archive_bytes,canonical,password,cancel,PREVIEW_BYTE_LIMIT,false)
}

/// Preview a fixed member from a small immutable in-memory ZIP. No path,
/// filesystem reads, split siblings, external archive executable, or writes.
pub fn preview_zip_snapshot(bytes:&[u8],canonical:&str,cancel:&CancelToken,max_output:u64)->Result<Vec<u8>>{
    use fluxzip_core::safety::PREVIEW_BYTE_LIMIT;
    if bytes.len() as u64>PREVIEW_BYTE_LIMIT||max_output>PREVIEW_BYTE_LIMIT||max_output==0{return Err(ArchiveError::InvalidInput("Snapshot preview exceeds safety limits".into()))}
    let mut reader=std::io::Cursor::new(bytes);
    preview_member_reader(&mut reader,bytes.len() as u64,canonical,None,cancel,max_output,true)
}
fn preview_member_reader<R:Read+Seek>(reader:&mut R,archive_bytes:u64,canonical:&str,password:Option<&str>,cancel:&CancelToken,max_output:u64,unencrypted_only:bool)->Result<Vec<u8>>{
    use fluxzip_core::safety::{PREVIEW_BYTE_LIMIT,vfs_name,vfs_validate};
    if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
    if vfs_name(canonical)?!=canonical||canonical.is_empty(){return Err(ArchiveError::InvalidInput("Choose an exact virtual file path".into()))}
    let entries = parse_directory_reader(reader,archive_bytes,Some(cancel))?;
    vfs_validate(entries.iter().map(|e| (e.path.as_str(), e.is_dir)))?;
    let entry = entries.iter().find(|e| vfs_name(&e.path).is_ok_and(|name| name == canonical))
        .ok_or_else(|| ArchiveError::InvalidInput("Archive entry is no longer available".into()))?;
    if entry.is_dir || entry.uncompressed_size > max_output {
        return Err(ArchiveError::InvalidInput("Preview member exceeds the safety limit".into()));
    }
    if unencrypted_only&&(entry.encrypted||entry.aes_version.is_some()||entry.aes_strength.is_some()||entry.actual_method!=entry.method){
        return Err(ArchiveError::Unsupported("Encrypted or inconsistent AES snapshot preview is not supported".into()))
    }
    if entry.encrypted && (entry.method != METHOD_WINZIP_AES || entry.aes_strength != Some(3)) {
        return Err(ArchiveError::Unsupported("Preview supports native AES-256 ZIP encryption only".into()));
    }
    if !matches!(entry.actual_method, METHOD_STORE | METHOD_DEFLATE) {
        return Err(ArchiveError::Unsupported("Preview supports ZIP Store and Deflate".into()));
    }
    let (data_offset,descriptor64) = if unencrypted_only{
        locate_snapshot_member(reader,entry,canonical)?
    }else{(locate_entry_data_offset(reader,entry.local_header_offset)?,false)};
    if data_offset.checked_add(entry.compressed_size).is_none_or(|end| end > archive_bytes) {
        return Err(ArchiveError::CorruptArchive("Entry data outside archive".into()));
    }
    // Avoid a malicious entry that declares a tiny output but many gigabytes of input.
    if entry.compressed_size > PREVIEW_BYTE_LIMIT.saturating_add(1024 * 1024) {
        return Err(ArchiveError::InvalidInput("Compressed preview exceeds the safety limit".into()));
    }
    reader.seek(SeekFrom::Start(data_offset))?;
    let mut bytes = Vec::with_capacity(entry.uncompressed_size as usize);
    let mut processed = 0;
    let start = Instant::now();
    let mut last_emit = start;
    extract_entry_streaming(reader, entry, password, Some(&mut bytes), cancel,
        &mut processed, entry.uncompressed_size, archive_bytes, 0, 1, start, 0, 1,
        &mut last_emit, None, "preview")?;
    if unencrypted_only&&entry.flags&FLAG_DATA_DESCRIPTOR!=0{
        validate_snapshot_descriptor(reader,data_offset+entry.compressed_size,entry,descriptor64)?;
    }
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    Ok(bytes)
}

pub fn extract_zip(
    archive: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    run_extract_or_test(
        archive,
        Some(options),
        options.password.as_deref(),
        options.effective_threads(),
        cancel,
        on_progress,
    )
}

pub fn test_zip(
    archive: &Path,
    password: Option<&str>,
    threads: usize,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    let eff_threads = if threads == 0 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
    } else {
        threads.max(1)
    };
    run_extract_or_test(archive, None, password, eff_threads, cancel, on_progress)
}

fn indexed_worker_count(entries: &[ParsedEntry], requested: usize) -> usize {
    let blocks = entries.iter()
        .filter(|entry| !entry.is_dir && !entry.encrypted && entry.actual_method == METHOD_DEFLATE)
        .filter_map(|entry| entry.block_spans.as_ref().map(Vec::len))
        .max().unwrap_or(0);
    requested.max(1).min(32).min(blocks)
}

fn run_extract_or_test(
    archive: &Path,
    options: Option<&ExtractOptions>,
    password: Option<&str>,
    threads: usize,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<OperationSummary> {
    let start = Instant::now();
    let mut reader = VolumeReader::open(archive)?;
    let archive_bytes = reader.total_len();
    let all_entries = parse_central_directory(&mut reader)?;

    let selected: Vec<ParsedEntry> = match options {
        Some(opts) if !opts.include.is_empty() => all_entries
            .into_iter()
            .filter(|e| {
                opts.include.iter().any(|inc| {
                    let norm = inc.trim_end_matches('/');
                    e.path == norm
                        || e.path == format!("{norm}/")
                        || e.path.starts_with(&format!("{norm}/"))
                })
            })
            .collect(),
        _ => all_entries,
    };

    if let Some(opts) = options {
        fs::create_dir_all(&opts.output_dir)?;
    }

    let total_files = selected.iter().filter(|e| !e.is_dir).count() as u64;
    let total_bytes = selected.iter().try_fold(0u64, |sum, e| sum.checked_add(e.uncompressed_size)).ok_or_else(|| ArchiveError::CorruptArchive("Uncompressed size overflow".into()))?;
    fluxzip_core::safety::check_archive_size(total_bytes, archive_bytes)?;
    let total_blocks: u64 = selected
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| {
            e.block_spans
                .as_ref()
                .map(|s| s.len() as u64)
                .unwrap_or(1)
        })
        .sum::<u64>()
        .max(1);

    // Ordinary ZIPs use the sequential streaming decoder below. Do not create
    // workers they cannot use; indexed entries process at most 32 blocks per
    // batch, and entries are still processed in order.
    let worker_count = indexed_worker_count(&selected, threads);
    let mut pool = None;

    let phase = if options.is_some() { "extract" } else { "test" };
    let mut bytes_processed = 0u64;
    let mut files_processed = 0u64;
    let mut blocks_completed = 0u64;
    let mut last_emit = Instant::now();
    let mut output_paths = Vec::new();

    for entry in &selected {
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }

        let safe_rel = sanitize_entry_path(&entry.path).ok_or_else(|| {
            ArchiveError::CorruptArchive(format!("Unsafe path in archive: {}", entry.path))
        })?;

        if entry.is_dir {
            if let Some(opts) = options
                && !safe_rel.as_os_str().is_empty()
            {
                fs::create_dir_all(opts.output_dir.join(&safe_rel))?;
            }
            continue;
        }

        if safe_rel.as_os_str().is_empty() { return Err(ArchiveError::CorruptArchive("Empty file path".into())); }
        if entry.actual_method == METHOD_DEFLATE64 {
            return Err(ArchiveError::Unsupported("Deflate64".into()));
        }
        if entry.encrypted && entry.method != METHOD_WINZIP_AES {
            return Err(ArchiveError::Unsupported("ZipCrypto".into()));
        }
        if entry.encrypted && entry.aes_strength != Some(3) {
            return Err(ArchiveError::Unsupported("Non-AES-256 WinZip encryption".into()));
        }
        if entry.actual_method != METHOD_STORE && entry.actual_method != METHOD_DEFLATE {
            return Err(ArchiveError::Unsupported(format!(
                "ZIP compression method {}",
                entry.actual_method
            )));
        }

        let dest_path = if let Some(opts) = options {
            let dest = opts.output_dir.join(&safe_rel);
            if dest.exists() {
                match opts.overwrite {
                    OverwritePolicy::Error => {
                        return Err(ArchiveError::AlreadyExists(dest.display().to_string()));
                    }
                    OverwritePolicy::Skip => {
                        bytes_processed += entry.uncompressed_size;
                        files_processed += 1;
                        blocks_completed += entry
                            .block_spans
                            .as_ref()
                            .map(|s| s.len() as u64)
                            .unwrap_or(1);
                        continue;
                    }
                    OverwritePolicy::Overwrite => {}
                }
            }
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            Some(dest)
        } else {
            None
        };

        let data_offset = locate_entry_data_offset(&mut reader, entry.local_header_offset)?;
        if data_offset.checked_add(entry.compressed_size).is_none_or(|end| end > archive_bytes) {
            return Err(ArchiveError::CorruptArchive(format!("Entry data outside archive: {}", entry.path)));
        }
        reader.seek(SeekFrom::Start(data_offset))?;

        // Validate the index and acquire worker resources before opening a file.
        // A pool creation failure must not create/truncate the destination.
        let indexed_spans = entry.block_spans.as_ref().filter(|_| {
            !entry.encrypted && entry.actual_method == METHOD_DEFLATE
        });
        if let Some(spans) = indexed_spans {
            if spans.is_empty() || spans.iter().any(|sp| sp.uncompressed_len > 16 * 1024 * 1024 || sp.compressed_len > 17 * 1024 * 1024)
                || spans.iter().map(|sp| sp.compressed_len as u64).sum::<u64>() != entry.compressed_size
                || spans.iter().map(|sp| sp.uncompressed_len as u64).sum::<u64>() != entry.uncompressed_size {
                return Err(ArchiveError::CorruptArchive(format!("Invalid block index: {}", entry.path)));
            }
            if pool.is_none() {
                pool = Some(rayon::ThreadPoolBuilder::new()
                    .num_threads(worker_count)
                    .build()
                    .map_err(|e| ArchiveError::Other(format!("Failed to build thread pool: {e}")))?);
            }
        }

        let mut out_file = match &dest_path {
            Some(p) => Some(BufWriter::with_capacity(512 * 1024, File::create(p)?)),
            None => None,
        };

        // Fast path: SIMD libdeflater parallel decompression + overlapping disk writer thread!
        if let Some(spans) = indexed_spans {
            let pool = pool.as_ref().expect("indexed worker pool initialized");
            let batch_size = (worker_count * 2).clamp(4, 32);
            let total_spans = spans.len();
            let (tx_write, rx_write) = bounded::<Vec<Vec<u8>>>(2);

            let (actual_uncomp, actual_crc) = std::thread::scope(|s| -> Result<(u64, u32)> {
                let out_ref = &mut out_file;
                let writer_handle = s.spawn(move || -> Result<(u64, u32)> {
                    let mut hasher = crc32fast::Hasher::new();
                    let mut written = 0u64;
                    for batch in rx_write {
                        for plain in batch {
                            hasher.update(&plain);
                            if let Some(w) = out_ref.as_mut() {
                                w.write_all(&plain)?;
                            }
                            written += plain.len() as u64;
                        }
                    }
                    Ok((written, hasher.finalize()))
                });

                let mut span_idx = 0usize;
                let mut decomp_err: Option<ArchiveError> = None;

                for chunk_spans in spans.chunks(batch_size) {
                    if cancel.is_cancelled() {
                        decomp_err = Some(ArchiveError::Cancelled);
                        break;
                    }

                    let mut raw_blocks = Vec::with_capacity(chunk_spans.len());
                    for sp in chunk_spans {
                        let is_final = span_idx + 1 == total_spans;
                        // Pre-reserve 2 extra bytes for the empty final fixed-Huffman block marker
                        let cap = sp.compressed_len as usize + if is_final { 0 } else { 2 };
                        let mut buf = Vec::with_capacity(cap);
                        buf.resize(sp.compressed_len as usize, 0);
                        if reader.read_exact(&mut buf).is_err() {
                            decomp_err = Some(ArchiveError::CorruptArchive(format!(
                                "Truncated block in {}",
                                entry.path
                            )));
                            break;
                        }
                        if !is_final {
                            // Append RFC 1951 empty final fixed-Huffman block (BFINAL=1, BTYPE=01, EOB=0)
                            // so SIMD libdeflater can decode the sync-flushed block directly!
                            buf.extend_from_slice(&[0x03, 0x00]);
                        }
                        raw_blocks.push((buf, sp.uncompressed_len as usize));
                        span_idx += 1;
                    }
                    if decomp_err.is_some() {
                        break;
                    }

                    let decompressed: Result<Vec<Vec<u8>>> = pool.install(|| {
                        raw_blocks
                            .into_par_iter()
                            .map_init(Decompressor::new, |decomp, (comp_data, expected_len)| {
                                decompress_block_simd(decomp, &comp_data, expected_len)
                            })
                            .collect()
                    });

                    match decompressed {
                        Ok(plains) => {
                            let batch_bytes: u64 = plains.iter().map(|p| p.len() as u64).sum();
                            let batch_blocks = plains.len() as u64;
                            if tx_write.send(plains).is_err() {
                                break;
                            }
                            bytes_processed += batch_bytes;
                            blocks_completed += batch_blocks;
                        }
                        Err(e) => {
                            decomp_err = Some(e);
                            break;
                        }
                    }

                    if let Some(cb) = on_progress
                        && last_emit.elapsed().as_millis() >= 60
                    {
                        last_emit = Instant::now();
                        emit_extract_progress(
                            cb,
                            phase,
                            bytes_processed,
                            total_bytes,
                            archive_bytes,
                            files_processed,
                            total_files,
                            Some(&entry.path),
                            start,
                            blocks_completed,
                            total_blocks,
                        );
                    }
                }

                drop(tx_write);
                let write_res = writer_handle
                    .join()
                    .map_err(|_| ArchiveError::Other("Writer thread panicked".into()))?;
                if let Some(e) = decomp_err {
                    return Err(e);
                }
                write_res
            })?;

            if actual_uncomp != entry.uncompressed_size || actual_crc != entry.crc32 {
                return Err(ArchiveError::CorruptArchive(format!(
                    "CRC or size mismatch in {}",
                    entry.path
                )));
            }
        } else {
            // Streaming path (Store, single-block Deflate, WinZip AES-256)
            extract_entry_streaming(
                &mut reader,
                entry,
                password,
                out_file.as_mut(),
                cancel,
                &mut bytes_processed,
                total_bytes,
                archive_bytes,
                files_processed,
                total_files,
                start,
                blocks_completed,
                total_blocks,
                &mut last_emit,
                on_progress,
                phase,
            )?;
            blocks_completed += 1;
        }

        if let Some(mut w) = out_file {
            w.flush()?;
        }
        if let Some(p) = dest_path {
            output_paths.push(p);
        }
        files_processed += 1;
    }

    if let Some(cb) = on_progress {
        emit_extract_progress(
            cb,
            phase,
            total_bytes,
            total_bytes,
            archive_bytes,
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
        (archive_bytes as f64 / total_bytes as f64) * 100.0
    } else {
        100.0
    };

    Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
        engine: "fluxzip-zip".to_string(),
        format: ArchiveFormat::Zip,
        files_count: total_files,
        input_bytes: archive_bytes,
        output_bytes: total_bytes,
        elapsed_ms,
        speed_bytes_per_sec: speed,
        ratio_percent: ratio,
        output_paths,
    })
}

/// Fast SIMD decompression using `libdeflater`, falling back to `flate2` on any unexpected stream shape.
fn decompress_block_simd(
    decomp: &mut Decompressor,
    comp: &[u8],
    expected_len: usize,
) -> Result<Vec<u8>> {
    let mut out = vec![0u8; expected_len];
    if let Ok(written) = decomp.deflate_decompress(comp, &mut out)
        && written == expected_len
    {
        return Ok(out);
    }
    decompress_deflate_block_fallback(comp, expected_len)
}

fn decompress_deflate_block_fallback(comp: &[u8], expected_len: usize) -> Result<Vec<u8>> {
    let mut decomp = Decompress::new(false);
    let mut out = Vec::with_capacity(expected_len.saturating_add(1));
    let mut consumed = 0usize;
    while consumed < comp.len() {
        if out.len() == out.capacity() {
            return Err(ArchiveError::CorruptArchive("Deflate exceeds declared block size".into()));
        }
        let before_in = decomp.total_in() as usize;
        let before_out = out.len();
        let status = decomp
            .decompress_vec(&comp[consumed..], &mut out, FlushDecompress::Sync)
            .map_err(|e| ArchiveError::CorruptArchive(format!("Deflate decode error: {e}")))?;
        consumed = decomp.total_in() as usize;
        if status == flate2::Status::StreamEnd {
            break;
        }
        if consumed == before_in && out.len() == before_out {
            break;
        }
    }
    if out.len() != expected_len {
        return Err(ArchiveError::CorruptArchive(format!(
            "Block length mismatch: expected {expected_len}, got {}",
            out.len()
        )));
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn extract_entry_streaming<W: Write,R:Read>(
    reader: &mut R,
    entry: &ParsedEntry,
    password: Option<&str>,
    mut out_file: Option<&mut W>,
    cancel: &CancelToken,
    bytes_processed: &mut u64,
    total_bytes: u64,
    archive_bytes: u64,
    files_processed: u64,
    total_files: u64,
    start: Instant,
    blocks_completed: u64,
    total_blocks: u64,
    last_emit: &mut Instant,
    on_progress: Option<ProgressCallback<'_>>,
    phase: &str,
) -> Result<()> {
    let mut decryptor = if entry.encrypted {
        let pw = password.ok_or(ArchiveError::PasswordRequired)?;
        let overhead = (AES256_SALT_LEN + AES256_PW_VERIFY_LEN + AES256_AUTH_CODE_LEN) as u64;
        if entry.compressed_size < overhead {
            return Err(ArchiveError::CorruptArchive(
                "Encrypted entry smaller than AES-256 overhead".into(),
            ));
        }
        let mut salt = [0u8; AES256_SALT_LEN];
        let mut pw_verify = [0u8; AES256_PW_VERIFY_LEN];
        reader.read_exact(&mut salt)?;
        reader.read_exact(&mut pw_verify)?;
        Some(WinZipAesDecryptor::new_aes256(pw, &salt, &pw_verify)?)
    } else {
        None
    };

    let payload_len = if entry.encrypted {
        entry.compressed_size
            - (AES256_SALT_LEN + AES256_PW_VERIFY_LEN + AES256_AUTH_CODE_LEN) as u64
    } else {
        entry.compressed_size
    };

    let mut hasher = crc32fast::Hasher::new();
    let mut actual_uncomp = 0u64;
    let mut buf = vec![0u8; 256 * 1024];

    {
        struct DecryptLimitedReader<'a,R:Read> {
            inner: &'a mut R,
            remaining: u64,
            decryptor: Option<&'a mut WinZipAesDecryptor>,
        }
        impl<R:Read> Read for DecryptLimitedReader<'_,R> {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                if self.remaining == 0 {
                    return Ok(0);
                }
                let to_read = (out.len() as u64).min(self.remaining) as usize;
                let n = self.inner.read(&mut out[..to_read])?;
                self.remaining -= n as u64;
                if let Some(dec) = self.decryptor.as_deref_mut() {
                    dec.decrypt_in_place(&mut out[..n]);
                }
                Ok(n)
            }
        }

        let limited = DecryptLimitedReader {
            inner: reader,
            remaining: payload_len,
            decryptor: decryptor.as_mut(),
        };

        if entry.actual_method == METHOD_STORE {
            let mut src = limited;
            loop {
                if cancel.is_cancelled() {
                    return Err(ArchiveError::Cancelled);
                }
                let n = src.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                if actual_uncomp.saturating_add(n as u64) > entry.uncompressed_size {
                    return Err(ArchiveError::CorruptArchive(format!("Entry exceeds declared size: {}", entry.path)));
                }
                hasher.update(&buf[..n]);
                if let Some(w) = out_file.as_deref_mut() {
                    w.write_all(&buf[..n])?;
                }
                actual_uncomp += n as u64;
                *bytes_processed += n as u64;
                if let Some(cb) = on_progress
                    && last_emit.elapsed().as_millis() >= 60
                {
                    *last_emit = Instant::now();
                    emit_extract_progress(
                        cb,
                        phase,
                        *bytes_processed,
                        total_bytes,
                        archive_bytes,
                        files_processed,
                        total_files,
                        Some(&entry.path),
                        start,
                        blocks_completed,
                        total_blocks,
                    );
                }
            }
        } else {
            let mut decoder = DeflateDecoder::new(limited);
            loop {
                if cancel.is_cancelled() {
                    return Err(ArchiveError::Cancelled);
                }
                let n = decoder.read(&mut buf).map_err(|e| {
                    ArchiveError::CorruptArchive(format!("Deflate stream error in {}: {e}", entry.path))
                })?;
                if n == 0 {
                    break;
                }
                if actual_uncomp.saturating_add(n as u64) > entry.uncompressed_size {
                    return Err(ArchiveError::CorruptArchive(format!("Entry exceeds declared size: {}", entry.path)));
                }
                hasher.update(&buf[..n]);
                if let Some(w) = out_file.as_deref_mut() {
                    w.write_all(&buf[..n])?;
                }
                actual_uncomp += n as u64;
                *bytes_processed += n as u64;
                if let Some(cb) = on_progress
                    && last_emit.elapsed().as_millis() >= 60
                {
                    *last_emit = Instant::now();
                    emit_extract_progress(
                        cb,
                        phase,
                        *bytes_processed,
                        total_bytes,
                        archive_bytes,
                        files_processed,
                        total_files,
                        Some(&entry.path),
                        start,
                        blocks_completed,
                        total_blocks,
                    );
                }
            }
            let mut rem_reader = decoder.into_inner();
            let mut sink = [0u8; 64];
            while rem_reader.remaining > 0 {
                let n = rem_reader.read(&mut sink)?;
                if n == 0 {
                    break;
                }
            }
        }
    }

    if let Some(dec) = decryptor {
        let mut auth = [0u8; AES256_AUTH_CODE_LEN];
        reader.read_exact(&mut auth)?;
        dec.verify(&auth)?;
    }

    if actual_uncomp != entry.uncompressed_size {
        return Err(ArchiveError::CorruptArchive(format!(
            "Size mismatch in {}: expected {}, got {actual_uncomp}",
            entry.path, entry.uncompressed_size
        )));
    }

    if !(entry.encrypted && entry.aes_version == Some(2)) && hasher.finalize() != entry.crc32 {
        return Err(ArchiveError::CorruptArchive(format!(
            "CRC32 mismatch in {}",
            entry.path
        )));
    }

    Ok(())
}

fn locate_entry_data_offset(reader: &mut (impl Read+Seek), local_header_offset: u64) -> Result<u64> {
    reader.seek(SeekFrom::Start(local_header_offset))?;
    let mut hdr = [0u8; 30];
    reader
        .read_exact(&mut hdr)
        .map_err(|_| ArchiveError::CorruptArchive("Truncated local file header".into()))?;
    let sig = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
    if sig != SIG_LOCAL_FILE_HEADER {
        return Err(ArchiveError::CorruptArchive(
            "Invalid local file header signature".into(),
        ));
    }
    let name_len = u16::from_le_bytes(hdr[26..28].try_into().unwrap()) as u64;
    let extra_len = u16::from_le_bytes(hdr[28..30].try_into().unwrap()) as u64;
    Ok(local_header_offset + 30 + name_len + extra_len)
}

// For the snapshot route, the central member must also identify the exact
// same local header/name and unencrypted Store/Deflate method. Do not treat
// another arbitrary XML part in the selected ZIP as its main document.
fn locate_snapshot_member(reader:&mut (impl Read+Seek),entry:&ParsedEntry,canonical:&str)->Result<(u64,bool)>{
    let corrupt=||ArchiveError::CorruptArchive("Snapshot member header mismatch".into());
    reader.seek(SeekFrom::Start(entry.local_header_offset))?;
    let mut hdr=[0u8;30];reader.read_exact(&mut hdr)?;
    let sig=u32::from_le_bytes(hdr[..4].try_into().unwrap());
    let flags=u16::from_le_bytes(hdr[6..8].try_into().unwrap());
    let method=u16::from_le_bytes(hdr[8..10].try_into().unwrap());
    let crc=u32::from_le_bytes(hdr[14..18].try_into().unwrap());
    let mut compressed=u32::from_le_bytes(hdr[18..22].try_into().unwrap()) as u64;
    let mut expanded=u32::from_le_bytes(hdr[22..26].try_into().unwrap()) as u64;
    let len=u16::from_le_bytes(hdr[26..28].try_into().unwrap()) as usize;
    let extra_len=u16::from_le_bytes(hdr[28..30].try_into().unwrap()) as usize;
    if sig!=SIG_LOCAL_FILE_HEADER||flags!=entry.flags||flags&FLAG_ENCRYPTED!=0||method!=entry.method||len!=canonical.len(){return Err(corrupt())}
    let mut name=vec![0u8;len];reader.read_exact(&mut name)?;
    if name!=canonical.as_bytes(){return Err(ArchiveError::CorruptArchive("Snapshot member name mismatch".into()))}
    let mut extra=vec![0u8;extra_len];reader.read_exact(&mut extra)?;
    let descriptor64=compressed==ZIP64_LIMIT_U32||expanded==ZIP64_LIMIT_U32;
    let mut zip64_seen=false;
    let mut n=0;
    while n<extra.len(){
        if extra.len()-n<4{return Err(corrupt())}
        let id=u16::from_le_bytes(extra[n..n+2].try_into().unwrap());
        let size=u16::from_le_bytes(extra[n+2..n+4].try_into().unwrap()) as usize;
        n+=4;
        let payload=extra.get(n..n+size).ok_or_else(corrupt)?;
        if id==EXTRA_WINZIP_AES{return Err(corrupt())}
        if id==EXTRA_ZIP64 {
            if zip64_seen{return Err(corrupt())}
            zip64_seen=true;
            let mut off=0;
            if expanded==ZIP64_LIMIT_U32{
                expanded=u64::from_le_bytes(payload.get(off..off+8).ok_or_else(corrupt)?.try_into().unwrap());off+=8;
            }
            if compressed==ZIP64_LIMIT_U32{
                compressed=u64::from_le_bytes(payload.get(off..off+8).ok_or_else(corrupt)?.try_into().unwrap());
            }
        }
        n+=size;
    }
    if descriptor64&&!zip64_seen{return Err(corrupt())}
    if flags&FLAG_DATA_DESCRIPTOR==0 {
        if crc!=entry.crc32||compressed!=entry.compressed_size||expanded!=entry.uncompressed_size{return Err(corrupt())}
    }else if (crc!=0&&crc!=entry.crc32)||(compressed!=0&&compressed!=entry.compressed_size)||(expanded!=0&&expanded!=entry.uncompressed_size){
        return Err(corrupt())
    }
    let offset=entry.local_header_offset.checked_add(30+len as u64+extra_len as u64).ok_or_else(corrupt)?;
    Ok((offset,descriptor64))
}

// Ordinary streaming ZIPs may omit local CRC/sizes and optionally use a
// signature on the post-data descriptor. Verify the descriptor's actual
// CRC/sizes; never treat an arbitrary extra-field tag as authenticated data.
fn validate_snapshot_descriptor(reader:&mut (impl Read+Seek),offset:u64,entry:&ParsedEntry,wide:bool)->Result<()>{
    let corrupt=||ArchiveError::CorruptArchive("Snapshot data descriptor mismatch".into());
    let matches=|bytes:&[u8]|->bool{
        if u32::from_le_bytes(bytes[..4].try_into().unwrap())!=entry.crc32{return false}
        let (compressed,expanded)=if wide{
            (u64::from_le_bytes(bytes[4..12].try_into().unwrap()),u64::from_le_bytes(bytes[12..20].try_into().unwrap()))
        }else{
            (u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as u64,u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as u64)
        };
        compressed==entry.compressed_size&&expanded==entry.uncompressed_size
    };
    let len=if wide{20}else{12};
    let mut bytes=[0u8;20];
    reader.seek(SeekFrom::Start(offset))?;
    reader.read_exact(&mut bytes[..len]).map_err(|_|corrupt())?;
    if matches(&bytes[..len]){return Ok(())}
    if u32::from_le_bytes(bytes[..4].try_into().unwrap())==SIG_DATA_DESCRIPTOR{
        reader.seek(SeekFrom::Start(offset.checked_add(4).ok_or_else(corrupt)?))?;
        reader.read_exact(&mut bytes[..len]).map_err(|_|corrupt())?;
        if matches(&bytes[..len]){return Ok(())}
    }
    Err(corrupt())
}

fn parse_central_directory(reader: &mut VolumeReader) -> Result<Vec<ParsedEntry>> {
    parse_central_directory_bounded(reader, None)
}

/// Interactive operations use a tighter metadata memory ceiling and cooperate
/// with cancellation during both reads and parsing.
fn parse_central_directory_bounded(reader: &mut VolumeReader, cancel: Option<&CancelToken>) -> Result<Vec<ParsedEntry>> {
    let total_len=reader.total_len();
    parse_directory_reader(reader,total_len,cancel)
}
fn parse_directory_reader(reader:&mut (impl Read+Seek),total_len:u64,cancel:Option<&CancelToken>)->Result<Vec<ParsedEntry>>{
    if cancel.is_some_and(CancelToken::is_cancelled) { return Err(ArchiveError::Cancelled); }
    if total_len < 22 {
        return Err(ArchiveError::CorruptArchive("File too small to be a ZIP archive".into()));
    }

    let search_len = total_len.min(65557) as usize;
    reader.seek(SeekFrom::Start(total_len - search_len as u64))?;
    let mut tail = vec![0u8; search_len];
    reader.read_exact(&mut tail)?;

    let eocd_sig = SIG_EOCD.to_le_bytes();
    let eocd_rel = (0..=search_len - 22)
        .rev()
        .find(|&i| tail[i..i + 4] == eocd_sig)
        .ok_or_else(|| ArchiveError::CorruptArchive("End of central directory not found".into()))?;

    let eocd_pos = total_len - search_len as u64 + eocd_rel as u64;
    let eocd = &tail[eocd_rel..eocd_rel + 22];

    let mut total_entries = u16::from_le_bytes(eocd[10..12].try_into().unwrap()) as u64;
    let mut cd_size = u32::from_le_bytes(eocd[12..16].try_into().unwrap()) as u64;
    let mut cd_offset = u32::from_le_bytes(eocd[16..20].try_into().unwrap()) as u64;

    if eocd_pos >= 20 {
        reader.seek(SeekFrom::Start(eocd_pos - 20))?;
        let mut loc = [0u8; 20];
        if reader.read_exact(&mut loc).is_ok()
            && u32::from_le_bytes(loc[0..4].try_into().unwrap()) == SIG_ZIP64_EOCD_LOCATOR
        {
            let z64_eocd_offset = u64::from_le_bytes(loc[8..16].try_into().unwrap());
            reader.seek(SeekFrom::Start(z64_eocd_offset))?;
            let mut z64 = [0u8; 56];
            reader
                .read_exact(&mut z64)
                .map_err(|_| ArchiveError::CorruptArchive("Truncated Zip64 EOCD".into()))?;
            if u32::from_le_bytes(z64[0..4].try_into().unwrap()) != SIG_ZIP64_EOCD {
                return Err(ArchiveError::CorruptArchive("Invalid Zip64 EOCD signature".into()));
            }
            total_entries = u64::from_le_bytes(z64[32..40].try_into().unwrap());
            cd_size = u64::from_le_bytes(z64[40..48].try_into().unwrap());
            cd_offset = u64::from_le_bytes(z64[48..56].try_into().unwrap());
        }
    }

    let (max_size, max_entries) = if cancel.is_some() {
        (32 * 1024 * 1024, fluxzip_core::safety::VFS_NODE_LIMIT as u64)
    } else { (256 * 1024 * 1024, 1_000_000) };
    if cd_size > max_size || total_entries > max_entries || cd_offset.checked_add(cd_size).is_none_or(|end| end > eocd_pos) {
        return Err(ArchiveError::CorruptArchive("Invalid or oversized central directory".into()));
    }
    reader.seek(SeekFrom::Start(cd_offset))?;
    let mut cd_buf = vec![0u8; cd_size as usize];
    for chunk in cd_buf.chunks_mut(128 * 1024) {
        if cancel.is_some_and(CancelToken::is_cancelled) { return Err(ArchiveError::Cancelled); }
        reader.read_exact(chunk).map_err(|_| ArchiveError::CorruptArchive("Truncated central directory".into()))?;
    }

    let mut entries = Vec::with_capacity(total_entries.min(1_000_000) as usize);
    let mut pos = 0usize;

    while pos + 46 <= cd_buf.len() {
        if cancel.is_some_and(CancelToken::is_cancelled) { return Err(ArchiveError::Cancelled); }
        if entries.len() as u64 >= total_entries || entries.len() as u64 >= max_entries {
            return Err(ArchiveError::CorruptArchive("Central directory entry count mismatch".into()));
        }
        let sig = u32::from_le_bytes(cd_buf[pos..pos + 4].try_into().unwrap());
        if sig != SIG_CENTRAL_DIR_HEADER {
            return Err(ArchiveError::CorruptArchive(
                "Invalid central directory header signature".into(),
            ));
        }

        let flags = u16::from_le_bytes(cd_buf[pos + 8..pos + 10].try_into().unwrap());
        let method = u16::from_le_bytes(cd_buf[pos + 10..pos + 12].try_into().unwrap());
        let dos_time = u16::from_le_bytes(cd_buf[pos + 12..pos + 14].try_into().unwrap());
        let dos_date = u16::from_le_bytes(cd_buf[pos + 14..pos + 16].try_into().unwrap());
        let crc32 = u32::from_le_bytes(cd_buf[pos + 16..pos + 20].try_into().unwrap());
        let mut comp_size = u32::from_le_bytes(cd_buf[pos + 20..pos + 24].try_into().unwrap()) as u64;
        let mut uncomp_size = u32::from_le_bytes(cd_buf[pos + 24..pos + 28].try_into().unwrap()) as u64;
        let name_len = u16::from_le_bytes(cd_buf[pos + 28..pos + 30].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(cd_buf[pos + 30..pos + 32].try_into().unwrap()) as usize;
        let comment_len = u16::from_le_bytes(cd_buf[pos + 32..pos + 34].try_into().unwrap()) as usize;
        let mut local_offset = u32::from_le_bytes(cd_buf[pos + 42..pos + 46].try_into().unwrap()) as u64;

        let end_entry = pos + 46 + name_len + extra_len + comment_len;
        if end_entry > cd_buf.len() {
            return Err(ArchiveError::CorruptArchive("Truncated central directory entry".into()));
        }

        let name = String::from_utf8_lossy(&cd_buf[pos + 46..pos + 46 + name_len]).to_string();
        let extra = &cd_buf[pos + 46 + name_len..pos + 46 + name_len + extra_len];

        let external_attributes = u32::from_le_bytes(cd_buf[pos + 38..pos + 42].try_into().unwrap());
        let unix_kind = (external_attributes >> 16) & 0xF000;
        if !matches!(unix_kind, 0 | 0x4000 | 0x8000) || external_attributes & 0x400 != 0 {
            return Err(ArchiveError::CorruptArchive("Links or special files in ZIP archives are not supported".into()));
        }
        let mut actual_method = method;
        let mut aes_version = None;
        let mut aes_strength = None;
        let mut block_spans = None;

        let mut ep = 0usize;
        while ep + 4 <= extra.len() {
            let id = u16::from_le_bytes(extra[ep..ep + 2].try_into().unwrap());
            let sz = u16::from_le_bytes(extra[ep + 2..ep + 4].try_into().unwrap()) as usize;
            if ep + 4 + sz > extra.len() {
                break;
            }
            let payload = &extra[ep + 4..ep + 4 + sz];
            match id {
                EXTRA_ZIP64 => {
                    let mut zp = 0;
                    if uncomp_size == ZIP64_LIMIT_U32 && zp + 8 <= payload.len() {
                        uncomp_size = u64::from_le_bytes(payload[zp..zp + 8].try_into().unwrap());
                        zp += 8;
                    }
                    if comp_size == ZIP64_LIMIT_U32 && zp + 8 <= payload.len() {
                        comp_size = u64::from_le_bytes(payload[zp..zp + 8].try_into().unwrap());
                        zp += 8;
                    }
                    if local_offset == ZIP64_LIMIT_U32 && zp + 8 <= payload.len() {
                        local_offset = u64::from_le_bytes(payload[zp..zp + 8].try_into().unwrap());
                    }
                }
                EXTRA_WINZIP_AES if payload.len() >= 7 => {
                    aes_version = Some(u16::from_le_bytes(payload[0..2].try_into().unwrap()));
                    aes_strength = Some(payload[4]);
                    actual_method = u16::from_le_bytes(payload[5..7].try_into().unwrap());
                }
                EXTRA_FLUXZIP_BLOCKS => {
                    block_spans = decode_block_index(payload);
                }
                _ => {}
            }
            ep += 4 + sz;
        }

        let is_dir = name.ends_with('/');
        let encrypted = (flags & FLAG_ENCRYPTED) != 0 || method == METHOD_WINZIP_AES;

        entries.push(ParsedEntry {
            path: name,
            is_dir,
            method,
            actual_method,
            flags,
            crc32,
            compressed_size: comp_size,
            uncompressed_size: uncomp_size,
            local_header_offset: local_offset,
            modified: dos_to_datetime(dos_time, dos_date),
            encrypted,
            aes_version,
            aes_strength,
            block_spans,
        });

        pos = end_entry;
    }

    if entries.len() as u64 != total_entries { return Err(ArchiveError::CorruptArchive("Central directory entry count mismatch".into())); }
    Ok(entries)
}

fn method_name(method: u16, actual_method: u16, aes_strength: Option<u8>) -> String {
    let base = match actual_method {
        METHOD_STORE => "Store",
        METHOD_DEFLATE => "Deflate",
        METHOD_DEFLATE64 => "Deflate64",
        other => return format!("Method {other}"),
    };
    if method == METHOD_WINZIP_AES {
        let bits = match aes_strength {
            Some(1) => "AES-128",
            Some(2) => "AES-192",
            _ => "AES-256",
        };
        format!("{base} + {bits}")
    } else {
        base.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_extract_progress(
    cb: ProgressCallback<'_>,
    phase: &str,
    bytes_processed: u64,
    total_bytes: u64,
    archive_bytes: u64,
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
        compressed_bytes: archive_bytes,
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
mod snapshot_integrity_tests {
    use super::*;
    const MEMBER:&str="word/document.xml";
    const TEXT:&[u8]=b"synthetic member";
    fn w16(out:&mut Vec<u8>,n:u16){out.extend(n.to_le_bytes())}
    fn w32(out:&mut Vec<u8>,n:u32){out.extend(n.to_le_bytes())}
    fn w64(out:&mut Vec<u8>,n:u64){out.extend(n.to_le_bytes())}
    // Small independent Store ZIP: no writer helpers share the code under test.
    fn fixture(descriptor:Option<bool>,wide:bool,bad_local:bool,bad_descriptor:bool,forged_aes:bool)->Vec<u8>{
        let mut b=Vec::new();
        let size=TEXT.len() as u32;
        let crc=crc32fast::hash(TEXT);
        let claimed_crc=if forged_aes{0}else{crc};
        let flags=FLAG_UTF8|if descriptor.is_some(){FLAG_DATA_DESCRIPTOR}else{0};
        let mut extra=Vec::new();
        if wide{
            w16(&mut extra,EXTRA_ZIP64);w16(&mut extra,16);
            let header_size=if descriptor.is_some(){0}else{size as u64};
            w64(&mut extra,header_size);w64(&mut extra,header_size);
        }
        let mut aes=Vec::new();
        if forged_aes{
            w16(&mut aes,EXTRA_WINZIP_AES);w16(&mut aes,7);w16(&mut aes,2);
            aes.extend(b"AE");aes.push(3);w16(&mut aes,METHOD_STORE);
            extra.extend(&aes);
        }
        w32(&mut b,SIG_LOCAL_FILE_HEADER);w16(&mut b,if wide{45}else{20});
        w16(&mut b,flags);w16(&mut b,METHOD_STORE);w16(&mut b,0);w16(&mut b,0);
        w32(&mut b,if bad_local{1}else if descriptor.is_some(){0}else{claimed_crc});
        let local_size=if wide{u32::MAX}else if descriptor.is_some(){0}else{size};
        w32(&mut b,local_size);w32(&mut b,local_size);
        w16(&mut b,MEMBER.len() as u16);w16(&mut b,extra.len() as u16);b.extend(MEMBER.as_bytes());b.extend(extra);
        b.extend(TEXT);
        if let Some(signature)=descriptor{
            if signature{w32(&mut b,SIG_DATA_DESCRIPTOR)}
            w32(&mut b,if bad_descriptor{1}else{claimed_crc});
            if wide{w64(&mut b,size as u64);w64(&mut b,size as u64)}
            else{w32(&mut b,size);w32(&mut b,size)}
        }
        let central=b.len() as u32;
        w32(&mut b,SIG_CENTRAL_DIR_HEADER);w16(&mut b,20);w16(&mut b,if wide{45}else{20});
        w16(&mut b,flags);w16(&mut b,METHOD_STORE);w16(&mut b,0);w16(&mut b,0);
        w32(&mut b,claimed_crc);w32(&mut b,size);w32(&mut b,size);
        w16(&mut b,MEMBER.len() as u16);w16(&mut b,aes.len() as u16);
        w16(&mut b,0);w16(&mut b,0);w16(&mut b,0);w32(&mut b,0);w32(&mut b,0);
        b.extend(MEMBER.as_bytes());b.extend(aes);
        let cd_size=b.len() as u32-central;
        w32(&mut b,SIG_EOCD);w16(&mut b,0);w16(&mut b,0);w16(&mut b,1);w16(&mut b,1);
        w32(&mut b,cd_size);w32(&mut b,central);w16(&mut b,0);b
    }
    #[test]fn snapshot_valid_signed_unsigned_descriptors_and_zip64(){
        for wide in [false,true]{
            for dd in [None,Some(false),Some(true)]{
                assert_eq!(preview_zip_snapshot(&fixture(dd,wide,false,false,false),MEMBER,&CancelToken::new(),1024).unwrap(),TEXT);
            }
        }
    }
    #[test]fn snapshot_rejects_descriptor_header_flag_and_crc_forgery(){
        for wide in [false,true]{
            for dd in [None,Some(false),Some(true)]{
                assert!(preview_zip_snapshot(&fixture(dd,wide,true,false,false),MEMBER,&CancelToken::new(),1024).is_err());
                if dd.is_some(){
                    assert!(preview_zip_snapshot(&fixture(dd,wide,false,true,false),MEMBER,&CancelToken::new(),1024).is_err());
                    let mut wrong=fixture(dd,wide,false,false,false);wrong[6]&=!(FLAG_DATA_DESCRIPTOR as u8);
                    assert!(preview_zip_snapshot(&wrong,MEMBER,&CancelToken::new(),1024).is_err());
                }
            }
        }
    }
    #[test]fn forged_plain_aes_never_waives_crc_in_snapshot_or_existing_preview(){
        let bytes=fixture(None,false,false,false,true);
        assert!(preview_zip_snapshot(&bytes,MEMBER,&CancelToken::new(),1024).is_err());
        let d=tempfile::tempdir().unwrap();let path=d.path().join("forged.zip");
        std::fs::write(&path,bytes).unwrap();
        assert!(preview_zip(&path,MEMBER,None,&CancelToken::new()).is_err());
    }
}

#[cfg(test)]
mod worker_tests {
    use super::*;
    use fluxzip_core::{ArchiveEngine, CompressionSettings};

    #[test]
    fn zip_worker_budget_follows_actual_indexed_work() {
        let dir = tempfile::tempdir().unwrap();
        let small = dir.path().join("small.bin");
        let large = dir.path().join("large.bin");
        let small_bytes = vec![3; 4096];
        // Bounded pseudo-random data avoids enormous compression ratios.
        let large_bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 17) as u8).collect();
        fs::write(&small, &small_bytes).unwrap();
        fs::write(&large, &large_bytes).unwrap();
        let engine = crate::ParallelZipEngine::new();
        let token = CancelToken::new();
        let settings = CompressionSettings { threads: 2, block_size: 1024 * 1024, ..Default::default() };
        let small_zip = dir.path().join("small.zip");
        let mixed_zip = dir.path().join("mixed.zip");
        engine.compress(&[small.clone()], &small_zip, &settings, &token, None).unwrap();
        engine.compress(&[small, large], &mixed_zip, &settings, &token, None).unwrap();
        let small_entries = parse_central_directory(&mut VolumeReader::open(&small_zip).unwrap()).unwrap();
        let mixed_entries = parse_central_directory(&mut VolumeReader::open(&mixed_zip).unwrap()).unwrap();
        assert_eq!(indexed_worker_count(&small_entries, usize::MAX), 0);
        assert_eq!(indexed_worker_count(&mixed_entries, usize::MAX), 3);
        assert_eq!(indexed_worker_count(&mixed_entries, 1), 1);
        let mut encrypted = mixed_entries.clone();
        for entry in &mut encrypted { entry.encrypted = true; }
        assert_eq!(indexed_worker_count(&encrypted, usize::MAX), 0);
        // Even an adversarial or accidental oversized request cannot create
        // more workers than useful blocks. Verify streaming and indexed data.
        engine.test(&small_zip, None, usize::MAX, &token, None).unwrap();
        engine.test(&mixed_zip, None, usize::MAX, &token, None).unwrap();
        let output_dir = dir.path().join("out");
        let opts = ExtractOptions { output_dir: output_dir.clone(), include: vec![], threads: usize::MAX, password: None, overwrite: OverwritePolicy::Error };
        engine.extract(&mixed_zip, &opts, &token, None).unwrap();
        assert_eq!(fs::read(output_dir.join("small.bin")).unwrap(), small_bytes);
        assert_eq!(fs::read(output_dir.join("large.bin")).unwrap(), large_bytes);
        assert!(matches!(engine.extract(&mixed_zip, &opts, &token, None), Err(ArchiveError::AlreadyExists(_))));
        token.cancel();
        assert!(matches!(engine.test(&mixed_zip, None, usize::MAX, &token, None), Err(ArchiveError::Cancelled)));
        assert_eq!(fs::read(output_dir.join("large.bin")).unwrap(), large_bytes);
    }
    #[test]
    fn malformed_index_does_not_create_or_truncate_destination() {
        let d=tempfile::tempdir().unwrap();
        let data=d.path().join("input.bin");
        let archive=d.path().join("fixture.zip");
        let bytes:Vec<u8>=(0..3_000_000u32).map(|i|(i.wrapping_mul(2654435761)>>17) as u8).collect();
        fs::write(&data,bytes).unwrap();
        let engine=crate::ParallelZipEngine::new();let token=CancelToken::new();
        let settings=CompressionSettings{threads:2,block_size:1024*1024,..Default::default()};
        engine.compress(&[data],&archive,&settings,&token,None).unwrap();
        let mut contents=fs::read(&archive).unwrap();
        let eocd=contents.windows(4).rposition(|w|w==SIG_EOCD.to_le_bytes()).unwrap();
        let central=u32::from_le_bytes(contents[eocd+16..eocd+20].try_into().unwrap()) as usize;
        assert_eq!(&contents[central..central+4],&SIG_CENTRAL_DIR_HEADER.to_le_bytes());
        let name_len=u16::from_le_bytes(contents[central+28..central+30].try_into().unwrap()) as usize;
        let extra_len=u16::from_le_bytes(contents[central+30..central+32].try_into().unwrap()) as usize;
        let mut pos=central+46+name_len;let end=pos+extra_len;
        let mut changed=false;
        while pos+4<=end{
            let id=u16::from_le_bytes(contents[pos..pos+2].try_into().unwrap());
            let len=u16::from_le_bytes(contents[pos+2..pos+4].try_into().unwrap()) as usize;
            if id==EXTRA_FLUXZIP_BLOCKS{
                let first=pos+4+6;
                let old=u32::from_le_bytes(contents[first..first+4].try_into().unwrap());
                contents[first..first+4].copy_from_slice(&(old+1).to_le_bytes());
                changed=true;break
            }
            pos+=4+len;
        }
        assert!(changed);
        fs::write(&archive,&contents).unwrap();
        let output_dir=d.path().join("out");
        fs::create_dir(&output_dir).unwrap();
        let target=output_dir.join("input.bin");
        let opts=ExtractOptions{output_dir,include:vec![],threads:usize::MAX,password:None,overwrite:OverwritePolicy::Overwrite};
        let check=||assert!(matches!(engine.extract(&archive,&opts,&token,None),Err(ArchiveError::CorruptArchive(ref e)) if e.contains("Invalid block index")));
        check();assert!(!target.exists());
        fs::write(&target,b"keep original").unwrap();
        check();assert_eq!(fs::read(target).unwrap(),b"keep original");
    }

}
