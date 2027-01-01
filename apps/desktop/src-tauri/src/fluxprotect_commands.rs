//! Native one-shot consent: renderer provides type, ephemeral password, nonce;
//! source/destination paths and bound identities are native-only.
use crate::{AppState, CommandError};
use tauri::{State,WebviewWindow};
fn error(code:&str,message:&str)->CommandError{CommandError{code:code.into(),message:message.into()}}
fn owner(window:&WebviewWindow)->Result<(),CommandError>{
 if window.label()=="main"{Ok(())}else{Err(error("invalid_input","Backup operation not available"))}
}
#[cfg(target_os="linux")]
mod linux {
 use super::*;
 use crate::{fluxprotect::{BackupRequest,RestoreRequest,Control},jobs::JobError,jobs_dispatch::{LegacyReservation,LegacyCancellation}};
 use fluxzip_core::{ArchiveError,CancelToken};
 use std::{collections::VecDeque,sync::{Arc,Mutex}};
 use tauri_plugin_dialog::{DialogExt,FilePath,MessageDialogButtons,MessageDialogResult};
 // A cancel IPC may be scheduled before its run IPC. Keep a bounded, local
 // tombstone set so that order never turns a cancelled request into a picker.
 const MAX_PENDING_CANCELS:usize=64;
 #[derive(Default)]
 struct Requests{active:Option<(String,LegacyCancellation)>,cancelled:VecDeque<String>}
 #[derive(Clone,Default)]
 pub struct FluxProtectControl{requests:Arc<Mutex<Requests>>}
 pub(crate) struct Active{control:FluxProtectControl,id:String}
 impl Drop for Active{fn drop(&mut self){if let Ok(mut a)=self.control.requests.lock(){if a.active.as_ref().is_some_and(|(id,_)|id==&self.id){a.active=None}}}}
 impl FluxProtectControl{
  pub(crate) fn start(&self,id:&str,reservation:&LegacyReservation)->Result<Active,CommandError>{
   let mut a=self.requests.lock().map_err(|_|error("error","Backup unavailable"))?;
   if let Some(index)=a.cancelled.iter().position(|cancelled|cancelled==id){
    a.cancelled.remove(index);return Err(error("cancelled","Backup operation cancelled"))
   }
   if a.active.is_some(){return Err(error("busy","Backup already active"))}
   a.active=Some((id.to_owned(),reservation.cancellation()));Ok(Active{control:self.clone(),id:id.to_owned()})
  }
  pub fn cancel(&self,id:&str)->Result<bool,CommandError>{
   if !valid_id(id){return Ok(false)}
   let mut a=self.requests.lock().map_err(|_|error("error","Backup unavailable"))?;
   let Some((_,cap))=a.active.as_ref().filter(|(active,_)|active==id)else{
    // At most 64 opaque nonces; no paths, credentials, or unrelated job tokens.
    // Unknown/already-finished IDs still return false, but a delayed matching
    // run is rejected before any native picker starts.
    if !a.cancelled.iter().any(|cancelled|cancelled==id){
     if a.cancelled.len()==MAX_PENDING_CANCELS{a.cancelled.pop_front();}
     a.cancelled.push_back(id.to_owned());
    }
    return Ok(false)
   };
   match cap.cancel(){Ok(())=>Ok(true),Err(JobError::TooLate)=>Err(error("too_late","Verified output is already being published")),Err(_)=>Ok(false)}
  }
 }
 fn valid_id(s:&str)->bool{s.len()==36&&s.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-')}
 fn valid_password(kind:&str,p:&str)->bool{!p.is_empty()&&p.len()<=1024&&(kind=="restore"||p.chars().count()>=20)}
 struct Gate<'a>(&'a LegacyReservation);
 impl Control for Gate<'_>{
  fn token(&self)->&CancelToken{self.0.token()}
  fn begin_commit(&self)->fluxzip_core::Result<()>{self.0.begin_verified_commit().map_err(|e|if e==JobError::Cancelled{ArchiveError::Cancelled}else{ArchiveError::InvalidInput("Verified commit not permitted".into())})}
 }
 fn safe_error(e:ArchiveError)->CommandError{
  match e{
   ArchiveError::Cancelled=>error("cancelled","Backup operation cancelled"),
   ArchiveError::WrongPassword|ArchiveError::CorruptArchive(_)=>error("wrong_password","Wrong password or damaged snapshot"),
   ArchiveError::AlreadyExists(_)=>error("already_exists","Destination already exists; choose a different name"),
   ArchiveError::InvalidInput(ref s) if s.starts_with("Private staging cleanup incomplete")=>error("cleanup_incomplete","Private staging cleanup failed; no output published. Temporary sensitive bytes may remain in /dev/shm."),
   _=>error("error","Backup could not complete safely; verify local paths, limits and supported filesystem. No overwrite attempted.")
  }
 }
 #[derive(serde::Serialize)]
 #[serde(rename_all="camelCase")]
 pub struct Outcome{pub directory_synced:bool}
 pub async fn run(window:WebviewWindow,state:State<'_,AppState>,control:State<'_,FluxProtectControl>,kind:String,id:String,password:String,swedish:bool)->Result<Option<Outcome>,CommandError>{
  if !valid_id(&id)||!matches!(kind.as_str(),"backup"|"restore")||!valid_password(&kind,&password){return Err(error("invalid_input","Choose a valid operation and strong passphrase (20 or more characters for backup)"))}
  let jobs=state.jobs.clone();let control=control.inner().clone();
  // Register before queueing the blocking worker: the scoped cancellation
  // capability is live while the worker waits to start. Move all guards into
  // the worker so cancellation/unwind never releases resources prematurely.
  let selection=jobs.begin_selection("main").map_err(crate::jobs_ipc::dispatch_error)?;
  let mut lease=jobs.reserve_legacy().map_err(crate::jobs_ipc::dispatch_error)?;
  let active=control.start(&id,&lease)?;
  tauri::async_runtime::spawn_blocking(move||{
   let _selection=selection;
   let _active=active;
   if lease.token().is_cancelled(){return Err(error("cancelled","Backup operation cancelled"))}
   let backup=kind=="backup";
   let text=|en:&'static str,sv:&'static str|if swedish{sv}else{en};
   let title=if backup{text("Choose one file to back up","Välj en fil att säkerhetskopiera")}else{text("Choose an encrypted FluxProtect snapshot","Välj en krypterad FluxProtect-kopia")};
   let Some(source)=window.dialog().file().set_parent(&window).set_title(title).blocking_pick_file()else{return Ok(None)};
   if lease.token().is_cancelled(){return Err(error("cancelled","Backup operation cancelled"))}
   let title=if backup{text("Choose a NEW .zip snapshot name","Välj ett NYTT .zip-namn")}else{text("Restore to a NEW file","Återställ till en NY fil")};
   let save=window.dialog().file().set_parent(&window).set_title(title);
   let save=if backup{save.add_filter("ZIP",&["zip"])}else{save};
   let Some(destination)=save.blocking_save_file()else{return Ok(None)};
   let local=|v:FilePath|match v{FilePath::Path(p)=>Ok(p),_=>Err(error("invalid_input","Choose a local filesystem path"))};
   let source=local(source)?;let destination=local(destination)?;
   let show_source=format!("{source:?}");let show_dest=format!("{destination:?}");
   if show_source.chars().count()>1024||show_dest.chars().count()>1024{return Err(error("invalid_input","Selected paths too long to confirm safely"))}
   enum Request{Backup(BackupRequest),Restore(RestoreRequest)}
   let request=if backup{Request::Backup(BackupRequest::from_native_selection(&source,&destination).map_err(safe_error)?)}else{Request::Restore(RestoreRequest::from_native_selection(&source,&destination).map_err(safe_error)?)};
   if lease.token().is_cancelled(){return Err(error("cancelled","Backup operation cancelled"))}
   let caution=text("Original and existing copies are not overwritten. Linux pilot, one file up to 4 MiB. Legacy ZIP AES password derivation is weak against guessing; use a random unique passphrase. Temporary plaintext in private tmpfs may swap or remain after a crash. Not suitable for highly sensitive files. Confirm?","Original och befintliga kopior skrivs inte över. Linuxpilot, en fil upp till 4 MiB. Äldre ZIP AES-lösenordshärledning är svag mot gissning; använd ett slumpmässigt unikt lösenord. Tillfällig klartext i privat tmpfs kan växlas ut eller bli kvar efter krasch. Inte för mycket känsliga filer. Bekräfta?");
   let confirmation=window.dialog().message(format!("{}:\n{}\n\n{}:\n{}\n\n{}",text("Source","Källa"),show_source,text("New destination","Ny destination"),show_dest,caution)).title("FluxProtect").parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show_with_result();
   if confirmation!=MessageDialogResult::Ok{return Ok(None)}
   if lease.token().is_cancelled(){return Err(error("cancelled","Backup operation cancelled"))}
   let result=match request{Request::Backup(r)=>r.execute(&password,&Gate(&lease)),Request::Restore(r)=>r.execute(&password,&Gate(&lease))};
   match result{
    Ok(receipt)=>{lease.finish_verified_success().map_err(|_|error("state_error","Output published but completion state could not be recorded"))?;Ok(Some(Outcome{directory_synced:receipt.directory_synced}))},
    Err(e)=>{if matches!(e,ArchiveError::Cancelled){let _=lease.finish_verified_cancelled();}Err(safe_error(e))}
   }
  }).await.map_err(|_|error("error","Backup worker interrupted"))?
 }
 #[cfg(test)]mod tests{use super::*;
  #[test]fn request_validation(){assert!(valid_id("00000000-0000-4000-8000-000000000000"));assert!(!valid_id("../path"));assert!(!valid_password("backup","short"));assert!(valid_password("backup","synthetic-long-test-password"));assert!(valid_password("restore","historical"));assert!(!valid_password("restore",""));}
  #[test]fn cancellation_before_registration_prevents_worker_and_is_bounded(){
   let jobs=crate::jobs_dispatch::JobDispatch::default();let control=FluxProtectControl::default();
   let id="00000000-0000-4000-8000-000000000000";
   assert!(!control.cancel(id).unwrap());
   let lease=jobs.reserve_legacy().unwrap();
   let result=control.start(id,&lease);assert!(matches!(result,Err(e) if e.code=="cancelled"));
   drop(lease);assert!(jobs.reserve_legacy().is_ok());
   for n in 0..MAX_PENDING_CANCELS+16 {let nonce=format!("00000000-0000-4000-8000-{n:012x}");assert!(!control.cancel(&nonce).unwrap());}
   assert_eq!(control.requests.lock().unwrap().cancelled.len(),MAX_PENDING_CANCELS);
  }
  #[test]fn scoped_cancel_and_commit_boundary(){
   let jobs=crate::jobs_dispatch::JobDispatch::default();let control=FluxProtectControl::default();let mut lease=jobs.reserve_legacy().unwrap();let id="00000000-0000-4000-8000-000000000000";
   let active=control.start(id,&lease).unwrap();assert!(!control.cancel("00000000-0000-4000-8000-000000000001").unwrap());assert!(jobs.reserve_legacy().is_err());assert!(control.cancel(id).unwrap());assert!(lease.token().is_cancelled());assert_eq!(lease.begin_verified_commit(),Err(JobError::Cancelled));lease.finish_verified_cancelled().unwrap();drop(active);drop(lease);
   let mut lease=jobs.reserve_legacy().unwrap();let _active=control.start(id,&lease).unwrap();lease.begin_verified_commit().unwrap();assert!(control.cancel(id).is_err());assert!(!lease.token().is_cancelled());lease.finish_verified_success().unwrap();
  }
 }
}
#[cfg(target_os="linux")]
pub use linux::{FluxProtectControl,Outcome};
#[cfg(not(target_os="linux"))]
#[derive(Default)]pub struct FluxProtectControl;
#[cfg(not(target_os="linux"))]
#[derive(serde::Serialize)]pub struct Outcome;
#[tauri::command]
pub async fn run_fluxprotect(window:WebviewWindow,state:State<'_,AppState>,control:State<'_,FluxProtectControl>,kind:String,id:String,password:String,swedish:bool)->Result<Option<Outcome>,CommandError>{
 owner(&window)?;
 #[cfg(target_os="linux")] {linux::run(window,state,control,kind,id,password,swedish).await}
 #[cfg(not(target_os="linux"))] {let _=(state,control,kind,id,password,swedish);Err(error("unsupported","FluxProtect Linux pilot only"))}
}
#[tauri::command]
pub fn cancel_fluxprotect(window:WebviewWindow,control:State<'_,FluxProtectControl>,id:String)->Result<bool,CommandError>{
 owner(&window)?;
 #[cfg(target_os="linux")] {control.cancel(&id)}
 #[cfg(not(target_os="linux"))] {let _=(control,id);Ok(false)}
}
