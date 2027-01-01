//! Opt-in Linux read-only NAS review. No raw target path, credentials or
//! network fetch from a renderer without specific native confirmation.
use crate::{AppState,CommandError,download_engine::linux_target::LinuxTarget,jobs::JobSnapshot,webdav_engine::{EndpointDraft,ReviewSession,Listing}};
use crate::download_jobs_ipc::dispatch_error;
use std::sync::{Arc,Mutex};
use tauri::{State,WebviewWindow};
use tauri_plugin_dialog::{DialogExt,FilePath,MessageDialogButtons,MessageDialogResult};
#[derive(Default)]pub(crate) struct WebDavState(Arc<Mutex<ReviewSession>>);
fn err(code:&str,message:&str)->CommandError{CommandError{code:code.into(),message:message.into()}}
fn owner(window:&WebviewWindow)->Result<String,CommandError>{if window.label()!="main"{return Err(err("invalid_input","WebDAV session unavailable"))}Ok(window.label().to_owned())}
fn review_error(_e:crate::webdav_engine::Error)->CommandError{err("error","WebDAV operation could not complete safely")}
fn opaque(id:&str)->bool{id.len()==32&&id.bytes().all(|b|b.is_ascii_hexdigit())}
#[tauri::command]
pub async fn list_webdav_endpoint(window:WebviewWindow,state:State<'_,AppState>,review:State<'_,WebDavState>,url:String,address:String)->Result<Option<Listing>,CommandError>{
 let owner=owner(&window)?;let draft=EndpointDraft::parse_https(&url,&address).map_err(|_|err("invalid_input","Enter HTTPS collection and explicit private NAS IP"))?;
 let dispatch=state.jobs.clone();let session=review.0.clone();tauri::async_runtime::spawn_blocking(move||{
  let _selection=dispatch.begin_selection(&owner).map_err(crate::jobs_ipc::dispatch_error)?;
  let approved=window.dialog().message(draft.confirmation()).title("Confirm read-only private NAS").parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show_with_result();
  if approved!=MessageDialogResult::Ok{return Ok(None)}
  let endpoint=draft.authorize_after_native_confirmation().map_err(review_error)?;
  let mut session=session.lock().map_err(|_|err("error","WebDAV session unavailable"))?;
  session.list_confirmed(&owner,endpoint).map(Some).map_err(review_error)
 }).await.map_err(|_|err("error","WebDAV worker stopped"))?
}
#[tauri::command]
pub async fn pick_webdav_job(window:WebviewWindow,state:State<'_,AppState>,review:State<'_,WebDavState>,session:String,entry:String)->Result<Option<JobSnapshot>,CommandError>{
 let owner=owner(&window)?;if !opaque(&session)||!opaque(&entry){return Err(err("invalid_input","WebDAV item unavailable"))}
 let dispatch=state.jobs.clone();let sessions=review.0.clone();tauri::async_runtime::spawn_blocking(move||{
  let selection=dispatch.begin_selection(&owner).map_err(crate::jobs_ipc::dispatch_error)?;
  let item=sessions.lock().map_err(|_|err("error","WebDAV session unavailable"))?.select(&owner,&session,&entry).map_err(review_error)?;
  let Some(picked)=window.dialog().file().set_parent(&window).set_title("Choose where to save selected WebDAV file").blocking_save_file() else{return Ok(None)};
  let FilePath::Path(path)=picked else{return Err(err("invalid_input","Choose a local filesystem file"))};
  let destination=format!("{path:?}");if destination.chars().count()>1024{return Err(err("invalid_input","Selected path too long to confirm"))}
  let source=item.confirmation_source().to_owned();if source.len()>2048{return Err(err("invalid_input","Source address too long to confirm"))}
  let bytes=item.size().ok_or_else(||err("invalid_input","Unknown WebDAV length"))?;
  let address=item.confirmation_address();
  let target=LinuxTarget::from_native_selection(&path).map_err(|_|err("invalid_input","Choose a new local file"))?;
  let prepared=dispatch.prepare_selected_webdav(&selection,item,target).map_err(dispatch_error)?;
  let approved=window.dialog().message(format!("Download selected WebDAV file?\n\n{}\nPinned NAS: {}\n{} bytes\n\nSave as:\n{}\n\nNo file will be replaced. Start manually from the download queue.",source,address,bytes,destination)).title("Confirm WebDAV file download").parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show_with_result();
  if approved!=MessageDialogResult::Ok{return Ok(None)}
  dispatch.confirm_selected_download(&selection,prepared).map(Some).map_err(dispatch_error)
 }).await.map_err(|_|err("error","WebDAV picker stopped"))?
}
#[tauri::command]
pub async fn close_webdav_session(window:WebviewWindow,review:State<'_,WebDavState>,session:String)->Result<(),CommandError>{
 let owner=owner(&window)?;if !opaque(&session){return Err(err("invalid_input","WebDAV session unavailable"))}let review=review.0.clone();
 tauri::async_runtime::spawn_blocking(move||review.lock().map_err(|_|err("error","WebDAV session unavailable"))?.close(&owner,&session).map_err(review_error)).await.map_err(|_|err("error","WebDAV worker stopped"))?
}
