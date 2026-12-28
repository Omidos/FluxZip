//! Private, same-volume staging prevents failed or cancelled operations from
//! touching existing files, and avoids transferring archive-provided links.
use fluxzip_core::{
    ArchiveError, ArchiveListing, CancelToken, CompressionSettings, ExtractOptions,
    OperationSummary, OverwritePolicy, Result,
    safety::{check_archive_size, safe_archive_path},
};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

fn check_cancel(cancel: &CancelToken) -> Result<()> {
    if cancel.is_cancelled() {
        Err(ArchiveError::Cancelled)
    } else {
        Ok(())
    }
}
fn walk_error(e: walkdir::Error) -> ArchiveError {
    ArchiveError::Other(e.to_string())
}
fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
fn invalid_path(path: &Path) -> ArchiveError {
    ArchiveError::InvalidInput(format!(
        "Unsafe symbolic link or special file: {}",
        path.display()
    ))
}
fn ordinary(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.file_type().is_symlink() && (meta.is_file() || meta.is_dir())
}
fn existing(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) if ordinary(&m) => Ok(Some(m)),
        Ok(_) => Err(invalid_path(path)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn validate_path(root: &Path, rel: &Path, is_dir: bool, overwrite: OverwritePolicy) -> Result<()> {
    let mut path = root.to_path_buf();
    let mut parts = rel.components().peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if let Some(meta) = existing(&path)? {
            if parts.peek().is_some() || is_dir {
                if !meta.is_dir() {
                    return Err(ArchiveError::AlreadyExists(path.display().to_string()));
                }
            } else if !meta.is_file() || overwrite == OverwritePolicy::Error {
                return Err(ArchiveError::AlreadyExists(path.display().to_string()));
            }
        }
    }
    Ok(())
}
fn destination_root(path: &Path) -> Result<PathBuf> {
    existing(path)?;
    fs::create_dir_all(path)?;
    Ok(fs::canonicalize(path)?)
}

/// Move within the same filesystem without silently clobbering. On filesystems
/// that lack hard links (e.g. Android emulated storage), use create_new + copy.
fn publish(src: &Path, dst: &Path, overwrite: OverwritePolicy) -> Result<bool> {
    if existing(dst)?.is_some() {
        match overwrite {
            OverwritePolicy::Error => {
                return Err(ArchiveError::AlreadyExists(dst.display().to_string()));
            }
            OverwritePolicy::Skip => return Ok(false),
            OverwritePolicy::Overwrite => {
                fs::rename(src, dst)?;
                return Ok(true);
            }
        }
    }
    match fs::hard_link(src, dst) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            Err(ArchiveError::AlreadyExists(dst.display().to_string()))
        }
        Err(_) => {
            let mut input = fs::File::open(src)?;
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dst)
                .map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists {
                    ArchiveError::AlreadyExists(dst.display().to_string())
                } else { e.into() })?;
            let result = io::copy(&mut input, &mut out).and_then(|_| out.sync_all());
            drop(out);
            if let Err(e) = result {
                let _ = fs::remove_file(dst);
                return Err(e.into());
            }
            Ok(true)
        }
    }
}

pub(crate) fn compress(
    inputs: &[PathBuf],
    output: &Path,
    settings: &CompressionSettings,
    cancel: &CancelToken,
    engine: impl FnOnce(&Path, &CompressionSettings) -> Result<OperationSummary>,
) -> Result<OperationSummary> {
    check_cancel(cancel)?;
    if inputs.is_empty() {
        return Err(ArchiveError::InvalidInput(
            "No input files specified".into(),
        ));
    }
    let root = destination_root(parent(output))?;
    let name = output
        .file_name()
        .ok_or_else(|| ArchiveError::InvalidInput("Choose an archive filename".into()))?;
    let final_path = root.join(name);
    if settings.volume_size.is_none() {
        let policy = if settings.overwrite == OverwritePolicy::Skip {
            OverwritePolicy::Error
        } else {
            settings.overwrite
        };
        validate_path(&root, Path::new(name), false, policy)?;
    }
    let mut files_count = 0u64;
    let mut directories_count = 0u64;
    // Never archive an existing output or place a staging tree inside its inputs.
    for input in inputs {
        let meta = fs::symlink_metadata(input)?;
        if !ordinary(&meta) {
            return Err(invalid_path(input));
        }
        let canonical = fs::canonicalize(input)?;
        if settings.excludes_input(input) || final_path == canonical || (meta.is_dir() && final_path.starts_with(&canonical)) {
            return Err(ArchiveError::InvalidInput(
                "Choose an archive destination outside the selected input files/folders".into(),
            ));
        }
        for entry in WalkDir::new(input) {
            check_cancel(cancel)?;
            let e = entry.map_err(walk_error)?;
            if !ordinary(&fs::symlink_metadata(e.path())?) {
                return Err(invalid_path(e.path()));
            }
            if settings.excludes_input(e.path()) { continue; }
            if e.file_type().is_file() {
                files_count = files_count.saturating_add(1);
            } else if e.file_type().is_dir() {
                directories_count = directories_count.saturating_add(1);
            }
        }
    }
    let stage = tempfile::Builder::new()
        .prefix(".fluxzip-")
        .tempdir_in(&root)?;
    let mut config = settings.clone();
    config.overwrite = OverwritePolicy::Error;
    let mut summary = engine(&stage.path().join(name), &config)?;
    check_cancel(cancel)?;
    let mut files = Vec::new();
    for p in &summary.output_paths {
        let file_name = p
            .strip_prefix(stage.path())
            .ok()
            .and_then(|p| {
                if p.components().count() == 1 {
                    p.file_name()
                } else {
                    None
                }
            })
            .ok_or_else(|| ArchiveError::Other("Unexpected archive engine output".into()))?;
        if !existing(p)?.is_some_and(|m| m.is_file()) {
            return Err(invalid_path(p));
        }
        let dst = root.join(file_name);
        let policy = if settings.overwrite == OverwritePolicy::Skip {
            OverwritePolicy::Error
        } else {
            settings.overwrite
        };
        validate_path(&root, Path::new(file_name), false, policy)?;
        files.push((p.clone(), dst, policy));
    }
    let mut final_paths = Vec::new();
    for (src, dst, policy) in files {
        if publish(&src, &dst, policy)? {
            final_paths.push(dst);
        }
    }
    summary.output_paths = final_paths;
    summary.files_count = files_count;
    summary.directories_count = Some(directories_count);
    summary.destination_dir = Some(root);
    Ok(summary)
}

pub(crate) fn extract(
    listing: &ArchiveListing,
    options: &ExtractOptions,
    cancel: &CancelToken,
    engine: impl FnOnce(&ExtractOptions) -> Result<OperationSummary>,
) -> Result<OperationSummary> {
    check_cancel(cancel)?;
    let root = destination_root(&options.output_dir)?;
    let mut seen = HashSet::new();
    let mut total = 0u64;
    if listing.entries.len() > 1_000_000 {
        return Err(ArchiveError::InvalidInput(
            "Archive contains too many entries".into(),
        ));
    }
    for entry in &listing.entries {
        let rel = safe_archive_path(&entry.path)?;
        if rel.as_os_str().is_empty() {
            if entry.is_dir {
                continue;
            } else {
                return Err(ArchiveError::CorruptArchive("Empty archive path".into()));
            }
        }
        if !options.include.is_empty()
            && !options.include.iter().any(|inc| {
                let inc = inc.trim_end_matches('/');
                entry.path == inc || entry.path.starts_with(&format!("{inc}/"))
            })
        {
            continue;
        }
        if !seen.insert(rel.clone()) {
            return Err(ArchiveError::CorruptArchive(format!(
                "Duplicate archive path: {}",
                entry.path
            )));
        }
        validate_path(&root, &rel, entry.is_dir, options.overwrite)?;
        if !entry.is_dir {
            total = total
                .checked_add(entry.uncompressed_size)
                .ok_or_else(|| ArchiveError::CorruptArchive("Archive size overflow".into()))?;
        }
    }
    check_archive_size(
        total,
        fs::metadata(&listing.path)?
            .len()
            .max(listing.total_compressed),
    )?;
    let free = fs2::available_space(&root)?;
    if total > free {
        return Err(ArchiveError::InvalidInput(format!(
            "Not enough free space: need {total} bytes, available {free}"
        )));
    }
    let stage = tempfile::Builder::new()
        .prefix(".fluxzip-")
        .tempdir_in(&root)?;
    let staged = ExtractOptions {
        output_dir: stage.path().to_path_buf(),
        overwrite: OverwritePolicy::Error,
        ..options.clone()
    };
    let mut summary = engine(&staged)?;
    check_cancel(cancel)?;
    let mut items = Vec::new();
    let mut actual = 0u64;
    for entry in WalkDir::new(stage.path()).min_depth(1) {
        let e = entry.map_err(walk_error)?;
        let meta = fs::symlink_metadata(e.path())?;
        if !ordinary(&meta) {
            return Err(invalid_path(e.path()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.is_file() && meta.nlink() != 1 {
                return Err(invalid_path(e.path()));
            }
        }
        let rel = e.path().strip_prefix(stage.path()).expect("entry in stage");
        safe_archive_path(&rel.to_string_lossy())?;
        validate_path(&root, rel, meta.is_dir(), options.overwrite)?;
        if meta.is_file() {
            actual = actual
                .checked_add(meta.len())
                .ok_or_else(|| ArchiveError::CorruptArchive("Archive size overflow".into()))?;
        }
        items.push((
            e.path().to_path_buf(),
            rel.to_path_buf(),
            meta.is_dir(),
            meta.len(),
        ));
    }
    if actual > total {
        return Err(ArchiveError::CorruptArchive(
            "Archive wrote more data than declared".into(),
        ));
    }
    check_cancel(cancel)?;
    let mut final_paths = Vec::new();
    let mut size = 0u64;
    let mut directories_count = 0u64;
    for (src, rel, is_dir, bytes) in items {
        validate_path(&root, &rel, is_dir, options.overwrite)?;
        let dst = root.join(rel);
        if is_dir {
            fs::create_dir_all(&dst)?;
            directories_count += 1;
        } else if publish(&src, &dst, options.overwrite)? {
            final_paths.push(dst);
            size += bytes;
        }
    }
    summary.files_count = final_paths.len() as u64;
    summary.directories_count = Some(directories_count);
    summary.destination_dir = Some(root);
    summary.output_bytes = size;
    summary.ratio_percent = if size == 0 {
        100.0
    } else {
        summary.input_bytes as f64 / size as f64 * 100.0
    };
    summary.output_paths = final_paths;
    Ok(summary)
}

pub(crate) fn clear_stage(path: &Path) -> Result<()> {
    for entry in fs::read_dir(path)? {
        let e = entry?;
        if e.file_type()?.is_dir() {
            fs::remove_dir_all(e.path())?;
        } else {
            fs::remove_file(e.path())?;
        }
    }
    Ok(())
}
