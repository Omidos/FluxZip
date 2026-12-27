// Android document providers expose streams, while the archive engines need seekable files.
use super::*;
use fluxzip_core::{ArchiveError, Result};
use tauri::Manager;
use tauri_plugin_android_fs::{AndroidFsExt, FsUri};
use tempfile::TempDir;

fn provider(e: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::Other(e.to_string())
}

fn workdir(app: &AppHandle) -> Result<TempDir> {
    let root = app
        .path()
        .app_cache_dir()
        .map_err(provider)?
        .join("archive-jobs");
    fs::create_dir_all(&root)?;
    Ok(tempfile::tempdir_in(root)?)
}

pub fn clean(app: &AppHandle) {
    if let Ok(cache) = app.path().app_cache_dir() {
        let _ = fs::remove_dir_all(cache.join("archive-jobs"));
    }
}

fn leaf(name: &str) -> Result<&str> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(ArchiveError::InvalidInput(name.into()));
    }
    Ok(name)
}

fn import(app: &AppHandle, uri: &FsUri, path: &Path, dir: bool, depth: usize) -> Result<()> {
    let api = app.android_fs();
    if depth > 128 {
        return Err(ArchiveError::InvalidInput(
            "Folder nesting exceeds 128".into(),
        ));
    }
    if dir {
        fs::create_dir(path)?;
        for entry in api.read_dir(uri).map_err(provider)? {
            let child = path.join(leaf(entry.name())?);
            import(app, entry.uri(), &child, entry.is_dir(), depth + 1)?;
        }
    } else {
        let mut input = api.open_file_readable(uri).map_err(provider)?;
        let mut output = fs::File::create_new(path)?;
        std::io::copy(&mut input, &mut output)?;
    }
    Ok(())
}

pub fn pick(app: &AppHandle, kind: &str) -> Result<Vec<String>> {
    let api = app.android_fs();
    let picker = api.picker();
    let items = match kind {
        "folder" => picker
            .pick_dir(None, true)
            .map_err(provider)?
            .into_iter()
            .collect(),
        "archive" => picker
            .pick_file(None, &["*/*"], true)
            .map_err(provider)?
            .into_iter()
            .collect(),
        _ => picker.pick_files(None, &["*/*"], true).map_err(provider)?,
    };
    if items.is_empty() {
        return Ok(vec![]);
    }
    let job = workdir(app)?;
    let mut paths = Vec::new();
    for uri in items {
        let name = api.get_name(&uri).map_err(provider)?;
        let path = job.path().join(leaf(&name)?);
        import(app, &uri, &path, kind == "folder", 0)?;
        paths.push(path.to_string_lossy().into_owned());
    }
    // Inputs remain available for listing, testing and repeat extraction until next launch.
    let _ = job.keep();
    Ok(paths)
}

fn export(app: &AppHandle, path: &Path, uri: &FsUri, token: &CancelToken) -> Result<()> {
    use std::io::{Read, Write};
    let api = app.android_fs();
    let mut src = fs::File::open(path)?;
    let mut dst = api.open_file_writable(uri).map_err(provider)?;
    let mut buf = vec![0; 256 * 1024];
    loop {
        if token.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        let count = src.read(&mut buf)?;
        if count == 0 {
            break;
        }
        dst.write_all(&buf[..count])?;
    }
    dst.flush()?;
    Ok(())
}

pub fn compress(
    app: &AppHandle,
    router: &FluxZipRouter,
    inputs: &[PathBuf],
    name: &str,
    settings: &CompressionSettings,
    token: &CancelToken,
    cb: fluxzip_core::ProgressCallback<'_>,
) -> Result<OperationSummary> {
    let job = workdir(app)?;
    let output = job.path().join(leaf(name)?);
    let mut summary = router.compress(inputs, &output, settings, token, Some(cb))?;
    let api = app.android_fs();
    let uri = api
        .picker()
        .save_file(None, name, None, true)
        .map_err(provider)?
        .ok_or(ArchiveError::Cancelled)?;
    if let Err(e) = export(app, &output, &uri, token) {
        let _ = api.remove_file(&uri);
        return Err(e);
    }
    summary.output_paths = vec![output];
    let _ = job.keep();
    Ok(summary)
}

pub fn extract(
    app: &AppHandle,
    router: &FluxZipRouter,
    archive: &Path,
    mut options: ExtractOptions,
    token: &CancelToken,
    cb: fluxzip_core::ProgressCallback<'_>,
) -> Result<OperationSummary> {
    let api = app.android_fs();
    let dest = api
        .picker()
        .pick_dir(None, true)
        .map_err(provider)?
        .ok_or(ArchiveError::Cancelled)?;
    let job = workdir(app)?;
    options.output_dir = job.path().to_owned();
    let mut summary = router.extract(archive, &options, token, Some(cb))?;
    let name = archive
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("FluxZip");
    let folder = api.create_new_dir(&dest, leaf(name)?).map_err(provider)?;
    for item in WalkDir::new(job.path()).min_depth(1) {
        let item = item.map_err(provider)?;
        if token.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        let relative = item.path().strip_prefix(job.path()).map_err(provider)?;
        if item.file_type().is_dir() {
            api.create_dir_all(&folder, relative).map_err(provider)?;
        } else if item.file_type().is_file() {
            let uri = api
                .create_new_file(&folder, relative, None)
                .map_err(provider)?;
            if let Err(e) = export(app, item.path(), &uri, token) {
                let _ = api.remove_file(&uri);
                return Err(e);
            }
        } else {
            return Err(ArchiveError::Unsupported("Links".into()));
        }
    }
    summary.output_paths = vec![PathBuf::from(
        api.get_name(&folder).unwrap_or_else(|_| name.into()),
    )];
    Ok(summary)
}
