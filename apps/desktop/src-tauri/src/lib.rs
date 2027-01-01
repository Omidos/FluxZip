#[cfg(target_os = "android")]
mod android;
#[cfg(all(test, not(target_os = "android")))]
#[path = "android_export_plan.rs"]
mod android_export_plan_fixture;
#[cfg(not(target_os = "android"))]
mod desktop_paths;
#[cfg(not(target_os = "android"))]
mod desktop_browse;
mod archive_files;
mod duplicate_scan;
mod advanced_search;
mod advanced_search_commands;
mod duplicate_commands;
mod clean_disk;
mod clean_disk_commands;
mod clean_web;
mod clean_web_commands;
#[cfg(target_os = "linux")]
mod duplicate_consent;
mod quick_location_core;
mod quick_locations;
#[cfg(target_os="linux")]
mod virtual_folders;
mod virtual_folder_commands;
mod file_manager;
mod archive_vfs;
mod disk_image_commands;
mod iso_view_commands;
mod jobs;
mod jobs_dispatch;
mod jobs_ipc;
#[cfg(all(target_os = "linux", feature = "download-review"))]
mod download_engine;
#[cfg(all(target_os = "linux", feature = "download-review"))]
mod download_jobs_ipc;
#[cfg(all(target_os="linux",feature="webdav-review"))]
mod webdav_engine;
#[cfg(all(target_os="linux",feature="webdav-review"))]
mod webdav_jobs_ipc;
#[cfg(target_os="linux")]
mod fluxprotect;
mod fluxprotect_commands;
#[cfg(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker"))]
mod pdf_page_selection;
mod pdf_page_commands;
mod sqlite_preview;
mod image_resize;
mod image_pdf;
mod image_pdf_commands;
mod page_png;
mod page_png_commands;
#[cfg_attr(target_os="linux",path="image_resize_commands_linux.rs")]
mod image_resize_commands;
#[cfg(target_os="linux")]
mod image_resize_linux;
#[cfg(target_os="linux")]
mod image_convert;
#[cfg(not(mobile))]
mod iso_actions;

#[tauri::command]
async fn iso_action(state: State<'_, AppState>, path:String,action:String)->Result<(),String>{
    #[cfg(not(mobile))]
    {
        let reservation=if matches!(action.as_str(),"mount"|"unmount") {
            Some(state.jobs.reserve_legacy().map_err(|e|jobs_ipc::dispatch_error(e).message)?)
        } else {None};
        return iso_actions::handle(path,action,reservation).await;
    }
    #[cfg(mobile)]
    {let _=(state,path,action);Err("Desktop only".into())}
}

#[tauri::command]
async fn share_file(app:AppHandle,path:String)->Result<(),String>{
    #[cfg(target_os="android")]
    return tauri::async_runtime::spawn_blocking(move||android::share_file(&app,Path::new(&path)).map_err(|e|e.to_string()))
        .await.map_err(|e|e.to_string())?;
    #[cfg(not(target_os="android"))]
    {let _=(app,path);Err("Android only".into())}
}

use fluxzip_core::{
    ArchiveEngine, ArchiveError, ArchiveFormat, ArchiveListing, CancelToken, CompressionSettings, ExtractOptions,
    HardwareInfo, OperationSummary, OverwritePolicy, ProgressEvent, detect_hardware,
};
use fluxzip_router::FluxZipRouter;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use tauri::{AppHandle, Emitter, State};
use walkdir::WalkDir;

struct AppState {
    router: FluxZipRouter,
    jobs: jobs_dispatch::JobDispatch,
    active_cancel: Arc<Mutex<Option<CancelToken>>>,
    preview_cancel: Arc<Mutex<Option<(String,CancelToken)>>>,
    startup_archive: Mutex<Option<String>>,
    file_paused: Arc<AtomicBool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemInfo {
    version: String,
    cpu_cores: usize,
    has_sevenzip: bool,
    sevenzip_path: Option<String>,
    os: String,
    download_review_available: bool,
    webdav_review_available: bool,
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
        download_review_available: cfg!(all(target_os = "linux", feature = "download-review")),
        webdav_review_available: cfg!(all(target_os="linux",feature="webdav-review")),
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
    let reservation = state.jobs.reserve_legacy().map_err(jobs_ipc::dispatch_error)?;
    let slot = state.active_cancel.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _reservation = reservation;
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
    let reservation = state.jobs.reserve_legacy().map_err(jobs_ipc::dispatch_error)?;
    let slot = state.active_cancel.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _reservation = reservation;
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
    let operation = state.jobs.reserve_legacy_operation(state.active_cancel.clone(), None)
        .map_err(jobs_ipc::dispatch_error)?;
    let token = operation.token().clone();

    let router = state.router.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        let _operation = operation;
        let inputs: Vec<PathBuf> = request.inputs.into_iter().map(PathBuf::from).collect();
        let settings = CompressionSettings {
            format: request.format,
            level: request.level.min(9),
            threads: request.threads,
            block_size: request.block_size,
            volume_size: request.volume_size,
            // Preserve explicit Some("") so validation rejects it instead of
            // silently creating an unencrypted archive.
            password: request.password,
            encrypt_headers: request.encrypt_headers,
            overwrite: if request.keep_both { OverwritePolicy::Error } else { request.overwrite },
            excluded_input: None,
        };

        settings.validate_format_options()?;
        #[cfg(not(target_os = "android"))]
        let output = {
            let path = desktop_destination(&app, &request.output, false)?;
            if request.keep_both {
                PathBuf::from(archive_files::check(&path, &path.to_string_lossy())?.suggested_output)
            } else { path }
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

    res.map_err(|e| CommandError { code: "error".into(), message: e.to_string() })?.map_err(map_err)
}

#[tauri::command]
async fn start_extract(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ExtractRequest,
) -> Result<OperationSummary, CommandError> {
    let operation = state.jobs.reserve_legacy_operation(state.active_cancel.clone(), None)
        .map_err(jobs_ipc::dispatch_error)?;
    let token = operation.token().clone();

    let router = state.router.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        let _operation = operation;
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
    let operation = state.jobs.reserve_legacy_operation(state.active_cancel.clone(), None)
        .map_err(jobs_ipc::dispatch_error)?;
    let token = operation.token().clone();
    let router = state.router.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        let _operation = operation;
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

#[cfg(not(target_os = "android"))]
fn startup_archive() -> Option<String> {
    std::env::args_os().skip(1).map(PathBuf::from).find_map(|p| {
        if p.is_file() && fluxzip_core::detect_format_from_path(&p) != ArchiveFormat::Unknown {
            p.canonicalize().ok().map(|p|p.to_string_lossy().into_owned())
        } else {None}
    })
}

#[tauri::command]
fn take_startup_archive(state: State<'_, AppState>) -> Option<String> {
    state.startup_archive.lock().ok()?.take()
}

fn map_archive_session_error(error:ArchiveError)->CommandError{
    #[cfg(target_os="linux")]
    if matches!(&error,ArchiveError::InvalidInput(message) if message==archive_vfs::SESSION_CHANGED){
        return CommandError{code:"archive_changed".into(),message:archive_vfs::SESSION_CHANGED.into()}
    }
    map_err(error)
}

#[tauri::command]
fn close_archive_session(window:tauri::WebviewWindow,sessions:State<'_,archive_vfs::ArchiveSessions>,session:String)->bool{
    #[cfg(target_os="linux")]
    {sessions.revoke(window.label(),&session)}
    #[cfg(not(target_os="linux"))]
    {let _=(window,sessions,session);false}
}

#[tauri::command]
async fn archive_vfs_index(app:AppHandle,window:tauri::WebviewWindow,sessions:State<'_,archive_vfs::ArchiveSessions>,state: State<'_, AppState>, path: String, password: Option<String>, request_id:String) -> Result<archive_vfs::ArchiveVfsIndex, CommandError> {
    let router=state.router.clone();
    let token=CancelToken::new();
    #[cfg(target_os="linux")]
    let ticket=sessions.begin(window.label(),&request_id,token.clone()).map_err(map_archive_session_error)?;
    #[cfg(not(target_os="linux"))]
    let _=(window,sessions);
    let slot=state.preview_cancel.clone();
    {
        let mut guard=slot.lock().map_err(|e|CommandError{code:"error".into(),message:e.to_string()})?;
        if let Some((_,previous))=guard.take(){previous.cancel();}
        *guard=Some((request_id.clone(),token.clone()));
    }
    let result=tauri::async_runtime::spawn_blocking(move||{
        #[cfg(target_os = "android")]
        android::validate_direct_file_path(&app,Path::new(&path))?;
        #[cfg(not(target_os = "android"))] let _=app;
        #[cfg(target_os="linux")]
        {ticket.index(&router,Path::new(&path),password.as_deref(),&token)}
        #[cfg(not(target_os="linux"))]
        {archive_vfs::list_archive_vfs(&router,Path::new(&path),password.as_deref(),&token)}
    }).await;
    if let Ok(mut guard)=slot.lock(){if guard.as_ref().is_some_and(|(id,_)|id==&request_id){*guard=None;}}
    result.map_err(|e|CommandError{code:"error".into(),message:e.to_string()})?.map_err(map_archive_session_error)
}

#[tauri::command]
async fn quick_look(app:AppHandle,window:tauri::WebviewWindow,sessions:State<'_,archive_vfs::ArchiveSessions>,state: State<'_, AppState>, path: String, entry: Option<String>, password: Option<String>, request_id:String,archive_session:Option<String>) -> Result<archive_vfs::FilePreview, CommandError> {
    let router=state.router.clone();
    let token=CancelToken::new();
    #[cfg(target_os="linux")]
    let ticket=if entry.is_some(){
        let id=archive_session.as_deref().ok_or_else(||CommandError{code:"archive_changed".into(),message:archive_vfs::SESSION_CHANGED.into()})?;
        Some(sessions.acquire(window.label(),id,Path::new(&path),&request_id,token.clone()).map_err(map_archive_session_error)?)
    }else{None};
    #[cfg(not(target_os="linux"))]
    let _=(window,sessions,archive_session);
    let slot=state.preview_cancel.clone();
    {
        let mut guard=slot.lock().map_err(|e|CommandError{code:"error".into(),message:e.to_string()})?;
        if let Some((_,previous))=guard.take(){previous.cancel();}
        *guard=Some((request_id.clone(),token.clone()));
    }
    let result=tauri::async_runtime::spawn_blocking(move||{
        #[cfg(target_os = "android")]
        {
            if Path::new(&path).starts_with("tree")&&entry.is_none(){return android::preview_saf_file(&app,Path::new(&path),&token);}
            android::validate_direct_file_path(&app,Path::new(&path))?;
        }
        #[cfg(not(target_os = "android"))] let _=app;
        match entry {
            Some(entry)=>{
                #[cfg(target_os="linux")]
                {ticket.ok_or_else(||ArchiveError::InvalidInput(archive_vfs::SESSION_CHANGED.into()))?.preview(&router,&entry,password.as_deref(),&token)}
                #[cfg(not(target_os="linux"))]
                {archive_vfs::preview_archive_entry(&router,Path::new(&path),&entry,password.as_deref(),&token)}
            },
            None=>archive_vfs::preview_file(Path::new(&path),&token),
        }
    }).await;
    if let Ok(mut guard)=slot.lock(){if guard.as_ref().is_some_and(|(id,_)|id==&request_id){*guard=None;}}
    result.map_err(|e|CommandError{code:"error".into(),message:e.to_string()})?.map_err(map_archive_session_error)
}

#[tauri::command]
async fn sqlite_preview_page(bytes:Vec<u8>,table:Option<String>,offset:usize)->Result<sqlite_preview::SqlitePage,String>{
    // Existing preview returns a bounded standalone snapshot; validate IPC too.
    if bytes.len()>sqlite_preview::MAX_DB_BYTES{return Err("SQLite preview supports snapshots up to 4 MiB.".into())}
    tauri::async_runtime::spawn_blocking(move||sqlite_preview::preview_sqlite(&bytes,table.as_deref(),offset))
        .await.map_err(|e|e.to_string())?
}

#[tauri::command]
fn cancel_preview(state: State<'_, AppState>, request_id:String) {
    if let Ok(guard)=state.preview_cancel.lock() {if let Some((id,token))=guard.as_ref(){if id==&request_id{token.cancel();}}}
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "android")]
    let state = AppState {
        router: FluxZipRouter::new(),
        jobs: jobs_dispatch::JobDispatch::default(),
        active_cancel: Arc::new(Mutex::new(None)),
        preview_cancel: Arc::new(Mutex::new(None)),
        startup_archive: Mutex::new(None),
        file_paused: Arc::new(AtomicBool::new(false)),
    };

    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(tauri_plugin_android_fs::init())
        .plugin(android::storage_plugin())
        .setup(|app| {
            android::clean(app.handle());
            android::clean_shares(app.handle());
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
        app.manage(AppState { router, jobs: jobs_dispatch::JobDispatch::default(), active_cancel: Arc::new(Mutex::new(None)),preview_cancel: Arc::new(Mutex::new(None)),startup_archive: Mutex::new(startup_archive()),file_paused: Arc::new(AtomicBool::new(false)) });
        Ok(())
    });
    #[cfg(all(target_os="linux",feature="webdav-review"))]
    let builder=builder.manage(webdav_jobs_ipc::WebDavState::default());
    builder
        .manage(image_resize_commands::ImageResizeState::default())
        .manage(virtual_folder_commands::VirtualFolderState::default())
        .manage(image_pdf_commands::ImagePdfState::default())
        .manage(duplicate_commands::DuplicateScanControl::default())
        .manage(advanced_search_commands::AdvancedSearchControl::default())
        .manage(archive_vfs::ArchiveSessions::default())
        .manage(iso_view_commands::IsoViewControl::default())
        .manage(clean_disk_commands::CleanDiskControl::default())
        .manage(fluxprotect_commands::FluxProtectControl::default())
        .manage(pdf_page_commands::PdfPageControl::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            fluxprotect_commands::run_fluxprotect,
            pdf_page_commands::pdf_page_worker_available,
            pdf_page_commands::run_pdf_pages,
            pdf_page_commands::cancel_pdf_pages,
            fluxprotect_commands::cancel_fluxprotect,
            disk_image_commands::inspect_selected_disk_image,
            get_system_info,
            get_hardware_usage,
            pick_documents,
            get_storage_access,
            get_android_palette,
            request_storage_access,
            clear_staged_inputs,
            browse_files,
            duplicate_commands::begin_duplicate_selection,
            duplicate_commands::pick_duplicate_folder,
            duplicate_commands::clear_duplicate_selection,
            duplicate_commands::revoke_duplicate_selection,
            duplicate_commands::scan_duplicates,
            duplicate_commands::cancel_duplicate_scan,
            advanced_search_commands::begin_search_selection,
            advanced_search_commands::pick_search_folder,
            advanced_search_commands::revoke_search_selection,
            advanced_search_commands::search_local_files,
            advanced_search_commands::cancel_search_scan,
            clean_disk_commands::clean_disk_roots,
            clean_disk_commands::begin_clean_disk_selection,
            clean_disk_commands::pick_clean_disk_folder,
            clean_disk_commands::clear_clean_disk_selection,
            clean_disk_commands::revoke_clean_disk_selection,
            clean_disk_commands::scan_clean_disk,
            clean_disk_commands::cancel_clean_disk_scan,
            clean_web_commands::clean_web_detect,
            list_quick_locations,
            virtual_folder_commands::virtual_folder_list,
            virtual_folder_commands::virtual_folder_attach,
            virtual_folder_commands::virtual_folder_reconnect,
            virtual_folder_commands::virtual_folder_detach,
            virtual_folder_commands::virtual_folder_root,
            virtual_folder_commands::virtual_folder_child,
            virtual_folder_commands::virtual_folder_up,
            share_file,
            iso_action,
            manage_file,
            batch_rename_files,
            image_pdf_commands::images_to_pdf_native,
            image_pdf_commands::cancel_image_pdf,
            page_png_commands::save_rendered_page_png,
            image_resize_commands::prepare_image_resize,
            image_resize_commands::preview_image_resize,
            image_resize_commands::run_image_resize,
            image_resize_commands::cancel_image_resize,
            image_resize_commands::close_image_resize,
            pause_file_operation,
            archive_vfs_index,
            close_archive_session,
            iso_view_commands::open_selected_iso,
            iso_view_commands::preview_selected_iso,
            iso_view_commands::cancel_selected_iso,
            iso_view_commands::close_selected_iso,
            quick_look,
            sqlite_preview_page,
            cancel_preview,
            take_startup_archive,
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
            jobs_ipc::pick_copy_job,
            jobs_ipc::run_copy_job,
            jobs_ipc::list_copy_jobs,
            jobs_ipc::snapshot_copy_job,
            jobs_ipc::pause_copy_job,
            jobs_ipc::cancel_copy_job,
            jobs_ipc::forget_copy_job,
            #[cfg(all(target_os = "linux", feature = "download-review"))]
            download_jobs_ipc::pick_download_job,
            #[cfg(all(target_os = "linux", feature = "download-review"))]
            download_jobs_ipc::run_download_job,
            #[cfg(all(target_os = "linux", feature = "download-review"))]
            download_jobs_ipc::list_download_jobs,
            #[cfg(all(target_os = "linux", feature = "download-review"))]
            download_jobs_ipc::snapshot_download_job,
            #[cfg(all(target_os = "linux", feature = "download-review"))]
            download_jobs_ipc::cancel_download_job,
            #[cfg(all(target_os = "linux", feature = "download-review"))]
            download_jobs_ipc::forget_download_job,
            #[cfg(all(target_os="linux",feature="webdav-review"))]
            webdav_jobs_ipc::list_webdav_endpoint,
            #[cfg(all(target_os="linux",feature="webdav-review"))]
            webdav_jobs_ipc::pick_webdav_job,
            #[cfg(all(target_os="linux",feature="webdav-review"))]
            webdav_jobs_ipc::close_webdav_session,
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
        let _reservation = state.jobs.reserve_legacy().map_err(|e| jobs_ipc::dispatch_error(e).message)?;
        let guard = state.active_cancel.lock().map_err(|e| e.to_string())?;
        if guard.is_some() { return Err("An archive operation is active".into()); }
        android::clean(&app);
    }
    #[cfg(not(target_os = "android"))]
    let _ = (app, state);
    Ok(())
}

#[tauri::command]
async fn batch_rename_files(app:AppHandle,state:State<'_,AppState>,changes:Vec<(String,String)>)->Result<Vec<String>,CommandError>{
    let operation = state.jobs.reserve_legacy_operation(state.active_cancel.clone(), None)
        .map_err(jobs_ipc::dispatch_error)?;
    let token=operation.token().clone();
    let result=tauri::async_runtime::spawn_blocking(move||{
        let _operation = operation;
        let mapped:Vec<(PathBuf,String)>=changes.into_iter().map(|(p,n)|(PathBuf::from(p),n)).collect();
        #[cfg(target_os = "android")]
        for (path,_) in &mapped { android::validate_direct_mutation(&app,path)?; }
        #[cfg(not(target_os = "android"))] let _=app;
        file_manager::batch_rename(&mapped,&token).map(|paths|paths.into_iter().map(|p|p.to_string_lossy().into_owned()).collect())
    }).await;
    result.map_err(|e|CommandError{code:"error".into(),message:e.to_string()})?.map_err(map_err)
}
#[tauri::command]
fn pause_file_operation(state:State<'_,AppState>,paused:bool){state.file_paused.store(paused,Ordering::Relaxed);}

#[tauri::command]
async fn manage_file(app: AppHandle, state: State<'_,AppState>, action: String, path: String, destination: Option<String>, name: Option<String>, policy: Option<String>) -> Result<Option<String>, CommandError> {
    let operation = state.jobs.reserve_legacy_operation(state.active_cancel.clone(), Some(state.file_paused.clone()))
        .map_err(jobs_ipc::dispatch_error)?;
    let token=operation.token().clone();
    let worker_pause=state.file_paused.clone();
    let result=tauri::async_runtime::spawn_blocking(move || {
        let _operation = operation;
        let start=std::time::Instant::now();
        let cb=|done:u64,total:u64|{
            while worker_pause.load(Ordering::Relaxed)&&!token.is_cancelled(){std::thread::sleep(std::time::Duration::from_millis(50));}
            let speed=done as f64/start.elapsed().as_secs_f64().max(0.001);
            let _=app.emit("fluxzip:file-progress",serde_json::json!({"done":done,"total":total,"speed":speed}));
        };
        let result = (|| -> fluxzip_core::Result<Option<PathBuf>> {
            let path=Path::new(&path);
            let name=name.as_deref().unwrap_or("");
            #[cfg(target_os = "android")]
            {
                let target=destination.as_deref().map(Path::new);
                if path.starts_with("tree") {
                    if target.is_some_and(|p|!p.starts_with("tree")){return Err(fluxzip_core::ArchiveError::Unsupported("Choose a destination in the system file picker".into()));}
                    return android::manage_saf(&app,&action,path,target,name,policy.as_deref().unwrap_or("error"),&token,Some(&cb));
                }
                if action.starts_with("create_"){android::validate_direct_file_path(&app,path)?;}else{android::validate_direct_mutation(&app,path)?;}
                if let Some(target)=target{android::validate_direct_file_path(&app,target)?;}
            }
            match action.as_str() {
                "create_file" | "create_folder" => file_manager::create(path,name,action=="create_folder").map(Some),
                "delete" => file_manager::delete_file(path).map(|_|None),
                "delete_confirmed" => file_manager::delete_confirmed(path).map(|_|None),
                "rename" => {
                    let parent=path.parent().ok_or_else(||fluxzip_core::ArchiveError::InvalidInput("Choose a file".into()))?;
                    file_manager::transfer_with_progress(path,parent,Some(name),true,"error",&token,Some(&cb))
                },
                "copy" | "move" => file_manager::transfer_with_progress(path,Path::new(destination.as_deref().unwrap_or("")),None,action=="move",policy.as_deref().unwrap_or("error"),&token,Some(&cb)),
                _=>Err(fluxzip_core::ArchiveError::InvalidInput("Unknown file action".into())),
            }
        })().map_err(map_err)?;
        Ok(result.map(|p|p.to_string_lossy().into_owned()))
    }).await;
    result.map_err(|e|CommandError{code:"error".into(), message:e.to_string()})?
}

#[tauri::command]
async fn list_quick_locations(app: AppHandle) -> Result<Vec<quick_locations::QuickLocation>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "android")]
        { android::quick_locations(&app).map_err(|e| e.to_string()) }
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        { Ok(quick_locations::desktop(&app)) }
        #[cfg(not(any(target_os = "android", target_os = "linux", target_os = "windows", target_os = "macos")))]
        { let _ = app; Ok(vec![]) }
    }).await.map_err(|e| e.to_string())?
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
                Some("music") => app.path().audio_dir().map_err(|e| e.to_string())?,
                Some("videos") => app.path().video_dir().map_err(|e| e.to_string())?,
                Some(p) => PathBuf::from(p),
            };
            // Read only the chosen ordinary directory. Do not interrogate all
            // drives or recursively count children of the selected folder.
            let listing=desktop_browse::read_directory(&dir).map_err(|e|e.to_string())?;
            let entries=listing.entries.into_iter().map(|entry|InputSummary {
                path:entry.path, name:entry.name, is_dir:entry.is_dir,
                size_bytes:entry.size, file_count:0,
                modified:entry.modified.map(|time|chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339()),
                child_count:None,
            }).collect();
            let dir=listing.directory;
            let parent=dir.parent().map(Path::to_owned);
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

// Android mobile list uses a bounded immediate child count; desktop does not.
#[cfg(target_os = "android")]
fn children_count(path: &Path) -> Option<u64> {
    let mut count = 0u64;
    for child in fs::read_dir(path).ok()? {
        child.ok()?;
        count += 1;
        if count > 1_000 { return None; }
    }
    Some(count)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HardwareUsage {
    cpu_total_percent: Option<f32>,
    core_percents: Vec<f32>,
    gpu_percent: Option<f32>,
    gpu_source: Option<String>,
    source: String,
}

#[cfg(target_os = "linux")]
fn read_proc_stat_totals() -> Vec<(u64, u64)> {
    let Ok(content) = fs::read_to_string("/proc/stat") else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in content.lines() {
        let Some(rest) = line.strip_prefix("cpu") else {
            continue;
        };
        if !rest.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let nums: Vec<u64> = rest
            .split_whitespace()
            .skip(1)
            .take(8)
            .filter_map(|s| s.parse().ok())
            .collect();
        if nums.len() >= 4 {
            let total: u64 = nums.iter().sum();
            let idle = nums[3].saturating_add(nums.get(4).copied().unwrap_or(0));
            rows.push((total, idle));
        }
    }
    rows
}

#[cfg(target_os = "linux")]
fn read_linux_gpu_busy() -> (Option<f32>, Option<String>) {
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return (None, None);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let busy_path = entry.path().join("device/gpu_busy_percent");
        if let Ok(raw) = fs::read_to_string(&busy_path) {
            if let Ok(val) = raw.trim().parse::<f32>() {
                return (Some(val.clamp(0.0, 100.0)), Some(format!("drm:{name}")));
            }
        }
    }
    (None, None)
}

#[tauri::command]
fn get_hardware_usage() -> HardwareUsage {
    #[cfg(target_os = "linux")]
    {
        use std::sync::OnceLock;
        static PREV: OnceLock<Mutex<Vec<(u64, u64)>>> = OnceLock::new();
        let current = read_proc_stat_totals();
        let (gpu_percent, gpu_source) = read_linux_gpu_busy();
        let lock = PREV.get_or_init(|| Mutex::new(Vec::new()));
        let mut prev = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut core_percents = Vec::with_capacity(current.len());
        if prev.len() == current.len() && !current.is_empty() {
            for (&(pt, pi), &(ct, ci)) in prev.iter().zip(current.iter()) {
                let dt = ct.saturating_sub(pt);
                let di = ci.saturating_sub(pi);
                let pct = if dt > 0 {
                    ((dt.saturating_sub(di)) as f32 / dt as f32 * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                core_percents.push(pct);
            }
        }
        *prev = current;
        let cpu_total_percent = if core_percents.is_empty() {
            None
        } else {
            Some(core_percents.iter().sum::<f32>() / core_percents.len() as f32)
        };
        HardwareUsage {
            cpu_total_percent,
            core_percents,
            gpu_percent,
            gpu_source,
            source: "linux-proc-stat".into(),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        HardwareUsage {
            cpu_total_percent: None,
            core_percents: Vec::new(),
            gpu_percent: None,
            gpu_source: None,
            source: "unavailable".into(),
        }
    }
}

