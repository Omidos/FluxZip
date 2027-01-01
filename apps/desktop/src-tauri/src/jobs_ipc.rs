//! Draft native IPC adapter for reviewed JobDispatch. Do not expose until
//! this exact native wiring is built and reviewed on Windows/Linux.
use crate::{AppState, CommandError, map_err};
use crate::file_manager::CopyJobError;
use crate::jobs::{JobError, JobSnapshot};
use crate::jobs_dispatch::DispatchError;
use tauri::{State, WebviewWindow};

fn error(code: &str, message: impl Into<String>) -> CommandError {
    CommandError { code: code.into(), message: message.into() }
}

pub(super) fn dispatch_error(error_: DispatchError) -> CommandError {
    fn registry(error_: JobError) -> CommandError {
        match error_ {
            JobError::Busy => error("busy", "Another operation reserves those resources; retry from the queue"),
            JobError::Cancelled => error("cancelled", "Operation cancelled"),
            JobError::TooLate => error("too_late", "The operation is already committing or complete"),
            JobError::StaleResources => error("invalid_input", "A queued resource changed; reconfirm and create a new job"),
            JobError::Missing => error("invalid_input", "Copy job not available"),
            other => error("error", format!("Job registry: {other}")),
        }
    }
    match error_ {
        DispatchError::Registry(e) | DispatchError::Copy(CopyJobError::Job(e)) => registry(e),
        DispatchError::Copy(CopyJobError::File(e)) => map_err(e),
        DispatchError::Unavailable => error("invalid_input", "Copy job not available"),
    }
}

fn trusted_owner(window: &WebviewWindow) -> Result<String, CommandError> {
    // Same existing desktop main-window capability, no Android/SAF or mobile
    // rights extension. Owner is an injected native window, never JSON.
    if cfg!(mobile) { return Err(error("unsupported", "Copy queue is desktop only")); }
    if window.label() != "main" { return Err(error("invalid_input", "Copy job not available")); }
    Ok(window.label().to_owned())
}

fn worker_error(e: impl std::fmt::Display) -> CommandError {
    error("error", e.to_string())
}

/// Native-only one-shot copy preparation. The webview can request a file or
/// folder picker, but cannot supply source/destination paths, a new name, or
/// replacement policy. The only possible operation is a confirmed, non-overwriting
/// copy of the exact native-selected path. Dialog cancellation produces no job.
#[tauri::command]
pub async fn pick_copy_job(window: WebviewWindow, state: State<'_, AppState>,
    kind: String) -> Result<Option<JobSnapshot>, CommandError>
{
    let owner = trusted_owner(&window)?;
    #[cfg(mobile)]
    {
        let _=(state,kind,owner);
        Err(error("unsupported", "Copy queue is desktop only"))
    }
    #[cfg(not(mobile))]
    {
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult, FilePath};
        let dispatch=state.jobs.clone();
        if !matches!(kind.as_str(),"file"|"folder") {
            return Err(error("invalid_input","Choose file or folder"));
        }
        tauri::async_runtime::spawn_blocking(move || {
            let selection=dispatch.begin_selection(&owner).map_err(dispatch_error)?;
            let source_dialog=window.dialog().file().set_parent(&window)
                .set_title("Select the source to copy");
            let source=if kind=="file" {source_dialog.blocking_pick_file()}
                else {source_dialog.blocking_pick_folder()};
            let Some(source)=source else {return Ok(None)};
            let Some(destination)=window.dialog().file().set_parent(&window)
                .set_title("Select the destination folder").blocking_pick_folder()
                else {return Ok(None)};
            let local=|value:FilePath| match value {
                FilePath::Path(path) => Ok(path),
                _ => Err(error("invalid_input","Choose a local filesystem path")),
            };
            let source=local(source)?;
            let destination=local(destination)?;
            let target=destination.join(source.file_name().ok_or_else(||
                error("invalid_input","Choose a non-root source"))?);
            let source_display=format!("{source:?}");
            let target_display=format!("{target:?}");
            if source_display.chars().count()>1024 || target_display.chars().count()>1024 {
                return Err(error("invalid_input","Paths are too long to confirm safely"));
            }
            // Bind private request identities before final confirmation.
            let prepared=dispatch.prepare_selected_copy(&selection,source,destination).map_err(dispatch_error)?;
            let confirmation=window.dialog().message(format!(
                "Copy from:\n{}\n\nTo:\n{}\n\nDo not replace any existing file or folder. Confirm this copy?",
                source_display,target_display))
                .title("Confirm FluxFiles copy")
                .parent(&window)
                .buttons(MessageDialogButtons::OkCancel)
                .blocking_show_with_result();
            if confirmation!=MessageDialogResult::Ok {
                return Ok(None);
            }
            dispatch.confirm_selected_copy(&selection,prepared).map(Some).map_err(dispatch_error)
        }).await.map_err(worker_error)?
    }
}

#[tauri::command]
pub async fn run_copy_job(window: WebviewWindow, state: State<'_, AppState>,
    id: String) -> Result<Option<String>, CommandError>
{
    let owner = trusted_owner(&window)?;
    let dispatch = state.jobs.clone();
    // The LocalCopyJob owns the actual registry lease within spawn_blocking.
    // Dropping the outer async invocation never releases a running worker.
    tauri::async_runtime::spawn_blocking(move || {
        dispatch.run_copy(&owner, &id, None)
            .map(|path| path.map(|p| p.to_string_lossy().into_owned()))
            .map_err(dispatch_error)
    }).await.map_err(worker_error)?
}

#[tauri::command]
pub fn list_copy_jobs(window:WebviewWindow,state:State<'_,AppState>)->Result<Vec<JobSnapshot>,CommandError>{
    let owner=trusted_owner(&window)?;
    state.jobs.list_copies(&owner).map_err(dispatch_error)
}

#[tauri::command]
pub fn snapshot_copy_job(window: WebviewWindow, state: State<'_, AppState>, id: String)
    -> Result<JobSnapshot, CommandError>
{
    let owner = trusted_owner(&window)?;
    state.jobs.snapshot(&owner, &id).map_err(dispatch_error)
}
#[tauri::command]
pub fn pause_copy_job(window: WebviewWindow, state: State<'_, AppState>, id: String, paused: bool)
    -> Result<JobSnapshot, CommandError>
{
    let owner = trusted_owner(&window)?;
    state.jobs.pause(&owner, &id, paused).map_err(dispatch_error)
}
#[tauri::command]
pub fn cancel_copy_job(window: WebviewWindow, state: State<'_, AppState>, id: String)
    -> Result<JobSnapshot, CommandError>
{
    let owner = trusted_owner(&window)?;
    state.jobs.cancel(&owner, &id).map_err(dispatch_error)
}
#[tauri::command]
pub fn forget_copy_job(window: WebviewWindow, state: State<'_, AppState>, id: String)
    -> Result<(), CommandError>
{
    let owner = trusted_owner(&window)?;
    state.jobs.forget_terminal(&owner, &id).map_err(dispatch_error)
}
