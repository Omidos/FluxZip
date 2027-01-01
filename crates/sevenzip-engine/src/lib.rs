mod native_7z;
mod iso9660;
mod tar_zst;

use chrono::{DateTime, NaiveDateTime, Utc};
use fluxzip_core::{
    ArchiveEngine, ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveListing, CancelToken,
    CompressionSettings, ExtractOptions, OperationSummary, OverwritePolicy, ProgressCallback,
    ProgressEvent, Result, detect_format,
};
use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn new_command(program: impl AsRef<OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Adapter around the external LGPL-2.1 7-Zip binary (`7zz` / `7z`), plus native multi-threaded `.tar.zst`.
#[derive(Debug, Clone)]
pub struct SevenZipEngine {
    binary: Option<PathBuf>,
}

impl Default for SevenZipEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SevenZipEngine {
    pub fn new() -> Self {
        Self {
            binary: if cfg!(target_os = "android") { None } else { locate_7z_binary() },
        }
    }

    pub fn with_binary(path: PathBuf) -> Self {
        Self { binary: Some(path) }
    }

    /// Read-only interactive archive operations never fall back to external tools.
    pub fn list_for_vfs(&self, archive: &Path, password: Option<&str>, cancel: &CancelToken) -> Result<ArchiveListing> {
        match detect_format(archive) {
            ArchiveFormat::SevenZip => native_7z::list_7z_vfs(archive, password, cancel),
            ArchiveFormat::TarZst => tar_zst::list_tar_zst_vfs(archive, cancel),
            _ => Err(ArchiveError::Unsupported("Virtual filesystem supports ZIP, 7z and TAR.ZST".into())),
        }
    }

    pub fn preview_entry(&self, archive: &Path, canonical: &str, password: Option<&str>, cancel: &CancelToken) -> Result<Vec<u8>> {
        match detect_format(archive) {
            ArchiveFormat::SevenZip => native_7z::preview_7z_native(archive, canonical, password, cancel),
            ArchiveFormat::TarZst => tar_zst::preview_tar_zst(archive, canonical, cancel),
            _ => Err(ArchiveError::Unsupported("Preview supports ZIP, 7z and TAR.ZST".into())),
        }
    }

    pub fn list_for_vfs_open(&self,format:ArchiveFormat,archive:&Path,file:std::fs::File,password:Option<&str>,cancel:&CancelToken)->Result<ArchiveListing>{
        match format{
            ArchiveFormat::SevenZip=>native_7z::list_7z_open(archive,file,password,cancel),
            ArchiveFormat::TarZst=>tar_zst::scan_tar_zst_open(archive,file,None,cancel).map(|(listing,_)|listing),
            ArchiveFormat::Iso if password.is_none()=>iso9660::list(archive,file,cancel),
            _=>Err(ArchiveError::Unsupported("Virtual filesystem supports ZIP, 7z and TAR.ZST".into())),
        }
    }
    pub fn preview_entry_open(&self,format:ArchiveFormat,archive:&Path,file:std::fs::File,canonical:&str,password:Option<&str>,cancel:&CancelToken)->Result<Vec<u8>>{
        match format{
            ArchiveFormat::SevenZip=>native_7z::preview_7z_open(file,canonical,password,cancel),
            ArchiveFormat::TarZst=>tar_zst::scan_tar_zst_open(archive,file,Some(canonical),cancel).map(|(_,bytes)|bytes.expect("validated preview")),
            ArchiveFormat::Iso if password.is_none()=>iso9660::preview(file,canonical,cancel),
            _=>Err(ArchiveError::Unsupported("Preview supports ZIP, 7z and TAR.ZST".into())),
        }
    }
    pub fn binary_path(&self) -> Option<&Path> {
        self.binary.as_deref()
    }

    fn require_binary(&self) -> Result<&Path> {
        self.binary.as_deref().ok_or_else(|| {
            ArchiveError::BackendUnavailable(
                "7-Zip (7zz/7z) executable not found. Install 7zip or place 7zz beside FluxZip."
                    .into(),
            )
        })
    }
}

impl ArchiveEngine for SevenZipEngine {
    fn name(&self) -> &'static str {
        "7-zip"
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
        if settings.format == ArchiveFormat::TarZst {
            return tar_zst::compress_tar_zst(inputs, output, settings, cancel, on_progress);
        }

        if settings.format == ArchiveFormat::SevenZip && (self.binary.is_none() || settings.excluded_input.is_some()) {
            return native_7z::compress_7z_native(inputs, output, settings, cancel, on_progress);
        }

        if settings.excluded_input.is_some() {
            return Err(ArchiveError::Unsupported("This archive format cannot safely replace an archive inside a selected folder. Choose ZIP, 7z, TAR.ZST, or a destination outside the selected folder.".into()));
        }
        if inputs.is_empty() {
            return Err(ArchiveError::InvalidInput("No input files specified".into()));
        }

        let bin = self.require_binary()?;
        let start = Instant::now();

        if output.exists() {
            match settings.overwrite {
                OverwritePolicy::Error | OverwritePolicy::Skip => {
                    return Err(ArchiveError::AlreadyExists(output.display().to_string()));
                }
                OverwritePolicy::Overwrite => {
                    let _ = fs::remove_file(output);
                }
            }
        }
        if let Some(parent) = output.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let input_bytes = compute_input_bytes(inputs);
        let threads = settings.effective_threads();

        // Compound tar.* (tar.gz, tar.xz, tar.bz2) are created in two fast steps via 7z
        let compound_inner = match settings.format {
            ArchiveFormat::TarGz => Some(("gzip", "gz")),
            ArchiveFormat::TarXz => Some(("xz", "xz")),
            ArchiveFormat::TarBz2 => Some(("bzip2", "bz2")),
            _ => None,
        };

        if let Some((outer_type, _ext)) = compound_inner {
            let pid = std::process::id();
            let tmp_tar = PathBuf::from(format!("{}.fluxzip.{pid}.tar", output.display()));

            let mut tar_args = vec![
                "a".to_string(),
                "-ttar".to_string(),
                "-y".to_string(),
                "-bsp1".to_string(),
                tmp_tar.to_string_lossy().to_string(),
            ];
            for inp in inputs {
                tar_args.push(inp.to_string_lossy().to_string());
            }
            let tar_res = run_7z_streaming(bin, &tar_args, "compress", input_bytes, start, cancel, on_progress);
            if let Err(e) = tar_res {
                let _ = fs::remove_file(&tmp_tar);
                return Err(e);
            }

            let outer_args = vec![
                "a".to_string(),
                format!("-t{outer_type}"),
                format!("-mx={}", settings.level.min(9)),
                format!("-mmt={threads}"),
                "-y".to_string(),
                "-bsp1".to_string(),
                output.to_string_lossy().to_string(),
                tmp_tar.to_string_lossy().to_string(),
            ];
            let outer_res =
                run_7z_streaming(bin, &outer_args, "compress", input_bytes, start, cancel, on_progress);
            let _ = fs::remove_file(&tmp_tar);
            outer_res?;
        } else {
            let type_flag = match settings.format {
                ArchiveFormat::SevenZip => "-t7z",
                ArchiveFormat::Tar => "-ttar",
                ArchiveFormat::Zip => "-tzip",
                other => {
                    return Err(ArchiveError::Unsupported(format!(
                        "Cannot create archive of format {}",
                        other.display_name()
                    )));
                }
            };

            let mut args = vec![
                "a".to_string(),
                type_flag.to_string(),
                format!("-mx={}", settings.level.min(9)),
                format!("-mmt={threads}"),
                "-y".to_string(),
                "-bsp1".to_string(),
            ];

            if let Some(vol) = settings.volume_size {
                args.push(format!("-v{}b", vol.max(64 * 1024)));
            }

            if let Some(pw) = settings.password.as_deref()
                && !pw.is_empty()
            {
                args.push(format!("-p{pw}"));
                if settings.format == ArchiveFormat::SevenZip && settings.encrypt_headers {
                    args.push("-mhe=on".to_string());
                }
            }

            args.push(output.to_string_lossy().to_string());
            for inp in inputs {
                args.push(inp.to_string_lossy().to_string());
            }

            run_7z_streaming(bin, &args, "compress", input_bytes, start, cancel, on_progress)?;
        }

        let (output_paths, output_bytes) = collect_output_paths(output, settings.volume_size.is_some());
        let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
        let speed = input_bytes as f64 / (elapsed_ms as f64 / 1000.0);
        let ratio = if input_bytes > 0 {
            output_bytes as f64 / input_bytes as f64 * 100.0
        } else {
            100.0
        };

        Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
            engine: "7-zip".into(),
            format: settings.format,
            files_count: inputs.len() as u64,
            input_bytes,
            output_bytes,
            elapsed_ms,
            speed_bytes_per_sec: speed,
            ratio_percent: ratio,
            output_paths,
        })
    }

    fn extract(
        &self,
        archive: &Path,
        options: &ExtractOptions,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        let format = detect_format(archive);
        if format == ArchiveFormat::TarZst {
            return tar_zst::extract_tar_zst(archive, options, cancel, on_progress);
        }
        if format == ArchiveFormat::SevenZip && self.binary.is_none() {
            return native_7z::extract_7z_native(archive, options, cancel, on_progress);
        }

        let bin = self.require_binary()?;
        let start = Instant::now();
        let archive_size = fs::metadata(archive)?.len();
        fs::create_dir_all(&options.output_dir)?;

        let mut args = vec![
            "x".to_string(),
            format!("-o{}", options.output_dir.display()),
            format!("-mmt={}", options.effective_threads()),
            "-bsp1".to_string(),
        ];

        match options.overwrite {
            OverwritePolicy::Overwrite => args.push("-aoa".to_string()),
            OverwritePolicy::Skip => args.push("-aos".to_string()),
            OverwritePolicy::Error => args.push("-aos".to_string()), // never rename or clobber on conflict
        }

        if let Some(pw) = options.password.as_deref() {
            args.push(format!("-p{pw}"));
        } else {
            // Never hang prompting interactively on stdin
            args.push("-p".to_string());
        }

        // Protect against 7-Zip's switch/list-file parsing. Validate raw names
        // before any filesystem writes, including for direct engine callers.
        let listing = self.list(archive, options.password.as_deref())?;
        fluxzip_core::safety::check_archive_size(listing.total_uncompressed, archive_size)?;
        if options.overwrite == OverwritePolicy::Error {
            for entry in &listing.entries {
                if !options.include.is_empty() && !options.include.iter().any(|inc| {
                    let inc=inc.trim_end_matches('/'); entry.path==inc || entry.path.starts_with(&format!("{inc}/"))
                }) { continue; }
                if !entry.is_dir && options.output_dir.join(fluxzip_core::safety::safe_archive_path(&entry.path)?).exists() {
                    return Err(ArchiveError::AlreadyExists(entry.path.clone()));
                }
            }
        }
        args.push("--".into());
        args.push(archive.to_string_lossy().to_string());
        for inc in &options.include {
            args.push(inc.clone());
        }

        run_7z_streaming(bin, &args, "extract", archive_size, start, cancel, on_progress)?;

        let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
        Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
            engine: "7-zip".into(),
            format,
            files_count: 0,
            input_bytes: archive_size,
            output_bytes: archive_size,
            elapsed_ms,
            speed_bytes_per_sec: archive_size as f64 / (elapsed_ms as f64 / 1000.0),
            ratio_percent: 100.0,
            output_paths: vec![options.output_dir.clone()],
        })
    }

    fn list(&self, archive: &Path, password: Option<&str>) -> Result<ArchiveListing> {
        let format = detect_format(archive);
        if format == ArchiveFormat::TarZst {
            return tar_zst::list_tar_zst(archive);
        }
        if format == ArchiveFormat::SevenZip && self.binary.is_none() {
            return native_7z::list_7z_native(archive, password);
        }

        let bin = self.require_binary()?;
        let mut cmd = new_command(bin);
        cmd.arg("l").arg("-slt").arg("-ba");
        if let Some(pw) = password {
            cmd.arg(format!("-p{pw}"));
        } else {
            cmd.arg("-p");
        }
        cmd.arg(archive);

        let out = cmd.output()?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            return Err(classify_7z_error(&stderr, &stdout));
        }

        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let Some((key,value)) = line.trim().split_once(" = ") else { continue; };
            if matches!(key, "Symbolic Link" | "Hard Link" | "Alternate Stream") && !value.is_empty()
                || key == "Attributes" && value.split_whitespace().any(|a| a.starts_with('l') && a.len() >= 10) {
                return Err(ArchiveError::CorruptArchive("Archive contains a link or alternate stream".into()));
            }
        }
        let entries = parse_slt_listing(&text);
        for entry in &entries { fluxzip_core::safety::safe_archive_path(&entry.path)?; }
        let total_uncompressed = entries.iter().fold(0u64, |sum,e| sum.saturating_add(e.uncompressed_size));
        let total_compressed = entries.iter().fold(0u64, |sum,e| sum.saturating_add(e.compressed_size));
        let encrypted = entries.iter().any(|e| e.encrypted);

        Ok(ArchiveListing {
            path: archive.to_path_buf(),
            format,
            engine: "7-zip".into(),
            encrypted,
            total_uncompressed,
            total_compressed,
            entries,
        })
    }

    fn test(
        &self,
        archive: &Path,
        password: Option<&str>,
        threads: usize,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        let format = detect_format(archive);
        if format == ArchiveFormat::TarZst {
            return tar_zst::test_tar_zst(archive, cancel, on_progress);
        }
        if format == ArchiveFormat::SevenZip && self.binary.is_none() {
            return native_7z::test_7z_native(archive, password, threads, cancel, on_progress);
        }

        let bin = self.require_binary()?;
        let start = Instant::now();
        let archive_size = fs::metadata(archive)?.len();
        let eff_threads = if threads == 0 {
            std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
        } else {
            threads.max(1)
        };

        let mut args = vec![
            "t".to_string(),
            format!("-mmt={eff_threads}"),
            "-bsp1".to_string(),
        ];
        if let Some(pw) = password {
            args.push(format!("-p{pw}"));
        } else {
            args.push("-p".to_string());
        }
        args.push(archive.to_string_lossy().to_string());

        run_7z_streaming(bin, &args, "test", archive_size, start, cancel, on_progress)?;

        let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
        Ok(OperationSummary {
            directories_count: None,
            destination_dir: None,
            engine: "7-zip".into(),
            format,
            files_count: 0,
            input_bytes: archive_size,
            output_bytes: archive_size,
            elapsed_ms,
            speed_bytes_per_sec: archive_size as f64 / (elapsed_ms as f64 / 1000.0),
            ratio_percent: 100.0,
            output_paths: vec![],
        })
    }
}

fn run_7z_streaming(
    bin: &Path,
    args: &[String],
    phase: &str,
    total_bytes: u64,
    start: Instant,
    cancel: &CancelToken,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<()> {
    let mut child = new_command(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();

    let stderr_handle = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });

    // Read stdout in chunks to parse progress percentages (e.g. " 42% - file.bin")
    let mut stdout_acc = String::new();
    let mut buf = [0u8; 512];
    let mut last_pct = 0.0f64;

    loop {
        if cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ArchiveError::Cancelled);
        }

        // Poll child or read stdout
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let chunk = String::from_utf8_lossy(&buf[..n]);
                stdout_acc.push_str(&chunk);
                if let Some((pct, entry)) = parse_7z_progress(&chunk) {
                    if pct >= last_pct {
                        last_pct = pct;
                        if let Some(cb) = on_progress {
                            let elapsed = start.elapsed().as_secs_f64().max(0.001);
                            let processed = ((pct / 100.0) * total_bytes as f64) as u64;
                            let speed = processed as f64 / elapsed;
                            let eta = if pct > 1.0 && pct < 100.0 {
                                Some(elapsed * (100.0 - pct) / pct)
                            } else {
                                None
                            };
                            cb(ProgressEvent {
                                phase: phase.into(),
                                bytes_processed: processed,
                                total_bytes,
                                compressed_bytes: 0,
                                files_processed: 0,
                                total_files: 0,
                                current_entry: entry,
                                speed_bytes_per_sec: speed,
                                eta_seconds: eta,
                                percent: pct,
                                engine: "7-zip".into(),
                                blocks_completed: (pct as u64).min(100),
                                blocks_total: 100,
                            });
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = child.kill();
                return Err(ArchiveError::Io(e));
            }
        }
    }

    let status = loop {
        if cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ArchiveError::Cancelled);
        }
        if let Some(st) = child.try_wait()? {
            break st;
        }
        std::thread::sleep(Duration::from_millis(20));
    };

    let stderr_str = stderr_handle.join().unwrap_or_default();
    if !status.success() {
        return Err(classify_7z_error(&stderr_str, &stdout_acc));
    }

    if let Some(cb) = on_progress {
        let elapsed = start.elapsed().as_secs_f64().max(0.001);
        cb(ProgressEvent {
            phase: phase.into(),
            bytes_processed: total_bytes,
            total_bytes,
            compressed_bytes: 0,
            files_processed: 0,
            total_files: 0,
            current_entry: None,
            speed_bytes_per_sec: total_bytes as f64 / elapsed,
            eta_seconds: None,
            percent: 100.0,
            engine: "7-zip".into(),
            blocks_completed: 100,
            blocks_total: 100,
        });
    }

    Ok(())
}

fn parse_7z_progress(chunk: &str) -> Option<(f64, Option<String>)> {
    let mut best: Option<(f64, Option<String>)> = None;
    for part in chunk.split(['\r', '\n']) {
        let trimmed = part.trim();
        if let Some(pct_idx) = trimmed.find('%') {
            let num_str = trimmed[..pct_idx].trim();
            if let Ok(pct) = num_str.parse::<f64>()
                && (0.0..=100.0).contains(&pct)
            {
                let rest = trimmed[pct_idx + 1..].trim();
                let entry = rest
                    .split_once(" - ")
                    .or_else(|| rest.split_once("+ "))
                    .map(|(_, name)| name.trim().to_string())
                    .filter(|s| !s.is_empty());
                best = Some((pct, entry));
            }
        }
    }
    best
}

fn parse_slt_listing(text: &str) -> Vec<ArchiveEntry> {
    let mut entries = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_is_dir = false;
    let mut cur_size = 0u64;
    let mut cur_packed = 0u64;
    let mut cur_modified: Option<DateTime<Utc>> = None;
    let mut cur_crc: Option<u32> = None;
    let mut cur_encrypted = false;
    let mut cur_method = String::new();

    let flush = |entries: &mut Vec<ArchiveEntry>,
                 path: &mut Option<String>,
                 is_dir: &mut bool,
                 size: &mut u64,
                 packed: &mut u64,
                 modified: &mut Option<DateTime<Utc>>,
                 crc: &mut Option<u32>,
                 encrypted: &mut bool,
                 method: &mut String| {
        if let Some(p) = path.take() {
            entries.push(ArchiveEntry {
                path: p.replace('\\', "/"),
                is_dir: *is_dir,
                uncompressed_size: *size,
                compressed_size: *packed,
                modified: *modified,
                crc32: *crc,
                encrypted: *encrypted,
                method: if method.is_empty() {
                    "7z".into()
                } else {
                    std::mem::take(method)
                },
                has_block_index: false,
            });
        }
        *is_dir = false;
        *size = 0;
        *packed = 0;
        *modified = None;
        *crc = None;
        *encrypted = false;
        method.clear();
    };

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(
                &mut entries,
                &mut cur_path,
                &mut cur_is_dir,
                &mut cur_size,
                &mut cur_packed,
                &mut cur_modified,
                &mut cur_crc,
                &mut cur_encrypted,
                &mut cur_method,
            );
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(" = ") {
            match k {
                "Path" => cur_path = Some(v.to_string()),
                "Folder" => cur_is_dir = v == "+",
                "Attributes" => { if v.starts_with('D') || v.split_whitespace().any(|a| a.starts_with('d') && a.len() >= 10) { cur_is_dir = true; } },
                "Size" => cur_size = v.parse().unwrap_or(0),
                "Packed Size" => cur_packed = v.parse().unwrap_or(0),
                "Modified" => {
                    let clean = v.split('.').next().unwrap_or(v);
                    cur_modified = NaiveDateTime::parse_from_str(clean, "%Y-%m-%d %H:%M:%S")
                        .ok()
                        .map(|ndt| DateTime::from_naive_utc_and_offset(ndt, Utc));
                }
                "CRC" => cur_crc = u32::from_str_radix(v, 16).ok(),
                "Encrypted" => cur_encrypted = v == "+",
                "Method" => cur_method = v.to_string(),
                _ => {}
            }
        }
    }

    flush(
        &mut entries,
        &mut cur_path,
        &mut cur_is_dir,
        &mut cur_size,
        &mut cur_packed,
        &mut cur_modified,
        &mut cur_crc,
        &mut cur_encrypted,
        &mut cur_method,
    );

    entries
}

fn classify_7z_error(stderr: &str, stdout: &str) -> ArchiveError {
    let combined = format!("{stderr}\n{stdout}").to_ascii_lowercase();
    if combined.contains("wrong password") {
        return ArchiveError::WrongPassword;
    }
    if combined.contains("can not open encrypted archive")
        || combined.contains("enter password")
    {
        return ArchiveError::PasswordRequired;
    }
    if combined.contains("data error")
        || combined.contains("crc failed")
        || combined.contains("headers error")
        || combined.contains("unexpected end of archive")
        || combined.contains("cannot open the file as archive")
    {
        return ArchiveError::CorruptArchive(stderr.trim().to_string());
    }
    ArchiveError::Other(if !stderr.trim().is_empty() {
        stderr.trim().to_string()
    } else {
        "7-Zip command failed".into()
    })
}

fn locate_7z_binary() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("FLUXZIP_7Z_BIN") {
        let p = PathBuf::from(env_path);
        if p.exists() {
            return Some(p);
        }
    }

    // Check next to current executable (for bundled Tauri sidecar)
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in [
            "7zz",
            "7zz.exe",
            "7z",
            "7z.exe",
            "7zz-x86_64-unknown-linux-gnu",
            "7zz-x86_64-pc-windows-msvc.exe",
        ] {
            let candidate = dir.join(name);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }

    // Fall back to system PATH
    for name in ["7zz", "7z", "7za"] {
        if let Ok(out) = new_command(name).arg("--help").stdout(Stdio::null()).stderr(Stdio::null()).status()
            && out.success()
        {
            return Some(PathBuf::from(name));
        }
    }
    None
}

fn compute_input_bytes(inputs: &[PathBuf]) -> u64 {
    let mut sum = 0u64;
    for inp in inputs {
        if inp.is_file() {
            sum += fs::metadata(inp).map(|m| m.len()).unwrap_or(0);
        } else if inp.is_dir() {
            for e in walkdir::WalkDir::new(inp).into_iter().flatten() {
                if e.file_type().is_file() {
                    sum += e.metadata().map(|m| m.len()).unwrap_or(0);
                }
            }
        }
    }
    sum
}

fn collect_output_paths(base: &Path, split: bool) -> (Vec<PathBuf>, u64) {
    if !split {
        let sz = fs::metadata(base).map(|m| m.len()).unwrap_or(0);
        return (vec![base.to_path_buf()], sz);
    }
    let mut paths = Vec::new();
    let mut total = 0u64;
    for i in 1..=999 {
        let p = PathBuf::from(format!("{}.{:03}", base.display(), i));
        if p.exists() {
            total += fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            paths.push(p);
        } else {
            break;
        }
    }
    (paths, total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn native_tar_zst_roundtrip() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("rapport_åäö.txt");
        let text = "Snabb lokal backup med Zstandard i Rust! ".repeat(2000);
        fs::write(&src, text.as_bytes()).unwrap();

        let archive = dir.path().join("backup.tar.zst");
        let engine = SevenZipEngine::new();
        let settings = CompressionSettings {
            format: ArchiveFormat::TarZst,
            level: 3,
            ..Default::default()
        };

        let summary = engine
            .compress(&[src], &archive, &settings, &CancelToken::new(), None)
            .unwrap();
        assert_eq!(summary.engine, "fluxzip-zstd");

        let listing = engine.list(&archive, None).unwrap();
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].path, "rapport_åäö.txt");

        engine.test(&archive, None, 0, &CancelToken::new(), None).unwrap();

        let out_dir = dir.path().join("out");
        engine
            .extract(
                &archive,
                &ExtractOptions {
                    output_dir: out_dir.clone(),
                    include: vec![],
                    threads: 0,
                    password: None,
                    overwrite: OverwritePolicy::Error,
                },
                &CancelToken::new(),
                None,
            )
            .unwrap();

        assert_eq!(fs::read_to_string(out_dir.join("rapport_åäö.txt")).unwrap(), text);
    }

    #[test]
    fn tar_zst_unsupported_options_do_not_create_output() {
        let engine = SevenZipEngine::new();
        let dir = tempdir().unwrap();
        let source = dir.path().join("source.txt");
        fs::write(&source, b"synthetic content").unwrap();
        for (name, password, encrypt_headers, volume_size) in [
            ("password", Some("fixture-password".to_owned()), false, None),
            ("empty-password", Some(String::new()), false, None),
            ("blank-password", Some("  ".to_owned()), false, None),
            ("headers", None, true, None),
            ("split", None, false, Some(100 * 1024 * 1024)),
        ] {
            let dest = dir.path().join(name).join("invalid.tar.zst");
            let settings = CompressionSettings { format: ArchiveFormat::TarZst,
                password, encrypt_headers, volume_size, ..Default::default() };
            assert!(matches!(engine.compress(std::slice::from_ref(&source), &dest, &settings, &CancelToken::new(), None), Err(ArchiveError::Unsupported(_))));
            assert!(!dest.parent().unwrap().exists());
            assert_eq!(fs::read(&source).unwrap(), b"synthetic content");
        }
    }

    #[test]
    fn rejected_sevenzip_options_do_not_replace_output() {
        let engine=SevenZipEngine::new();
        let dir=tempdir().unwrap();let source=dir.path().join("source.txt");
        fs::write(&source,b"source").unwrap();
        for (i,(format,password,encrypt_headers,volume_size)) in [
            (ArchiveFormat::SevenZip,Some(String::new()),false,None),
            (ArchiveFormat::SevenZip,None,true,None),
            (ArchiveFormat::TarGz,Some("synthetic".into()),false,None),
            (ArchiveFormat::TarGz,None,false,Some(100*1024*1024)),
            (ArchiveFormat::Rar,None,false,None),
            (ArchiveFormat::Iso,None,false,None),
        ].into_iter().enumerate() {
            let dest=dir.path().join(format!("{i}{}",format.default_extension()));
            fs::write(&dest,b"existing sentinel").unwrap();
            let settings=CompressionSettings{format,password,encrypt_headers,volume_size,overwrite:OverwritePolicy::Overwrite,..Default::default()};
            let result=engine.compress(std::slice::from_ref(&source),&dest,&settings,&CancelToken::new(),None);
            assert!(matches!(result,Err(ArchiveError::Unsupported(_)|ArchiveError::PasswordRequired)), "{i}: {result:?}");
            assert_eq!(fs::read(&dest).unwrap(),b"existing sentinel");
        }
        assert_eq!(fs::read(&source).unwrap(),b"source");
    }

    #[test]
    fn sevenzip_7z_roundtrip_with_encryption() {
        let engine = SevenZipEngine::new();
        if engine.binary_path().is_none() {
            return; // skip if 7z not installed
        }

        let dir = tempdir().unwrap();
        let src = dir.path().join("data.txt");
        let content = "7-Zip LZMA2 multi-threaded test payload! ".repeat(4000);
        fs::write(&src, content.as_bytes()).unwrap();

        let archive = dir.path().join("pack.7z");
        let settings = CompressionSettings {
            format: ArchiveFormat::SevenZip,
            level: 5,
            password: Some("Secret7z!".into()),
            encrypt_headers: true,
            ..Default::default()
        };

        engine
            .compress(&[src], &archive, &settings, &CancelToken::new(), None)
            .unwrap();

        // Wrong password must fail
        let bad = engine.test(&archive, Some("Wrong"), 0, &CancelToken::new(), None);
        assert!(matches!(bad, Err(ArchiveError::WrongPassword)));

        // Right password lists & extracts cleanly
        let listing = engine.list(&archive, Some("Secret7z!")).unwrap();
        assert_eq!(listing.entries.len(), 1);
        assert!(listing.encrypted);

        let out_dir = dir.path().join("out");
        engine
            .extract(
                &archive,
                &ExtractOptions {
                    output_dir: out_dir.clone(),
                    include: vec![],
                    threads: 0,
                    password: Some("Secret7z!".into()),
                    overwrite: OverwritePolicy::Overwrite,
                },
                &CancelToken::new(),
                None,
            )
            .unwrap();
        assert_eq!(fs::read_to_string(out_dir.join("data.txt")).unwrap(), content);
    }

    #[test]
    fn native_7z_roundtrip_with_encryption() {
        let engine = SevenZipEngine { binary: None };
        let dir = tempdir().unwrap();
        let folder = dir.path().join("mapp_åäö");
        fs::create_dir_all(&folder).unwrap();
        let src = folder.join("rapport.txt");
        let content = "Pure-Rust 7z LZMA2 + AES-256 roundtrip for Android! ".repeat(2000);
        fs::write(&src, content.as_bytes()).unwrap();

        let archive = dir.path().join("mobile.7z");
        let settings = CompressionSettings {
            format: ArchiveFormat::SevenZip,
            level: 3,
            password: Some("Mobile7z!".into()),
            encrypt_headers: true,
            ..Default::default()
        };

        let summary = engine
            .compress(&[folder], &archive, &settings, &CancelToken::new(), None)
            .unwrap();
        assert_eq!(summary.engine, "fluxzip-7z-native");

        let no_pw = engine.list(&archive, None);
        assert!(matches!(no_pw, Err(ArchiveError::PasswordRequired) | Err(ArchiveError::WrongPassword)));

        let bad = engine.test(&archive, Some("WrongPw"), 0, &CancelToken::new(), None);
        assert!(matches!(bad, Err(ArchiveError::WrongPassword)));

        let listing = engine.list(&archive, Some("Mobile7z!")).unwrap();
        assert!(listing.encrypted);
        assert_eq!(listing.engine, "fluxzip-7z-native");
        assert!(listing.entries.iter().any(|e| e.path == "mapp_åäö/rapport.txt"));

        let test_ok = engine
            .test(&archive, Some("Mobile7z!"), 0, &CancelToken::new(), None)
            .unwrap();
        assert_eq!(test_ok.engine, "fluxzip-7z-native");

        let out_dir = dir.path().join("out");
        engine
            .extract(
                &archive,
                &ExtractOptions {
                    output_dir: out_dir.clone(),
                    include: vec![],
                    threads: 0,
                    password: Some("Mobile7z!".into()),
                    overwrite: OverwritePolicy::Overwrite,
                },
                &CancelToken::new(),
                None,
            )
            .unwrap();
        assert_eq!(
            fs::read_to_string(out_dir.join("mapp_åäö/rapport.txt")).unwrap(),
            content
        );
    }

    #[test]
    fn native_7z_plain_roundtrip_and_include_filter() {
        let engine = SevenZipEngine { binary: None };
        let dir = tempdir().unwrap();
        let a = dir.path().join("alpha.txt");
        let b = dir.path().join("beta.txt");
        fs::write(&a, b"Alpha payload for FluxZip Android").unwrap();
        fs::write(&b, b"Beta payload for FluxZip Android").unwrap();

        let archive = dir.path().join("plain.7z");
        let settings = CompressionSettings {
            format: ArchiveFormat::SevenZip,
            level: 1,
            threads: 1,
            ..Default::default()
        };

        engine
            .compress(&[a, b], &archive, &settings, &CancelToken::new(), None)
            .unwrap();

        let out_dir = dir.path().join("out");
        engine
            .extract(
                &archive,
                &ExtractOptions {
                    output_dir: out_dir.clone(),
                    include: vec!["beta.txt".into()],
                    threads: 1,
                    password: None,
                    overwrite: OverwritePolicy::Error,
                },
                &CancelToken::new(),
                None,
            )
            .unwrap();

        assert!(!out_dir.join("alpha.txt").exists());
        assert_eq!(
            fs::read_to_string(out_dir.join("beta.txt")).unwrap(),
            "Beta payload for FluxZip Android"
        );
    }
}
