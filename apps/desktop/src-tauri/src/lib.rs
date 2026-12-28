#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop_paths;
mod archive_files;

use fluxzip_core::{
    ArchiveEngine, ArchiveFormat, ArchiveListing, CancelToken, CompressionSettings, ExtractOptions,
    HardwareInfo, OperationSummary, OverwritePolicy, ProgressEvent, detect_hardware,
};
use fluxzip_router::FluxZipRouter;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};
use walkdir::WalkDir;

struct AppState {
    router: FluxZipRouter,
    active_cancel: Arc<Mutex<Option<CancelToken>>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemInfo {
    version: String,
    cpu_cores: usize,
    has_sevenzip: bool,
    sevenzip_path: Option<String>,
    os: String,
    hardware: HardwareInfo,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InputSummary {
    path: String,
    name: String,
    is_dir: bool,
    size_bytes: u64,
    file_count: u64,
    modified: Option<String>,
    child_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompressRequest {
    inputs: Vec<String>,
    output: String,
    #[cfg(target_os = "android")]
    #[serde(default)]
    downloads: bool,
    #[cfg(target_os = "android")]
    #[serde(default)]
    destination: Option<String>,
    format: ArchiveFormat,
    level: u32,
    threads: usize,
    block_size: usize,
    volume_size: Option<u64>,
    password: Option<String>,
    encrypt_headers: bool,
    overwrite: OverwritePolicy,
    #[serde(default)]
    keep_both: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtractRequest {
    archive: String,
    output_dir: String,
    include: Vec<String>,
    threads: usize,
    password: Option<String>,
    overwrite: OverwritePolicy,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandError {
    code: String,
    message: String,
}

fn map_err(err: fluxzip_core::ArchiveError) -> CommandError {
    CommandError {
        code: err.code_str().to_string(),
        message: err.to_string(),
    }
}

#[tauri::command]
fn get_system_info(state: State<'_, AppState>) -> SystemInfo {
    let hardware = detect_hardware();
    SystemInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        cpu_cores: hardware.cpu_cores,
        has_sevenzip: state.router.has_sevenzip(),
        sevenzip_path: state
            .router
            .sevenzip_path()
            .map(|p| p.to_string_lossy().to_string()),
        os: std::env::consts::OS.to_string(),
        hardware,
    }
}

#[tauri::command]
async fn pick_documents(app: AppHandle, kind: String) -> Result<Vec<String>, CommandError> {
    #[cfg(target_os = "android")]
    return tauri::async_runtime::spawn_blocking(move || android::pick(&app, &kind))
        .await
        .map_err(|e| CommandError {
            code: "error".into(),
            message: e.to_string(),
        })?
        .map_err(map_err);
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, kind);
        Ok(Vec::new())
    }
}

#[tauri::command]
fn inspect_inputs(paths: Vec<String>) -> Vec<InputSummary> {
    let mut results = Vec::with_capacity(paths.len());
    for raw in paths {
        let p = Path::new(&raw);
        let name = p
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| raw.clone());
        if p.is_file() {
            let sz = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            results.push(InputSummary {
                path: raw.clone(),
                name,
                is_dir: false,
                size_bytes: sz,
                file_count: 1,
                modified: modified_at(p),
                child_count: None,
            });
        } else if p.is_dir() {
            let mut sz = 0u64;
            let mut count = 0u64;
            for e in WalkDir::new(p).into_iter().flatten() {
                if e.file_type().is_file() {
                    sz += e.metadata().map(|m| m.len()).unwrap_or(0);
                    count += 1;
                }
            }
            results.push(InputSummary {
                path: raw.clone(),
                name,
                is_dir: true,
                size_bytes: sz,
                file_count: count,
                modified: modified_at(p),
                child_count: None,
            });
        }
    }
    results
}

#[tauri::command]
async fn check_compress_destination(app: AppHandle, output: String, downloads: Option<bool>, destination: Option<String>) -> Result<archive_files::Collision, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "android")]
        return android::check_destination(&app, &output, downloads.unwrap_or(false), destination.as_deref()).map_err(map_err);
        #[cfg(not(target_os = "android"))]
        {
            let _ = (downloads, destination);
            let path = desktop_resolve_destination(&app, &output).map_err(map_err)?;
            archive_files::check(&path, &output).map_err(map_err)
        }
    }).await.map_err(|e| CommandError { code: "error".into(), message: e.to_string() })?
}

#[tauri::command]
async fn rename_archive(app: AppHandle, state: State<'_, AppState>, path: String, new_name: String) -> Result<String, CommandError> {
    let slot = state.active_cancel.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = slot.lock().unwrap();
        if guard.is_some() {
            return Err(CommandError { code: "busy".into(), message: "Another operation is running.".into() });
        }
        let path = PathBuf::from(path);
        #[cfg(target_os = "android")]
        let result = android::rename_archive(&app, &path, &new_name);
        #[cfg(not(target_os = "android"))]
        let result = { let _ = app; archive_files::rename(&path, &new_name) };
        result.map(|p| p.to_string_lossy().into_owned()).map_err(map_err)
    }).await.map_err(|e| CommandError { code: "error".into(), message: e.to_string() })?
}

#[tauri::command]
async fn delete_archive(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<(), CommandError> {
    let slot = state.active_cancel.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = slot.lock().unwrap();
        if guard.is_some() {
            return Err(CommandError { code: "busy".into(), message: "Another operation is running.".into() });
        }
        let path = PathBuf::from(path);
        #[cfg(target_os = "android")]
        return android::delete_archive(&app, &path).map_err(map_err);
        #[cfg(not(target_os = "android"))]
        { let _ = app; archive_files::delete(&path).map_err(map_err) }
    }).await.map_err(|e| CommandError { code: "error".into(), message: e.to_string() })?
}

#[tauri::command]
async fn start_compress(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CompressRequest,
) -> Result<OperationSummary, CommandError> {
    let token = CancelToken::new();
    {
        let mut guard = state.active_cancel.lock().unwrap();
        if guard.is_some() {
            return Err(CommandError { code: "busy".into(), message: "Another operation is running.".into() });
        }
        *guard = Some(token.clone());
    }

    let router = state.router.clone();
    let cancel_slot = state.active_cancel.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        let inputs: Vec<PathBuf> = request.inputs.into_iter().map(PathBuf::from).collect();
        #[cfg(not(target_os = "android"))]
        let output = {
            let path = desktop_destination(&app, &request.output, false)?;
            if request.keep_both {
                PathBuf::from(archive_files::check(&path, &path.to_string_lossy())?.suggested_output)
            } else { path }
        };
        let settings = CompressionSettings {
            format: request.format,
            level: request.level.min(9),
            threads: request.threads,
            block_size: request.block_size,
            volume_size: request.volume_size,
            password: request.password.filter(|p| !p.is_empty()),
            encrypt_headers: request.encrypt_headers,
            overwrite: if request.keep_both { OverwritePolicy::Error } else { request.overwrite },
            excluded_input: None,
        };

        let cb = |ev: ProgressEvent| {
            let _ = app.emit("fluxzip:progress", &ev);
        };
        #[cfg(target_os = "android")]
        return android::compress(
            &app,
            &router,
            &inputs,
            &request.output,
            request.downloads,
            request.destination.as_deref(),
            request.keep_both,
            &settings,
            &token,
            &cb,
        );
        #[cfg(not(target_os = "android"))]
        archive_files::compress_desktop(&router, &inputs, &output, &settings, &token, Some(&cb))
    })
    .await;

    if let Ok(mut guard) = cancel_slot.lock() {
        *guard = None;
    }

    res.map_err(|e| CommandError { code: "error".into(), message: e.to_string() })?.map_err(map_err)
}

#[tauri::command]
async fn start_extract(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ExtractRequest,
) -> Result<OperationSummary, CommandError> {
    let token = CancelToken::new();
    {
        let mut guard = state.active_cancel.lock().unwrap();
        if guard.is_some() {
            return Err(CommandError { code: "busy".into(), message: "Another operation is running.".into() });
        }
        *guard = Some(token.clone());
    }

    let router = state.router.clone();
    let cancel_slot = state.active_cancel.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        let archive = PathBuf::from(&request.archive);
        let options = ExtractOptions {
            #[cfg(target_os = "android")]
            output_dir: PathBuf::from(&request.output_dir),
            #[cfg(not(target_os = "android"))]
            output_dir: desktop_destination(&app, &request.output_dir, true)?,
            include: request.include,
            threads: request.threads,
            password: request.password.filter(|p| !p.is_empty()),
            overwrite: request.overwrite,
        };
        let cb = |ev: ProgressEvent| {
            let _ = app.emit("fluxzip:progress", &ev);
        };
        #[cfg(target_os = "android")]
        return android::extract(&app, &router, &archive, options, &token, &cb);
        #[cfg(not(target_os = "android"))]
        router.extract(&archive, &options, &token, Some(&cb))
    })
    .await;

    if let Ok(mut guard) = cancel_slot.lock() {
        *guard = None;
    }

    res.map_err(|e| CommandError { code: "error".into(), message: e.to_string() })?.map_err(map_err)
}

#[tauri::command]
async fn list_archive(
    state: State<'_, AppState>,
    path: String,
    password: Option<String>,
) -> Result<ArchiveListing, CommandError> {
    let router = state.router.clone();
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "android")]
        if !matches!(
            fluxzip_core::detect_format(Path::new(&path)),
            ArchiveFormat::Zip | ArchiveFormat::SevenZip | ArchiveFormat::TarZst
        ) {
            return Err(fluxzip_core::ArchiveError::Unsupported(
                "ZIP, 7z, TAR.ZST".into(),
            ));
        }
        router.list(
            Path::new(&path),
            password.as_deref().filter(|p| !p.is_empty()),
        )
    })
    .await
    .map_err(|e| CommandError {
        code: "error".into(),
        message: e.to_string(),
    })?
    .map_err(map_err)
}

#[tauri::command]
async fn test_archive(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    password: Option<String>,
) -> Result<OperationSummary, CommandError> {
    let token = CancelToken::new();
    {
        let mut guard = state.active_cancel.lock().unwrap();
        if guard.is_some() {
            return Err(CommandError { code: "busy".into(), message: "Another operation is running.".into() });
        }
        *guard = Some(token.clone());
    }
    let router = state.router.clone();
    let cancel_slot = state.active_cancel.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        let cb = |ev: ProgressEvent| {
            let _ = app.emit("fluxzip:progress", &ev);
        };
        router.test(
            Path::new(&path),
            password.as_deref().filter(|p| !p.is_empty()),
            0,
            &token,
            Some(&cb),
        )
    })
    .await;

    if let Ok(mut guard) = cancel_slot.lock() {
        *guard = None;
    }

    res.map_err(|e| CommandError { code: "error".into(), message: e.to_string() })?.map_err(map_err)
}

#[tauri::command]
fn cancel_operation(state: State<'_, AppState>) {
    if let Ok(guard) = state.active_cancel.lock()
        && let Some(token) = guard.as_ref()
    {
        token.cancel();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "android")]
    let state = AppState {
        router: FluxZipRouter::new(),
        active_cancel: Arc::new(Mutex::new(None)),
    };

    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(tauri_plugin_android_fs::init())
        .plugin(android::storage_plugin())
        .setup(|app| {
            android::clean(app.handle());
            Ok(())
        });
    #[cfg(target_os = "android")]
    let builder = builder.manage(state);
    #[cfg(not(target_os = "android"))]
    let builder = builder.setup(|app| {
        use tauri::Manager;
        let bundled = app.path().resource_dir().ok().map(|p| {
            p.join("7zip").join(if cfg!(windows) { "7z.exe" } else { "7zz" })
        }).filter(|p| p.is_file());
        let router = bundled.map(FluxZipRouter::with_sevenzip_binary).unwrap_or_default();
        app.manage(AppState { router, active_cancel: Arc::new(Mutex::new(None)) });
        Ok(())
    });
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_system_info,
            pick_documents,
            get_storage_access,
            get_android_palette,
            request_storage_access,
            clear_staged_inputs,
            browse_files,
            open_destination,
            inspect_inputs,
            check_compress_destination,
            rename_archive,
            delete_archive,
            start_compress,
            start_extract,
            list_archive,
            test_archive,
            cancel_operation,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FluxZip desktop application");
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Directory {
    path: PathBuf,
    parent: Option<PathBuf>,
    entries: Vec<InputSummary>,
    access: bool,
    api: i32,
    #[cfg(target_os = "android")]
    all_files_access: bool,
}

#[tauri::command]
async fn get_android_palette(app: AppHandle) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    return tauri::async_runtime::spawn_blocking(move || android::theme_palette(&app).map_err(|e| e.to_string()))
        .await.map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "android"))]
    { let _ = app; Ok(serde_json::json!({})) }
}

#[tauri::command]
async fn get_storage_access(app: AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    return tauri::async_runtime::spawn_blocking(move || android::has_storage_access(&app).map_err(|e| e.to_string()))
        .await.map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "android"))]
    { let _ = app; Ok(false) }
}

#[tauri::command]
async fn request_storage_access(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return tauri::async_runtime::spawn_blocking(move || android::request_storage_access(&app).map_err(|e| e.to_string()))
        .await.map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "android"))]
    { let _ = app; Ok(()) }
}

#[tauri::command]
fn clear_staged_inputs(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let guard = state.active_cancel.lock().map_err(|e| e.to_string())?;
        if guard.is_some() { return Err("An archive operation is active".into()); }
        android::clean(&app);
    }
    #[cfg(not(target_os = "android"))]
    let _ = (app, state);
    Ok(())
}

#[tauri::command]
async fn browse_files(app: AppHandle, path: Option<String>) -> Result<Directory, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Directory, String> {
        #[cfg(target_os = "android")]
        {
            android::browse(&app, path.as_deref()).map_err(|e| e.code_str().to_string() + ": " + &e.to_string())
        }
        #[cfg(not(target_os = "android"))]
        {
            use tauri::Manager;
            let error = |e: std::io::Error| e.to_string();
            let (root, downloads, api) = {
                use tauri::Manager;
                let home = app.path().home_dir().map_err(|e| e.to_string())?;
                let downloads = app
                    .path()
                    .download_dir()
                    .ok()
                    .filter(|d| d.is_dir())
                    .unwrap_or_else(|| home.clone());
                (home, downloads, 0)
            };
            let dir = match path.as_deref() {
                None => downloads.clone(),
                Some("home") => root.clone(),
                Some("downloads") => downloads,
                Some("documents") => app.path().document_dir().map_err(|e| e.to_string())?,
                Some("pictures") => app.path().picture_dir().map_err(|e| e.to_string())?,
                Some("desktop") => app.path().desktop_dir().map_err(|e| e.to_string())?,
                Some(p) => PathBuf::from(p),
            }
            .canonicalize()
            .map_err(error)?;

            let mut entries = vec![];
            for item in fs::read_dir(&dir).map_err(error)? {
                let Ok(entry) = item else { continue; };
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if !kind.is_file() && !kind.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let size = if kind.is_file() {
                    entry.metadata().map(|m| m.len()).unwrap_or(0)
                } else {
                    0
                };
                entries.push(InputSummary {
                    path: entry.path().to_string_lossy().into_owned(),
                    name,
                    is_dir: kind.is_dir(),
                    size_bytes: size,
                    file_count: 0,
                    modified: modified_at(&entry.path()),
                    child_count: if kind.is_dir() && entries.len() < 128 { children_count(&entry.path()) } else { None },
                });
            }
            entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
            let parent = dir.parent().map(Path::to_owned);
            Ok(Directory {
                path: dir,
                parent,
                entries,
                access: true,
                api,
            })
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn modified_at(path: &Path) -> Option<String> {
    let value = fs::metadata(path).ok()?.modified().ok()?;
    Some(chrono::DateTime::<chrono::Utc>::from(value).to_rfc3339())
}

#[cfg(not(target_os = "android"))]
fn desktop_resolve_destination(app: &AppHandle, raw: &str) -> fluxzip_core::Result<PathBuf> {
    use tauri::Manager;
    let home = app.path().home_dir().map_err(|e| fluxzip_core::ArchiveError::Other(e.to_string()))?;
    let fallback = app.path().download_dir().ok().filter(|p| p.is_dir()).unwrap_or(home);
    Ok(desktop_paths::resolve_destination(raw, &fallback)?)
}

#[cfg(not(target_os = "android"))]
fn desktop_destination(app: &AppHandle, raw: &str, directory: bool) -> fluxzip_core::Result<PathBuf> {
    let output = desktop_resolve_destination(app, raw)?;
    if directory {
        desktop_paths::ensure_directory(&output)?;
    } else if let Some(parent) = output.parent() {
        desktop_paths::ensure_directory(parent)?;
    }
    Ok(output)
}

#[tauri::command]
fn open_destination(app: AppHandle, path: String, is_archive: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let _ = (app, path, is_archive);
        Err("Open the destination in your file manager.".into())
    }
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_opener::OpenerExt;
        let path = PathBuf::from(path);
        if !path.is_absolute() || !path.exists() {
            return Err("Destination is no longer available.".into());
        }
        if is_archive {
            app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
        } else if path.is_dir() {
            app.opener().open_path(path.to_string_lossy().as_ref(), None::<&str>).map_err(|e| e.to_string())
        } else {
            Err("Destination is not a folder.".into())
        }
    }
}

// Bounded immediate child count; unreadable or very large folders are unknown.
fn children_count(path: &Path) -> Option<u64> {
    let mut count = 0u64;
    for child in fs::read_dir(path).ok()? {
        child.ok()?;
        count += 1;
        if count > 1_000 { return None; }
    }
    Some(count)
}
