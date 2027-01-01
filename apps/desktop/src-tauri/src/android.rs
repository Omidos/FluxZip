// Android document providers expose streams, while the archive engines need seekable files.
use super::*;
use fluxzip_core::{ArchiveError, Result};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, Runtime};
use tauri_plugin_android_fs::{AndroidFsExt, FsUri};
use tempfile::TempDir;

fn provider(e: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::Other(e.to_string())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StorageStatus {
    granted: bool,
    roots: Vec<PathBuf>,
    downloads: Option<PathBuf>,
    documents: Option<PathBuf>,
    pictures: Option<PathBuf>,
}

struct StorageAccess<R: Runtime>(PluginHandle<R>);

pub fn storage_plugin<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("fluxzip-storage")
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("com.omidos.fluxzip", "StorageAccessPlugin")?;
            app.manage(StorageAccess(handle));
            Ok(())
        })
        .build()
}

fn storage_status(app: &AppHandle) -> Result<StorageStatus> {
    app.state::<StorageAccess<tauri::Wry>>()
        .0
        .run_mobile_plugin("storageStatus", ())
        .map_err(provider)
}

pub fn has_storage_access(app: &AppHandle) -> Result<bool> {
    Ok(storage_status(app)?.granted)
}

pub fn request_storage_access(app: &AppHandle) -> Result<()> {
    app.state::<StorageAccess<tauri::Wry>>()
        .0
        .run_mobile_plugin::<serde_json::Value>("manageStorage", ())
        .map(|_| ())
        .map_err(provider)
}

pub fn theme_palette(app: &AppHandle) -> Result<serde_json::Value> {
    app.state::<StorageAccess<tauri::Wry>>()
        .0.run_mobile_plugin("themePalette", ()).map_err(provider)
}

fn allowed_path(status: &StorageStatus, path: &Path) -> Result<PathBuf> {
    if !status.granted {
        return Err(ArchiveError::InvalidInput("File access denied. Use Android's file picker or allow access to all files in Settings.".into()));
    }
    let path = path.canonicalize()?;
    if status.roots.iter().any(|root| {
        let Ok(root) = root.canonicalize() else {
            return false;
        };
        path.strip_prefix(&root)
            .ok()
            .is_some_and(|rel| !rel.starts_with("Android/data") && !rel.starts_with("Android/obb"))
    }) {
        Ok(path)
    } else {
        Err(ArchiveError::InvalidInput(
            "This location is not available in shared storage.".into(),
        ))
    }
}

fn direct_dir(status: &StorageStatus, location: &str) -> Result<Option<PathBuf>> {
    if !status.granted {
        return Ok(None);
    }
    let dir = match location {
        "downloads" => status.downloads.as_ref(),
        "documents" => status.documents.as_ref(),
        "pictures" => status.pictures.as_ref(),
        loc if Path::new(loc).is_absolute() => {
            let path = allowed_path(status, Path::new(loc))?;
            if !path.is_dir() {
                return Err(ArchiveError::InvalidInput("Choose a folder".into()));
            }
            return Ok(Some(path));
        }
        _ => return Ok(None),
    };
    dir.map(|path| {
        // The system-defined shared folder might not exist on a fresh device.
        // Check the existing parent against the granted volumes before creating it.
        if !path.exists() {
            let parent = path
                .parent()
                .ok_or_else(|| ArchiveError::InvalidInput("Invalid storage directory".into()))?;
            allowed_path(status, parent)?;
            fs::create_dir(path)?;
        }
        let path = allowed_path(status, path)?;
        if !path.is_dir() {
            return Err(ArchiveError::InvalidInput(
                "Choose an existing folder".into(),
            ));
        }
        Ok(path)
    })
    .transpose()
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
    if let Ok(mut tree) = TREE.lock() {
        tree.clear();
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
    if let Some(selection) = kind.strip_prefix("tree:") {
        return stage_selection(app, selection);
    }
    let api = app.android_fs();
    let picker = api.picker();
    if kind == "destination" {
        return picker
            .pick_dir(None, true)
            .map_err(provider)?
            .map(|uri| remember_tree(app, uri).map(|p| vec![p.to_string_lossy().into_owned()]))
            .unwrap_or_else(|| Ok(Vec::new()));
    }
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
    let status = storage_status(app)?;
    for uri in items {
        let name = api.get_name(&uri).map_err(provider)?;
        if let Some(path) = uri.to_path().and_then(|p| allowed_path(&status, &p).ok()) {
            paths.push(path.to_string_lossy().into_owned());
            continue;
        }
        let slot = job.path().join(paths.len().to_string());
        fs::create_dir(&slot)?;
        let path = slot.join(leaf(&name)?);
        import(app, &uri, &path, kind == "folder", 0)?;
        paths.push(path.to_string_lossy().into_owned());
    }
    // Inputs remain available for listing, testing and repeat extraction until the workflow is reset.
    if paths.iter().any(|p| Path::new(p).starts_with(job.path())) {
        let _ = job.keep();
    }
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

pub fn check_destination(app: &AppHandle, name: &str, downloads: bool, destination: Option<&str>) -> Result<archive_files::Collision> {
    archive_files::leaf(name)?;
    let status = storage_status(app)?;
    let location = destination.unwrap_or(if downloads { "downloads" } else { "picker" });
    if let Some(dir) = direct_dir(&status, location)? {
        return archive_files::check(&dir.join(name), name);
    }
    if location.starts_with("tree/") {
        let (root, is_dir) = lookup(Path::new(location))?;
        if !is_dir { return Err(ArchiveError::InvalidInput("Choose a destination folder".into())); }
        let names: Vec<String> = app.android_fs().read_dir(&root).map_err(provider)?.into_iter().map(|e| e.name().to_owned()).collect();
        let occupied = |n: &str| names.iter().any(|entry| entry.to_lowercase() == n.to_lowercase());
        return Ok(archive_files::Collision { exists: occupied(name), suggested_output: archive_files::unique_name(name, |n| Ok(occupied(n)))?, can_replace: false, checkable: true });
    }
    Ok(archive_files::Collision::unknown(name))
}

fn checked_tree_file(app: &AppHandle, path: &Path) -> Result<(FsUri, FsUri)> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    archive_files::archive_name(name)?;
    let (uri, is_dir) = lookup(path)?;
    if is_dir { return Err(ArchiveError::InvalidInput("Choose an archive file".into())); }
    let (parent, parent_is_dir) = lookup(path.parent().ok_or_else(|| ArchiveError::InvalidInput("Choose a folder again".into()))?)?;
    if !parent_is_dir { return Err(ArchiveError::InvalidInput("Choose a folder again".into())); }
    let children = app.android_fs().read_dir(&parent).map_err(provider)?;
    if !children.into_iter().any(|entry| !entry.is_dir() && entry.name() == name && entry.uri() == &uri) {
        return Err(ArchiveError::InvalidInput("Archive changed; refresh the folder".into()));
    }
    Ok((uri, parent))
}

pub fn rename_archive(app: &AppHandle, path: &Path, name: &str) -> Result<PathBuf> {
    if path.starts_with("tree") {
        archive_files::archive_name(name)?;
        let (uri, parent_uri) = checked_tree_file(app, path)?;
        let new_path = path.with_file_name(name);
        if new_path == path { return Ok(new_path); }
        if fluxzip_core::detect_format_from_path(path) != fluxzip_core::detect_format_from_path(&new_path) {
            return Err(ArchiveError::InvalidInput("Keep the archive format when renaming".into()));
        }
        let api = app.android_fs();
        if api.read_dir(&parent_uri).map_err(provider)?.into_iter().any(|entry| entry.name().to_lowercase() == name.to_lowercase()) {
            return Err(ArchiveError::AlreadyExists(new_path.display().to_string()));
        }
        // Android FS guarantees provider rename never overwrites an existing entry.
        let renamed = api.rename(&uri, name).map_err(provider)?;
        let actual = api.get_name(&renamed).map_err(provider)?;
        let new_path = path.with_file_name(archive_files::leaf(&actual)?);
        let mut tree = TREE.lock().map_err(provider)?;
        tree.remove(path);
        tree.insert(new_path.clone(), (renamed, false));
        return Ok(new_path);
    }
    archive_files::archive_file(path)?;
    let safe = allowed_path(&storage_status(app)?, path)?;
    archive_files::rename(&safe, name)
}

pub fn delete_archive(app: &AppHandle, path: &Path) -> Result<()> {
    if path.starts_with("tree") {
        let (uri, _) = checked_tree_file(app, path)?;
        app.android_fs().remove_file(&uri).map_err(provider)?;
        TREE.lock().map_err(provider)?.remove(path);
        return Ok(());
    }
    archive_files::archive_file(path)?;
    let safe = allowed_path(&storage_status(app)?, path)?;
    archive_files::delete(&safe)
}

pub fn compress(
    app: &AppHandle,
    router: &FluxZipRouter,
    inputs: &[PathBuf],
    name: &str,
    downloads: bool,
    destination: Option<&str>,
    keep_both: bool,
    settings: &CompressionSettings,
    token: &CancelToken,
    cb: fluxzip_core::ProgressCallback<'_>,
) -> Result<OperationSummary> {
    if settings.volume_size.is_some() {
        return Err(ArchiveError::Unsupported(
            "Split archives are not supported on Android".into(),
        ));
    }
    let name = archive_files::leaf(name)?;
    let check = check_destination(app, name, downloads, destination)?;
    let name = if keep_both { check.suggested_output.as_str() } else { name };
    if check.exists && !keep_both && (!matches!(settings.overwrite, OverwritePolicy::Overwrite) || !check.can_replace) {
        return Err(ArchiveError::AlreadyExists(name.into()));
    }
    if matches!(settings.overwrite, OverwritePolicy::Overwrite) && !check.can_replace && !check.checkable {
        return Err(ArchiveError::InvalidInput("Choose a destination with full file access to replace an archive".into()));
    }
    let status = storage_status(app)?;
    let location = destination.unwrap_or(if downloads { "downloads" } else { "picker" });
    let direct = direct_dir(&status, location)?;
    let mut staged_settings = settings.clone();
    if let Some(dir) = &direct {
        let final_path = dir.join(name);
        let (inside_selected_folder, config) = archive_files::inside_folder_settings(inputs, &final_path, settings)?;
        staged_settings = config;
        if !inside_selected_folder {
            let temp = tempfile::tempdir_in(dir)?;
            let output = temp.path().join(name);
            let mut summary = router.compress(inputs, &output, settings, token, Some(cb))?;
            if token.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            publish_archive(&output, &final_path, &staged_settings, token)?;
            summary.destination_dir = Some(dir.clone());
            summary.output_paths = vec![final_path];
            return Ok(summary);
        }
    }
    if direct.is_none()
        && !location.starts_with("tree/")
        && location != "downloads"
        && location != "picker"
    {
        return Err(ArchiveError::InvalidInput(
            "Select a destination again".into(),
        ));
    }
    let job = workdir(app)?;
    let output = job.path().join(name);
    let mut summary = router.compress(inputs, &output, &staged_settings, token, Some(cb))?;
    let api = app.android_fs();
    let result_path = if let Some(dir) = direct {
        let dest = dir.join(name);
        publish_archive(&output, &dest, &staged_settings, token)?;
        dest
    } else if location == "downloads" && api.api_level().map_err(provider)? >= 29 {
        let uri = download(app, &output, Path::new(name), token)?;
        PathBuf::from("Download").join(api.get_name(&uri).map_err(provider)?)
    } else if location.starts_with("tree/") {
        let (root, is_dir) = lookup(Path::new(location))?;
        if !is_dir {
            return Err(ArchiveError::InvalidInput(
                "Choose a destination folder".into(),
            ));
        }
        if api.read_dir(&root).map_err(provider)?.into_iter().any(|entry| entry.name().to_lowercase() == name.to_lowercase()) {
            return Err(ArchiveError::AlreadyExists(name.into()));
        }
        let uri = api.create_new_file(&root, name, None).map_err(provider)?;
        if let Err(e) = export(app, &output, &uri, token) {
            let _ = api.remove_file(&uri);
            return Err(e);
        }
        let actual = api.get_name(&uri).map_err(provider)?;
        let result = Path::new(location).join(leaf(&actual)?);
        TREE.lock().map_err(provider)?.insert(result.clone(), (uri, false));
        result
    } else if location == "picker" || location == "downloads" {
        // Use the system directory picker and create a new file, rather than
        // truncating a pre-existing URI returned by a save-document picker.
        let root = api.picker().pick_dir(None, true).map_err(provider)?.ok_or(ArchiveError::Cancelled)?;
        let names: Vec<String> = api.read_dir(&root).map_err(provider)?.into_iter().map(|e| e.name().to_owned()).collect();
        let occupied = |n: &str| names.iter().any(|entry| entry.to_lowercase() == n.to_lowercase());
        let chosen = if keep_both { archive_files::unique_name(name, |n| Ok(occupied(n)))? } else if occupied(name) {
            return Err(ArchiveError::AlreadyExists(name.into()));
        } else { name.to_owned() };
        let uri = api.create_new_file(&root, &chosen, None).map_err(provider)?;
        if let Err(e) = export(app, &output, &uri, token) { let _ = api.remove_file(&uri); return Err(e); }
        let actual = api.get_name(&uri).map_err(provider)?;
        let result = remember_tree(app, root)?.join(leaf(&actual)?);
        TREE.lock().map_err(provider)?.insert(result.clone(), (uri, false));
        result
    } else {
        return Err(ArchiveError::InvalidInput(
            "Select a destination again".into(),
        ));
    };
    summary.destination_dir = result_path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_owned);
    summary.output_paths = vec![result_path];
    Ok(summary)
}

fn publish_archive(source: &Path, destination: &Path, settings: &CompressionSettings, token: &CancelToken) -> Result<()> {
    if matches!(settings.overwrite, OverwritePolicy::Overwrite) && archive_files::metadata(destination)?.is_some() {
        archive_files::replace(source, destination, token)
    } else {
        publish_new(source, destination, token)
    }
}

// Atomic no-overwrite publication where hard links are available. Emulated
// storage may require a bounded copy; remove only our new file on failure.
fn publish_new(source: &Path, destination: &Path, token: &CancelToken) -> Result<()> {
    use std::io::{Read, Write};
    if token.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }
    match fs::hard_link(source, destination) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(ArchiveError::AlreadyExists(
                destination.display().to_string(),
            ));
        }
        Err(_) => {}
    }
    let mut output = fs::File::create_new(destination).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists { ArchiveError::AlreadyExists(destination.display().to_string()) } else { e.into() }
    })?;
    let result = (|| {
        let mut input = fs::File::open(source)?;
        let mut buffer = vec![0; 256 * 1024];
        loop {
            if token.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            output.write_all(&buffer[..n])?;
        }
        output.flush()?;
        Ok(())
    })();
    drop(output);
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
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
    let status = storage_status(app)?;
    let location = options.output_dir.to_string_lossy().to_string();
    let name = archive
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("FluxZip");
    leaf(name)?;
    if let Some(dir) = direct_dir(&status, &location)? {
        let temp = tempfile::Builder::new()
            .prefix(&format!("{name}-"))
            .tempdir_in(dir)?;
        options.output_dir = temp.path().to_owned();
        let mut summary = router.extract(archive, &options, token, Some(cb))?;
        if token.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        let final_dir = temp.keep();
        summary.destination_dir = Some(final_dir.clone());
        summary.output_paths = vec![final_dir];
        return Ok(summary);
    }
    let direct = location == "downloads" && api.api_level().map_err(provider)? >= 29;
    let dest = if direct {
        None
    } else if location.starts_with("tree/") {
        let (uri, is_dir) = lookup(Path::new(&location))?;
        if !is_dir {
            return Err(ArchiveError::InvalidInput(
                "Choose a destination folder".into(),
            ));
        }
        Some(uri)
    } else if location == "picker" || location == "downloads" || location.is_empty() {
        Some(
            api.picker()
                .pick_dir(None, true)
                .map_err(provider)?
                .ok_or(ArchiveError::Cancelled)?,
        )
    } else {
        return Err(ArchiveError::InvalidInput(
            "Select a destination again".into(),
        ));
    };
    let job = workdir(app)?;
    options.output_dir = job.path().to_owned();
    let mut summary = router.extract(archive, &options, token, Some(cb))?;
    let folder = dest
        .map(|root| api.create_new_dir(&root, name))
        .transpose()
        .map_err(provider)?;
    let mut base = PathBuf::from(name);
    let mut direct_base_created = false;
    if direct {
        base = PathBuf::from(format!(
            "{}-{}",
            name,
            job.path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .trim_start_matches(".tmp")
        ));
    }
    let mut created = Vec::new();
    let result = (|| -> Result<()> {
        // Pre-validate before creating Download/<base> so symlinks or cancellations
        // never leave behind an orphaned empty folder in public Downloads (#16).
        for item in WalkDir::new(job.path()).min_depth(1) {
            let item = item.map_err(provider)?;
            if token.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            if !item.file_type().is_dir() && !item.file_type().is_file() {
                return Err(ArchiveError::Unsupported("Links".into()));
            }
        }
        for item in WalkDir::new(job.path()).min_depth(1) {
            let item = item.map_err(provider)?;
            if token.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            let relative = item.path().strip_prefix(job.path()).map_err(provider)?;
            let Some(folder) = &folder else {
                if !direct_base_created {
                    api.public_storage()
                        .create_dir_all(None, Download, &base)
                        .map_err(provider)?;
                    direct_base_created = true;
                }
                let path = base.join(relative);
                if item.file_type().is_dir() {
                    api.public_storage()
                        .create_dir_all(None, Download, &path)
                        .map_err(provider)?;
                } else if item.file_type().is_file() {
                    created.push(download(app, item.path(), &path, token)?);
                } else {
                    return Err(ArchiveError::Unsupported("Links".into()));
                }
                continue;
            };
            if item.file_type().is_dir() {
                api.create_dir_all(folder, relative).map_err(provider)?;
            } else if item.file_type().is_file() {
                let uri = api
                    .create_new_file(folder, relative, None)
                    .map_err(provider)?;
                if let Err(e) = export(app, item.path(), &uri, token) {
                    let _ = api.remove_file(&uri);
                    return Err(e);
                }
            } else {
                return Err(ArchiveError::Unsupported("Links".into()));
            }
        }
        Ok(())
    })();
    if let Err(err) = result {
        if let Some(folder) = &folder {
            let _ = api.remove_dir_all(folder);
        }
        for uri in created {
            let _ = api.remove_file(&uri);
        }
        return Err(err);
    }
    summary.output_paths = vec![PathBuf::from(
        folder
            .and_then(|uri| api.get_name(&uri).ok())
            .unwrap_or_else(|| format!("Download/{}", base.display())),
    )];
    summary.destination_dir = summary.output_paths.first().cloned();
    Ok(summary)
}

use tauri_plugin_android_fs::PublicGeneralPurposeDir::Download;

fn download(app: &AppHandle, file: &Path, relative: &Path, token: &CancelToken) -> Result<FsUri> {
    let api = app.android_fs();
    let storage = api.public_storage();
    let uri = storage
        .create_new_file_with_pending(None, Download, relative, None)
        .map_err(provider)?;
    let result = export(app, file, &uri, token)
        .and_then(|_| storage.set_pending(&uri, false).map_err(provider));
    if result.is_err() {
        let _ = api.remove_file(&uri);
    }
    result.map(|_| uri)
}

// Keep provider URIs private. The view navigates only names from the user's selected tree.
use std::collections::BTreeMap;
type Tree = BTreeMap<PathBuf, (FsUri, bool)>;
static TREE: Mutex<Tree> = Mutex::new(BTreeMap::new());

fn lookup(path: &Path) -> Result<(FsUri, bool)> {
    TREE.lock()
        .map_err(provider)?
        .get(path)
        .cloned()
        .ok_or_else(|| ArchiveError::InvalidInput("Select a folder again".into()))
}

fn remember_tree(app: &AppHandle, uri: FsUri) -> Result<PathBuf> {
    static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = app.android_fs().get_name(&uri).map_err(provider)?;
    let dir = Path::new("tree")
        .join(
            ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                .to_string(),
        )
        .join(leaf(&name)?);
    TREE.lock()
        .map_err(provider)?
        .insert(dir.clone(), (uri, true));
    Ok(dir)
}

/// Only already-granted shared roots and existing public folders. The menu
/// itself never invokes the permission request or creates Android directories.
pub(crate) fn quick_locations(app: &AppHandle) -> Result<Vec<super::quick_locations::QuickLocation>> {
    let status = storage_status(app)?;
    let mut result = Vec::new();
    if !status.granted { return Ok(result) }
    for (id, path) in [
        ("downloads", status.downloads.as_ref()),
        ("documents", status.documents.as_ref()),
        ("pictures", status.pictures.as_ref()),
    ] {
        let path = path.and_then(|p| allowed_path(&status, p).ok());
        super::quick_locations::push_existing(&mut result, id, path, None);
    }
    for (index, root) in status.roots.iter().enumerate() {
        super::quick_locations::push_existing(&mut result, &format!("storage-{index}"), allowed_path(&status, root).ok(), None);
    }
    Ok(result)
}

pub fn browse(app: &AppHandle, path: Option<&str>) -> Result<Directory> {
    let level = app.android_fs().api_level().map_err(provider)?;
    if let Some(loc) = path.filter(|s| *s == "choose" || s.starts_with("tree/")) {
        return browse_tree(app, loc);
    }
    let status = storage_status(app)?;
    if !status.granted {
        return Ok(Directory {
            path: PathBuf::new(),
            parent: None,
            entries: vec![],
            access: false,
            api: level,
            all_files_access: false,
        });
    }
    let location = path.unwrap_or("downloads");
    if location == "home" || location == "storage" {
        let entries = status
            .roots
            .iter()
            .filter_map(|root| {
                let path = allowed_path(&status, root).ok()?;
                Some(InputSummary {
                    name: path.file_name()?.to_string_lossy().into_owned(),
                    path: path.to_string_lossy().into_owned(),
                    is_dir: true,
                    size_bytes: 0,
                    file_count: 0,
                    modified: super::modified_at(&path),
                    child_count: super::children_count(&path),
                })
            })
            .collect();
        return Ok(Directory {
            path: PathBuf::from("storage"),
            parent: None,
            entries,
            access: true,
            api: level,
            all_files_access: true,
        });
    }
    let dir = direct_dir(&status, location)?
        .ok_or_else(|| ArchiveError::InvalidInput("Unknown storage location".into()))?;
    let mut entries = Vec::new();
    for item in fs::read_dir(&dir)? {
        let entry = item?;
        let kind = entry.file_type()?;
        if !(kind.is_dir() || kind.is_file()) || allowed_path(&status, &entry.path()).is_err() {
            continue;
        }
        let meta = entry.metadata()?;
        entries.push(InputSummary {
            path: entry.path().to_string_lossy().into_owned(),
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir: kind.is_dir(),
            size_bytes: if kind.is_file() { meta.len() } else { 0 },
            file_count: 0,
            modified: super::modified_at(&entry.path()),
            child_count: if kind.is_dir() && entries.len() < 128 { super::children_count(&entry.path()) } else { None },
        });
    }
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    let parent = dir
        .parent()
        .filter(|p| allowed_path(&status, p).is_ok())
        .map(Path::to_owned)
        .or_else(|| Some(PathBuf::from("storage")));
    Ok(Directory {
        path: dir,
        parent,
        entries,
        access: true,
        api: level,
        all_files_access: true,
    })
}

pub fn browse_tree(app: &AppHandle, location: &str) -> Result<Directory> {
    let fs = app.android_fs();
    let dir = if location == "choose" {
        let uri = fs
            .picker()
            .pick_dir(None, true)
            .map_err(provider)?
            .ok_or(ArchiveError::Cancelled)?;
        remember_tree(app, uri)?
    } else {
        PathBuf::from(location)
    };
    let (uri, _) = lookup(&dir)?;
    let mut entries = vec![];
    let children = fs.read_dir(&uri).map_err(provider)?;
    let mut tree = TREE.lock().map_err(provider)?;
    for item in children {
        let path = dir.join(leaf(item.name())?);
        tree.insert(path.clone(), (item.uri().clone(), item.is_dir()));
        entries.push(InputSummary {
            path: path.to_string_lossy().into_owned(),
            name: item.name().into(),
            is_dir: item.is_dir(),
            size_bytes: item.file_len().unwrap_or_default(),
            file_count: 0,
            modified: None,
            child_count: None,
        });
    }
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    let parent = dir
        .parent()
        .filter(|p| tree.contains_key(*p))
        .map(Path::to_owned);
    Ok(Directory {
        path: dir,
        parent,
        entries,
        access: true,
        api: fs.api_level().map_err(provider)?,
        all_files_access: has_storage_access(app)?,
    })
}

fn stage_selection(app: &AppHandle, selection: &str) -> Result<Vec<String>> {
    let items: Vec<PathBuf> = serde_json::from_str(selection).map_err(provider)?;
    let job = workdir(app)?;
    let mut paths = Vec::new();
    for item in items {
        let (uri, dir) = lookup(&item)?;
        let name = item.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let slot = job.path().join(paths.len().to_string());
        fs::create_dir(&slot)?;
        let path = slot.join(leaf(name)?);
        import(app, &uri, &path, dir, 0)?;
        paths.push(path.to_string_lossy().into_owned());
    }
    let _ = job.keep();
    Ok(paths)
}

/// Resolve a direct path against Android's currently authorized shared roots.
/// Return the original absolute path so the core can reject symlink components.
pub fn validate_direct_file_path(app:&AppHandle,path:&Path)->Result<()> {
    allowed_path(&storage_status(app)?,path).map(|_|())
}

pub fn validate_direct_mutation(app:&AppHandle,path:&Path)->Result<()> {
    let status=storage_status(app)?;
    let canonical=allowed_path(&status,path)?;
    for root in status.roots {
        if let Ok(root)=root.canonicalize(){
            if let Ok(relative)=canonical.strip_prefix(&root){
                if relative.as_os_str().is_empty()||relative==Path::new("Android"){
                    return Err(ArchiveError::InvalidInput("Choose a regular file or personal folder, not a storage/system root".into()));
                }
            }
        }
    }
    Ok(())
}


fn checked_tree_entry(app:&AppHandle,path:&Path)->Result<(FsUri,FsUri,bool)> {
    let (uri,is_dir)=lookup(path)?;
    let parent_path=path.parent().ok_or_else(||ArchiveError::InvalidInput("Choose an entry, not a storage root".into()))?;
    let (parent,parent_dir)=lookup(parent_path)?;
    if !parent_dir{return Err(ArchiveError::InvalidInput("Select a folder again".into()));}
    let name=path.file_name().and_then(|n|n.to_str()).ok_or_else(||ArchiveError::InvalidInput("Invalid name".into()))?;
    if !app.android_fs().read_dir(&parent).map_err(provider)?.into_iter().any(|e|e.name()==name&&e.uri()==&uri&&e.is_dir()==is_dir){
        return Err(ArchiveError::InvalidInput("Entry changed; refresh the folder".into()));
    }
    Ok((uri,parent,is_dir))
}

fn forget_tree(path:&Path)->Result<()> {
    TREE.lock().map_err(provider)?.retain(|p,_|!p.starts_with(path));Ok(())
}

pub fn manage_saf(app:&AppHandle,action:&str,path:&Path,destination:Option<&Path>,name:&str,policy:&str,token:&CancelToken,progress:Option<crate::file_manager::FileProgress<'_>>)->Result<Option<PathBuf>> {
    use std::io::{Read,Write};
    let api=app.android_fs();
    match action {
        "create_file"|"create_folder"=>{
            let (parent,dir)=lookup(path)?;if !dir{return Err(ArchiveError::InvalidInput("Choose a folder".into()));}
            let name=archive_files::leaf(name)?;
            if api.read_dir(&parent).map_err(provider)?.into_iter().any(|e|e.name().eq_ignore_ascii_case(name)){return Err(ArchiveError::AlreadyExists(path.join(name).display().to_string()));}
            let folder=action=="create_folder";
            let uri=if folder{api.create_new_dir(&parent,name).map_err(provider)?}else{api.create_new_file(&parent,Path::new(name),None).map_err(provider)?};
            let actual=api.get_name(&uri).map_err(provider)?;let result=path.join(archive_files::leaf(&actual)?);
            TREE.lock().map_err(provider)?.insert(result.clone(),(uri,folder));Ok(Some(result))
        },
        "rename"=>{
            let (uri,parent,is_dir)=checked_tree_entry(app,path)?;let name=archive_files::leaf(name)?;
            if path.file_name().and_then(|n|n.to_str())==Some(name){return Ok(Some(path.to_owned()));}
            if api.read_dir(&parent).map_err(provider)?.into_iter().any(|e|e.name().eq_ignore_ascii_case(name)){return Err(ArchiveError::AlreadyExists(path.with_file_name(name).display().to_string()));}
            let uri=api.rename(&uri,name).map_err(provider)?;let actual=api.get_name(&uri).map_err(provider)?;let result=path.with_file_name(archive_files::leaf(&actual)?);
            forget_tree(path)?;TREE.lock().map_err(provider)?.insert(result.clone(),(uri,is_dir));Ok(Some(result))
        },
        "delete"|"delete_confirmed"=>{
            let (uri,_,is_dir)=checked_tree_entry(app,path)?;
            if is_dir{
               if action=="delete_confirmed"{api.remove_dir_all(&uri).map_err(provider)?;}else{api.remove_dir(&uri).map_err(provider)?;}
            }else{api.remove_file(&uri).map_err(provider)?;}
            forget_tree(path)?;Ok(None)
        },
        "copy"|"move"=>{
            let (source,source_parent,is_dir)=checked_tree_entry(app,path)?;
            let target_path=destination.ok_or_else(||ArchiveError::InvalidInput("Choose a destination".into()))?;
            let (target,target_is_dir)=lookup(target_path)?;
            if !target_is_dir{return Err(ArchiveError::InvalidInput("Choose a destination folder".into()));}
            if is_dir{return Err(ArchiveError::Unsupported("For folder copy/move with the system picker, use Android's Files app; full storage access supports ordinary folders.".into()));}
            if source_parent==target&&action=="move"{return Ok(Some(path.to_owned()));}
            let original=path.file_name().and_then(|n|n.to_str()).ok_or_else(||ArchiveError::InvalidInput("Invalid name".into()))?;
            archive_files::leaf(original)?;
            let names=api.read_dir(&target).map_err(provider)?.into_iter().map(|e|e.name().to_owned()).collect::<Vec<_>>();
            let occupied=|name:&str|names.iter().any(|n|n.eq_ignore_ascii_case(name));
            let out_name=if occupied(original){match policy {
                "skip"=>return Ok(None),
                "keep_both"=>archive_files::unique_name(original,|n|Ok(occupied(n)))?,
                _=>return Err(ArchiveError::AlreadyExists(target_path.join(original).display().to_string())),
            }}else{original.to_owned()};
            let expected=api.read_dir(&source_parent).map_err(provider)?.into_iter().find(|e|e.uri()==&source).and_then(|e|e.file_len());
            let mut reader=api.open_file_readable(&source).map_err(provider)?;
            let uri=api.create_new_file(&target,Path::new(&out_name),None).map_err(provider)?;
            let copied=(||->Result<u64>{
                let mut writer=api.open_file_writable(&uri).map_err(provider)?;
                let mut buffer=vec![0u8;256*1024];let mut bytes=0u64;
                loop{if token.is_cancelled(){return Err(ArchiveError::Cancelled);}let n=reader.read(&mut buffer)?;if n==0{break;}writer.write_all(&buffer[..n])?;bytes+=n as u64;if let Some(cb)=progress{cb(bytes,expected.unwrap_or(0));}}
                writer.flush()?;drop(writer);
                if expected.is_some_and(|size|size!=bytes){return Err(ArchiveError::InvalidInput("Source size changed during copy".into()));}
                Ok(bytes)
            })();
            if let Err(e)=copied{let _=api.remove_file(&uri);return Err(e);}
            // Verify exact bytes from the provider again before removing a moved source.
            if action=="move"{
                let compare=(||->Result<()>{
                    let mut a=api.open_file_readable(&source).map_err(provider)?;let mut b=api.open_file_readable(&uri).map_err(provider)?;
                    let mut aa=vec![0u8;256*1024];let mut bb=vec![0u8;256*1024];
                    loop{if token.is_cancelled(){return Err(ArchiveError::Cancelled);}let n=a.read(&mut aa)?;if n==0{if b.read(&mut bb)?!=0{return Err(ArchiveError::InvalidInput("Copied bytes differ".into()));}break;}b.read_exact(&mut bb[..n])?;if aa[..n]!=bb[..n]{return Err(ArchiveError::InvalidInput("Source changed during move; both copies retained".into()));}}
                    Ok(())
                })();
                compare?;
                checked_tree_entry(app,path)?;
                api.remove_file(&source).map_err(provider)?;forget_tree(path)?;
            }
            let actual=api.get_name(&uri).map_err(provider)?;let result=target_path.join(archive_files::leaf(&actual)?);
            TREE.lock().map_err(provider)?.insert(result.clone(),(uri,false));Ok(Some(result))
        },
        _=>Err(ArchiveError::Unsupported("Unknown SAF file operation".into())),
    }
}

pub fn preview_saf_file(app:&AppHandle,path:&Path,token:&CancelToken)->Result<crate::archive_vfs::FilePreview> {
    use std::io::Read;
    let (uri,_,is_dir)=checked_tree_entry(app,path)?;
    if is_dir{return Err(ArchiveError::InvalidInput("Choose a file".into()));}
    let name=path.file_name().and_then(|n|n.to_str()).ok_or_else(||ArchiveError::InvalidInput("Invalid name".into()))?;
    let api=app.android_fs();let mut reader=api.open_file_readable(&uri).map_err(provider)?;
    let mut buffer=vec![0u8;64*1024];let mut bytes=Vec::new();
    loop {
        if token.is_cancelled(){return Err(ArchiveError::Cancelled);}
        let max_read=(4*1024*1024+1usize).saturating_sub(bytes.len()).min(buffer.len());
        if max_read==0{return Err(ArchiveError::InvalidInput("File exceeds preview size limit".into()));}
        let n=reader.read(&mut buffer[..max_read])?;
        if n==0{break;}
        bytes.extend_from_slice(&buffer[..n]);
    }
    crate::archive_vfs::preview_bytes(name,bytes)
}

pub fn share_file(app:&AppHandle,path:&Path)->Result<()> {
    use std::io::Read;
    let name=leaf(path.file_name().and_then(|n|n.to_str()).unwrap_or_default())?;
    let root=app.path().app_cache_dir().map_err(provider)?.join("outgoing");
    fs::create_dir_all(&root)?;
    let dir=tempfile::Builder::new().prefix("share-").tempdir_in(&root)?;
    let target=dir.path().join(name);
    let mut output=fs::File::create_new(&target)?;
    let input:Box<dyn Read>=if path.starts_with("tree"){
        let (uri,_,directory)=checked_tree_entry(app,path)?;
        if directory{return Err(provider("Select a regular file"));}
        Box::new(app.android_fs().open_file_readable(&uri).map_err(provider)?)
    }else{
        let checked=allowed_path(&storage_status(app)?,path)?;
        if !checked.is_file(){return Err(provider("Select a regular file"));}
        Box::new(fs::File::open(checked)?)
    };
    const LIMIT:u64=512*1024*1024;
    if std::io::copy(&mut input.take(LIMIT+1),&mut output)?>LIMIT{
        return Err(provider("Sharing is limited to 512 MiB per file"));
    }
    drop(output);
    app.state::<StorageAccess<tauri::Wry>>().0
        .run_mobile_plugin::<serde_json::Value>("shareFile",serde_json::json!({"path":target}))
        .map_err(provider)?;
    let _=dir.keep();
    Ok(())
}

pub fn clean_shares(app:&AppHandle) {
    let Ok(cache)=app.path().app_cache_dir() else{return};
    let Ok(entries)=fs::read_dir(cache.join("outgoing")) else{return};
    for item in entries.flatten(){
        if item.file_name().to_string_lossy().starts_with("share-")
            && item.file_type().is_ok_and(|t|t.is_dir())
            && item.metadata().and_then(|m|m.modified()).ok().and_then(|t|t.elapsed().ok()).is_some_and(|age|age.as_secs()>86400){
            let _=fs::remove_dir_all(item.path());
        }
    }
}
