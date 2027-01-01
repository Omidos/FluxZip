//! One-shot native PDF page operation. No renderer path, executable,
//! credentials, file bytes, or output names cross this IPC boundary.
use crate::{AppState,CommandError};
use tauri::{State,WebviewWindow};
fn error(code:&str,message:&str)->CommandError{CommandError{code:code.into(),message:message.into()}}
fn owner(window:&WebviewWindow)->Result<(),CommandError>{
 if window.label()=="main"{Ok(())}else{Err(error("invalid_input","PDF page operation not available"))}
}
#[cfg(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker"))]
mod linux{
 use super::*;
 use crate::{fluxprotect::Control,fluxprotect_commands::FluxProtectControl,jobs::JobError,jobs_dispatch::LegacyReservation,pdf_page_selection::{self,Selection}};
 use fluxzip_core::{ArchiveError,CancelToken};
 use tauri_plugin_dialog::{DialogExt,FilePath,MessageDialogButtons,MessageDialogResult};
 #[derive(Clone,Default)]
 pub struct PdfPageControl(FluxProtectControl);
 impl PdfPageControl{pub fn cancel(&self,id:&str)->Result<bool,CommandError>{self.0.cancel(id)}}
 struct Gate<'a>(&'a LegacyReservation);
 impl Control for Gate<'_>{
  fn token(&self)->&CancelToken{self.0.token()}
  fn begin_commit(&self)->fluxzip_core::Result<()>{self.0.begin_verified_commit().map_err(|e|if e==JobError::Cancelled{ArchiveError::Cancelled}else{ArchiveError::InvalidInput("Commit not permitted".into())})}
 }
 fn map(e:ArchiveError)->CommandError{
  match e{ArchiveError::Cancelled=>error("cancelled","PDF operation cancelled"),ArchiveError::AlreadyExists(_)=>error("already_exists","Choose a new PDF name"),
   _=>error("unsupported","PDF operation could not complete safely; check supported PDF format, size, selected paths and sandbox. No overwrite attempted.")}
 }
 fn local(path:FilePath)->Result<std::path::PathBuf,CommandError>{match path{FilePath::Path(p)=>Ok(p),_=>Err(error("invalid_input","Choose a local file"))}}
 #[derive(serde::Serialize)]
 #[serde(rename_all="camelCase")]
 pub struct Outcome{pub directory_synced:bool}
 pub async fn run(window:WebviewWindow,state:State<'_,AppState>,control:State<'_,PdfPageControl>,id:String,range_specs:Vec<String>,swedish:bool)->Result<Option<Outcome>,CommandError>{
  if id.len()!=36||!id.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-'){return Err(error("invalid_input","Invalid PDF request"))}
  let ranges=pdf_page_selection::ranges(&range_specs).map_err(map)?;
  let jobs=state.jobs.clone();let control=control.inner().clone();
  // Same job registry and pre-dispatch cancellation tombstone logic as
  // FluxProtect, but an independent state instance/opaque nonce namespace.
  let selection=jobs.begin_selection("main").map_err(crate::jobs_ipc::dispatch_error)?;
  let mut lease=jobs.reserve_legacy().map_err(crate::jobs_ipc::dispatch_error)?;
  let active=control.0.start(&id,&lease)?;
  tauri::async_runtime::spawn_blocking(move||{
   let _selection=selection;let _active=active;
   let cancelled=||error("cancelled","PDF operation cancelled");
   if lease.token().is_cancelled(){return Err(cancelled())}
   let mut selection=Selection::new();let count=ranges.len();
   for (index,pages) in ranges.into_iter().enumerate(){
    if lease.token().is_cancelled(){return Err(cancelled())}
    let title=format!("{} {} / {}",if swedish{"Välj PDF"}else{"Choose PDF"},index+1,count);
    let Some(source)=window.dialog().file().set_parent(&window).set_title(title).add_filter("PDF",&["pdf"]).blocking_pick_file()else{return Ok(None)};
    selection.push(local(source)?,pages,lease.token()).map_err(map)?;
   }
   if lease.token().is_cancelled(){return Err(cancelled())}
   let Some(destination)=window.dialog().file().set_parent(&window).set_title(if swedish{"Välj NY PDF-fil"}else{"Choose NEW PDF file"}).add_filter("PDF",&["pdf"]).blocking_save_file()else{return Ok(None)};
   let prepared=selection.prepare(&local(destination)?).map_err(map)?;
   if lease.token().is_cancelled(){return Err(cancelled())}
   let confirmation=window.dialog().message(prepared.confirmation(swedish).map_err(map)?).title("PDF").parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show_with_result();
   if confirmation!=MessageDialogResult::Ok{return Ok(None)}
   if lease.token().is_cancelled(){return Err(cancelled())}
   match prepared.execute(&Gate(&lease)){
    Ok(synced)=>{lease.finish_verified_success().map_err(|_|error("state_error","Output published but completion state could not be recorded"))?;Ok(Some(Outcome{directory_synced:synced}))}
    Err(e)=>{if matches!(e,ArchiveError::Cancelled){let _=lease.finish_verified_cancelled();}Err(map(e))}
   }
  }).await.map_err(|_|error("error","PDF worker interrupted"))?
 }
 #[cfg(test)]mod tests{
  use super::*;
  #[test]fn page_nonce_is_distinct_from_backup_and_registered_before_worker(){
   let jobs=crate::jobs_dispatch::JobDispatch::default();
   let page=PdfPageControl::default();let backup=FluxProtectControl::default();
   let id="00000000-0000-4000-8000-000000000000";let lease=jobs.reserve_legacy().unwrap();
   let _active=page.0.start(id,&lease).unwrap();
   assert!(!backup.cancel(id).unwrap());assert!(!lease.token().is_cancelled());assert!(jobs.reserve_legacy().is_err());
   assert!(page.cancel(id).unwrap());assert!(lease.token().is_cancelled());
  }
 }
}
#[cfg(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker"))]
pub use linux::{PdfPageControl,Outcome};
#[cfg(not(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker")))]
#[derive(Default)]pub struct PdfPageControl;
#[cfg(not(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker")))]
#[derive(serde::Serialize)]pub struct Outcome;
#[tauri::command]
pub async fn pdf_page_worker_available(window:WebviewWindow)->Result<bool,CommandError>{
 owner(&window)?;
 #[cfg(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker"))]
 {tauri::async_runtime::spawn_blocking(crate::pdf_page_selection::worker_available).await.map_err(|_|error("error","PDF worker unavailable"))}
 #[cfg(not(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker")))]
 {Ok(false)}
}
#[tauri::command]
pub async fn run_pdf_pages(window:WebviewWindow,state:State<'_,AppState>,control:State<'_,PdfPageControl>,id:String,range_specs:Vec<String>,swedish:bool)->Result<Option<Outcome>,CommandError>{
 owner(&window)?;
 #[cfg(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker"))]
 {linux::run(window,state,control,id,range_specs,swedish).await}
 #[cfg(not(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker")))]
 {let _=(state,control,id,range_specs,swedish);Err(error("unsupported","PDF page worker is not enabled"))}
}
#[tauri::command]
pub fn cancel_pdf_pages(window:WebviewWindow,control:State<'_,PdfPageControl>,id:String)->Result<bool,CommandError>{
 owner(&window)?;
 #[cfg(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker"))]
 {control.cancel(&id)}
 #[cfg(not(all(target_os="linux",target_arch="x86_64",feature="pdf-page-worker")))]
 {let _=(control,id);Ok(false)}
}
