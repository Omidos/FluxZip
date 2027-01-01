//! Deliberately opt-in Linux review commands. Default product builds and
//! all other platforms have no download IPC. No automatic fetch.
use crate::{AppState,CommandError};
use crate::download_engine::{DownloadError,Source,linux_target::LinuxTarget};
use crate::jobs::{JobError,JobSnapshot};
use crate::jobs_dispatch::{DownloadDispatchError,DownloadReceipt};
use tauri::{State,WebviewWindow};
use tauri_plugin_dialog::{DialogExt,FilePath,MessageDialogButtons,MessageDialogResult};

fn error(code:&str,message:impl Into<String>)->CommandError{
    CommandError{code:code.into(),message:message.into()}
}
pub(super) fn dispatch_error(e:DownloadDispatchError)->CommandError{
    match e{
        DownloadDispatchError::Unavailable=>error("invalid_input","Download job unavailable"),
        DownloadDispatchError::Registry(JobError::Busy)=>error("busy","Another operation reserves the destination; retry the queued job"),
        DownloadDispatchError::Registry(JobError::TooLate)=>error("too_late","Download already committing or complete"),
        DownloadDispatchError::Registry(JobError::Cancelled)|DownloadDispatchError::Engine(DownloadError::Cancelled)=>error("cancelled","Download cancelled"),
        DownloadDispatchError::Registry(JobError::StaleResources)=>error("invalid_input","Destination changed; confirm a new download"),
        DownloadDispatchError::Registry(JobError::Capacity)=>error("busy","Clear completed jobs before adding more"),
        DownloadDispatchError::Registry(_)=>error("error","Download registry unavailable"),
        DownloadDispatchError::Engine(e)=>error("error",e.to_string()),
    }
}
fn owner(window:&WebviewWindow)->Result<String,CommandError>{
    if window.label()!="main"{return Err(error("invalid_input","Download job unavailable"))}
    Ok(window.label().to_owned())
}
/// URL is explicitly user-entered; no background requests. No path, token,
/// headers, credentials, filename or conflict policy accepted from JSON.
#[tauri::command]
pub async fn pick_download_job(window:WebviewWindow,state:State<'_,AppState>,url:String)->Result<Option<JobSnapshot>,CommandError>{
    let owner=owner(&window)?;
    let source=Source::https(&url).map_err(|e|error("invalid_input",e.to_string()))?;
    let dispatch=state.jobs.clone();
    tauri::async_runtime::spawn_blocking(move||{
        let selection=dispatch.begin_selection(&owner).map_err(crate::jobs_ipc::dispatch_error)?;
        let picked=window.dialog().file().set_parent(&window)
            .set_title("Choose where to save this download").blocking_save_file();
        let Some(picked)=picked else{return Ok(None)};
        let FilePath::Path(path)=picked else{return Err(error("invalid_input","Choose a local filesystem file"))};
        let destination=format!("{path:?}");
        if destination.chars().count()>1024{return Err(error("invalid_input","Selected path too long to confirm"))}
        let target=LinuxTarget::from_native_selection(&path).map_err(|e|error("invalid_input",e.to_string()))?;
        let confirmation_url=source.as_str().to_owned();
        let prepared=dispatch.prepare_selected_download(&selection,source,target).map_err(dispatch_error)?;
        // Native dialog binds exact normalized URL and chosen target. The
        // engine will deny local/private resolved addresses. No DNS before OK.
        let confirmation=window.dialog().message(format!(
            "Download from this public HTTPS address?\n\n{}\n\nSave as:\n{}\n\nExisting files will not be replaced. No credentials or cookies are sent. Local/private addresses and redirects are blocked.",
            confirmation_url,destination))
            .title("Confirm FluxFiles download")
            .parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show_with_result();
        if confirmation!=MessageDialogResult::Ok{return Ok(None)}
        dispatch.confirm_selected_download(&selection,prepared).map(Some).map_err(dispatch_error)
    }).await.map_err(|_|error("error","Download picker worker stopped"))?
}
#[tauri::command]
pub async fn run_download_job(window:WebviewWindow,state:State<'_,AppState>,id:String)->Result<DownloadReceipt,CommandError>{
    let owner=owner(&window)?;
    let dispatch=state.jobs.clone();
    // Reqwest blocking client, sealed target and registry lease stay inside
    // worker even if the outer IPC future is dropped.
    tauri::async_runtime::spawn_blocking(move||dispatch.run_download(&owner,&id).map_err(dispatch_error))
        .await.map_err(|_|error("error","Download worker stopped"))?
}
#[tauri::command]
pub fn list_download_jobs(window:WebviewWindow,state:State<'_,AppState>)->Result<Vec<JobSnapshot>,CommandError>{
    let owner=owner(&window)?;
    state.jobs.list_downloads(&owner).map_err(dispatch_error)
}
#[tauri::command]
pub fn snapshot_download_job(window:WebviewWindow,state:State<'_,AppState>,id:String)->Result<JobSnapshot,CommandError>{
    state.jobs.snapshot_download(&owner(&window)?,&id).map_err(dispatch_error)
}
#[tauri::command]
pub fn cancel_download_job(window:WebviewWindow,state:State<'_,AppState>,id:String)->Result<JobSnapshot,CommandError>{
    state.jobs.cancel_download(&owner(&window)?,&id).map_err(dispatch_error)
}
#[tauri::command]
pub fn forget_download_job(window:WebviewWindow,state:State<'_,AppState>,id:String)->Result<(),CommandError>{
    state.jobs.forget_download(&owner(&window)?,&id).map_err(dispatch_error)
}
