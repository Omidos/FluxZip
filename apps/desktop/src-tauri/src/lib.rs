#[cfg(target_os = "android")]
mod android;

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
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompressRequest {
    inputs: Vec<String>,
    output: String,
    #[cfg(target_os = "android")]
    #[serde(default)]
    downloads: bool,
    format: ArchiveFormat,
    level: u32,
    threads: usize,
    block_size: usize,
    volume_size: Option<u64>,
    password: Option<String>,
    encrypt_headers: bool,
    overwrite: OverwritePolicy,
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
                path: raw,
                name,
                is_dir: false,
                size_bytes: sz,
                file_count: 1,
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
                path: raw,
                name,
                is_dir: true,
                size_bytes: sz,
                file_count: count,
            });
        }
    }
    results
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
        *guard = Some(token.clone());
    }

    let router = state.router.clone();
    let cancel_slot = state.active_cancel.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        let inputs: Vec<PathBuf> = request.inputs.into_iter().map(PathBuf::from).collect();
        #[cfg(not(target_os = "android"))]
        let output = PathBuf::from(&request.output);
        let settings = CompressionSettings {
            format: request.format,
            level: request.level.min(9),
            threads: request.threads,
            block_size: request.block_size,
            volume_size: request.volume_size,
            password: request.password.filter(|p| !p.is_empty()),
            encrypt_headers: request.encrypt_headers,
            overwrite: request.overwrite,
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
            &settings,
            &token,
            &cb,
        );
        #[cfg(not(target_os = "android"))]
        router.compress(&inputs, &output, &settings, &token, Some(&cb))
    })
    .await
    .map_err(|e| CommandError {
        code: "error".into(),
        message: e.to_string(),
    })?;

    if let Ok(mut guard) = cancel_slot.lock() {
        *guard = None;
    }

    res.map_err(map_err)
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
        *guard = Some(token.clone());
    }

    let router = state.router.clone();
    let cancel_slot = state.active_cancel.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        let archive = PathBuf::from(&request.archive);
        let options = ExtractOptions {
            output_dir: PathBuf::from(&request.output_dir),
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
    .await
    .map_err(|e| CommandError {
        code: "error".into(),
        message: e.to_string(),
    })?;

    if let Ok(mut guard) = cancel_slot.lock() {
        *guard = None;
    }

    res.map_err(map_err)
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
    .await
    .map_err(|e| CommandError {
        code: "error".into(),
        message: e.to_string(),
    })?;

    if let Ok(mut guard) = cancel_slot.lock() {
        *guard = None;
    }

    res.map_err(map_err)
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
    let state = AppState {
        router: FluxZipRouter::new(),
        active_cancel: Arc::new(Mutex::new(None)),
    };

    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(tauri_plugin_android_fs::init())
        .setup(|app| {
            android::clean(app.handle());
            Ok(())
        });
    builder
        .manage(state)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_system_info,
            pick_documents,
            browse_files,
            inspect_inputs,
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
}

#[tauri::command]
async fn browse_files(app: AppHandle, path: Option<String>) -> Result<Directory, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Directory, String> {
        #[cfg(target_os = "android")]
        {
            use tauri_plugin_android_fs::AndroidFsExt;
            if let Some(loc) = path
                .as_deref()
                .filter(|s| *s == "choose" || s.starts_with("tree/"))
            {
                return android::browse_tree(&app, loc)
                    .map_err(|e| e.code_str().to_string() + ": " + &e.to_string());
            }
            let level = app.android_fs().api_level().map_err(|e| e.to_string())?;
            Ok(Directory {
                path: PathBuf::new(),
                parent: None,
                entries: vec![],
                access: false,
                api: level,
            })
        }
        #[cfg(not(target_os = "android"))]
        {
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
                None => downloads,
                Some("home") => root.clone(),
                Some(p) => PathBuf::from(p),
            }
            .canonicalize()
            .map_err(error)?;

            let mut entries = vec![];
            for item in fs::read_dir(&dir).map_err(error)? {
                let entry = item.map_err(error)?;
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
                });
            }
            entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
            let parent = dir.parent().filter(|_| dir != root).map(Path::to_owned);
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
