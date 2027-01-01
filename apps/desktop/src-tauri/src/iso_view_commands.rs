//! Native-selected ordinary ISO viewer only: no ingress paths from renderer,
//! no extraction, mounting, device, external command or active rendering.
use crate::{AppState,CommandError};use tauri::{State,WebviewWindow};
fn error(code:&str,message:&str)->CommandError{CommandError{code:code.into(),message:message.into()}}
fn owner(window:&WebviewWindow)->Result<(),CommandError>{if window.label()=="main"{Ok(())}else{Err(error("invalid_input","ISO viewer unavailable"))}}
#[cfg(target_os="linux")]
mod linux{
 use super::*;use crate::{archive_vfs::{self,ArchiveSessions,SelectedIso},jobs_dispatch::{LegacyReservation,LegacyCancellation},jobs::JobError};
 use fluxzip_core::ArchiveError;use std::{collections::VecDeque,sync::{Arc,Mutex}};use tauri_plugin_dialog::{DialogExt,FilePath,MessageDialogButtons,MessageDialogResult};
 const PENDING:usize=64;
 fn valid(id:&str)->bool{id.len()==36&&id.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-')}
 #[derive(Default)]struct Inner{active:Option<(String,LegacyCancellation)>,cancelled:VecDeque<String>}
 #[derive(Default,Clone)]pub struct IsoViewControl{inner:Arc<Mutex<Inner>>}
 struct Active{control:IsoViewControl,id:String}
 impl Drop for Active{fn drop(&mut self){if let Ok(mut inner)=self.control.inner.lock(){if inner.active.as_ref().is_some_and(|(active,_)|active==&self.id){inner.active=None}}}}
 impl IsoViewControl{
  fn start(&self,id:&str,lease:&LegacyReservation)->Result<Active,CommandError>{if !valid(id){return Err(error("invalid_input","Invalid ISO request"))}let mut s=self.inner.lock().map_err(|_|error("error","ISO viewer unavailable"))?;if let Some(i)=s.cancelled.iter().position(|v|v==id){s.cancelled.remove(i);return Err(error("cancelled","ISO operation cancelled"))}if s.active.is_some(){return Err(error("busy","Another ISO request is active"))}s.active=Some((id.into(),lease.cancellation()));Ok(Active{control:self.clone(),id:id.into()})}
  pub fn cancel(&self,id:&str)->Result<bool,CommandError>{if !valid(id){return Ok(false)}let mut s=self.inner.lock().map_err(|_|error("error","ISO viewer unavailable"))?;if let Some((_,cap))=s.active.as_ref().filter(|(active,_)|active==id){return match cap.cancel(){Ok(())=>Ok(true),Err(JobError::TooLate)=>Ok(false),Err(_)=>Ok(false)}}if !s.cancelled.iter().any(|v|v==id){if s.cancelled.len()>=PENDING{s.cancelled.pop_front();}s.cancelled.push_back(id.into())}Ok(false)}
 }
 fn map(e:ArchiveError)->CommandError{match e{ArchiveError::Cancelled=>error("cancelled","ISO operation cancelled"),ArchiveError::InvalidInput(ref message) if message==archive_vfs::SESSION_CHANGED=>error("archive_changed",archive_vfs::SESSION_CHANGED),_=>error("unsupported","Could not read the selected ISO or member safely. Only limited primary ISO9660 Level-1 images are supported.")}}
 #[derive(serde::Serialize)]#[serde(rename_all="camelCase")]
 pub struct View{pub name:String,pub image_bytes:u64,pub index:archive_vfs::ArchiveVfsIndex}
 pub async fn open(window:WebviewWindow,state:State<'_,AppState>,sessions:State<'_,ArchiveSessions>,control:State<'_,IsoViewControl>,request_id:String,swedish:bool)->Result<Option<View>,CommandError>{
  let router=state.router.clone();let picker=state.jobs.begin_selection("main").map_err(crate::jobs_ipc::dispatch_error)?;let lease=state.jobs.reserve_legacy().map_err(crate::jobs_ipc::dispatch_error)?;let active=control.start(&request_id,&lease)?;let token=lease.token().clone();let ticket=sessions.begin(window.label(),&request_id,token.clone()).map_err(map)?;
  tauri::async_runtime::spawn_blocking(move||{let (_picker,_active,_lease)=(picker,active,lease);let text=|en:&'static str,sv:&'static str|if swedish{sv}else{en};if token.is_cancelled(){return Err(map(ArchiveError::Cancelled))}
   let Some(picked)=window.dialog().file().set_parent(&window).set_title(text("Select an ordinary local ISO file","Välj en vanlig lokal ISO-fil")).add_filter("ISO9660",&["iso"]).blocking_pick_file()else{return Ok(None)};if token.is_cancelled(){return Err(map(ArchiveError::Cancelled))}
   let FilePath::Path(path)=picked else{return Err(error("invalid_input","Choose an ordinary local file"))};let display=format!("{path:?}");if display.chars().count()>1024{return Err(error("invalid_input","Selected ISO path too long to confirm"))}
   let selected=SelectedIso::pick_native(&path,&token).map_err(map)?;let image_bytes=selected.len();let name=path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();let description=text("Read-only primary ISO9660 Level-1 file browser. List and preview selected members as plain text or hex only. No extraction, writes, device access, mounting, boot or external tools. Unsupported layouts are rejected. Confirm?","Skrivskyddad bläddring i primär ISO9660 nivå 1. Lista och förhandsvisa valda filer enbart som text eller hex. Ingen extrahering, ändring, enhetsåtkomst, montering, start eller externa verktyg. Format utanför stödet avvisas. Bekräfta?");
   let consent=window.dialog().message(format!("{}:\n{}\n{} {}\n\n{}",text("Selected ISO","Vald ISO"),display,image_bytes,text("bytes","byte"),description)).title(text("Authorize ISO browsing","Godkänn ISO-bläddring")).parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show_with_result();if consent!=MessageDialogResult::Ok{return Ok(None)}if token.is_cancelled(){return Err(map(ArchiveError::Cancelled))}
   let index=ticket.index_iso(&router,selected,&token).map_err(map)?;Ok(Some(View{name,image_bytes,index}))
  }).await.map_err(|_|error("error","ISO worker interrupted"))?
 }
 pub async fn preview(window:WebviewWindow,state:State<'_,AppState>,sessions:State<'_,ArchiveSessions>,control:State<'_,IsoViewControl>,session:String,member:String,request_id:String)->Result<archive_vfs::IsoPreview,CommandError>{
  if member.is_empty()||member.len()>255||member.chars().any(char::is_control){return Err(error("invalid_input","Choose one indexed ISO member"))}
  let router=state.router.clone();let lease=state.jobs.reserve_legacy().map_err(crate::jobs_ipc::dispatch_error)?;let active=control.start(&request_id,&lease)?;let token=lease.token().clone();let ticket=sessions.acquire_iso(window.label(),&session,&request_id,token.clone()).map_err(map)?;
  tauri::async_runtime::spawn_blocking(move||{let (_active,_lease)=(active,lease);ticket.preview_iso(&router,&member,&token).map_err(map)}).await.map_err(|_|error("error","ISO preview interrupted"))?
 }
 #[cfg(test)]mod tests{use super::*;
 #[test]fn cancel_before_native_registration_and_scope(){let jobs=crate::jobs_dispatch::JobDispatch::default();let control=IsoViewControl::default();let id="00000000-0000-4000-8000-000000000000";assert!(!control.cancel(id).unwrap());let lease=jobs.reserve_legacy().unwrap();assert!(control.start(id,&lease).is_err());drop(lease);let lease=jobs.reserve_legacy().unwrap();let _active=control.start(id,&lease).unwrap();assert!(!control.cancel("00000000-0000-4000-8000-000000000001").unwrap());assert!(!lease.token().is_cancelled());assert!(control.cancel(id).unwrap());assert!(lease.token().is_cancelled());}
 }
}
#[cfg(target_os="linux")]pub use linux::{IsoViewControl,View};
#[cfg(target_os="linux")]type Preview=crate::archive_vfs::IsoPreview;
#[cfg(not(target_os="linux"))]#[derive(Default)]pub struct IsoViewControl;
#[cfg(not(target_os="linux"))]#[derive(serde::Serialize)]pub struct View;
#[cfg(not(target_os="linux"))]#[derive(serde::Serialize)]pub struct Preview;
#[tauri::command]
pub async fn open_selected_iso(window:WebviewWindow,state:State<'_,AppState>,sessions:State<'_,crate::archive_vfs::ArchiveSessions>,control:State<'_,IsoViewControl>,request_id:String,swedish:bool)->Result<Option<View>,CommandError>{owner(&window)?;#[cfg(target_os="linux")]{linux::open(window,state,sessions,control,request_id,swedish).await}#[cfg(not(target_os="linux"))]{let _=(state,sessions,control,request_id,swedish);Err(error("unsupported","ISO viewer currently Linux only"))}}
#[tauri::command]
pub async fn preview_selected_iso(window:WebviewWindow,state:State<'_,AppState>,sessions:State<'_,crate::archive_vfs::ArchiveSessions>,control:State<'_,IsoViewControl>,session:String,member:String,request_id:String)->Result<Preview,CommandError>{owner(&window)?;#[cfg(target_os="linux")]{linux::preview(window,state,sessions,control,session,member,request_id).await}#[cfg(not(target_os="linux"))]{let _=(state,sessions,control,session,member,request_id);Err(error("unsupported","ISO viewer currently Linux only"))}}
#[tauri::command]
pub fn cancel_selected_iso(window:WebviewWindow,control:State<'_,IsoViewControl>,request_id:String)->Result<bool,CommandError>{owner(&window)?;#[cfg(target_os="linux")]{control.cancel(&request_id)}#[cfg(not(target_os="linux"))]{let _=(control,request_id);Ok(false)}}
#[tauri::command]
pub fn close_selected_iso(window:WebviewWindow,sessions:State<'_,crate::archive_vfs::ArchiveSessions>,session:String)->bool{if owner(&window).is_err(){return false}#[cfg(target_os="linux")]{sessions.revoke_iso(window.label(),&session)}#[cfg(not(target_os="linux"))]{let _=(sessions,session);false}}
