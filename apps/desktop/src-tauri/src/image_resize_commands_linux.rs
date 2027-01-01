//! Linux native-only image tool adapter. Same IPC names/rows as the legacy
//! implementation, but source/destination paths originate in native choosers,
//! held source/directory identity, one shared cancellation/commit transition.
use crate::{AppState, image_convert::{self,ConversionOptions,OutputFormat}, image_resize::{ResizeOptions,ResizePlan,SizeMode}, image_resize_linux::{SelectedSource,SelectedDirectory,StagedImage,MAX_FILES,MAX_BATCH_OUTPUT},jobs::JobError,jobs_dispatch::LegacyCancellation};
use fluxzip_core::CancelToken;
use serde::{Deserialize,Serialize};
use std::{path::{Path,PathBuf},sync::{Arc,Mutex},collections::HashSet,time::{Duration,Instant}};
use tauri::{AppHandle,Emitter,State,WebviewWindow};
use tauri_plugin_dialog::{DialogExt,FilePath,MessageDialogButtons,MessageDialogResult};
impl crate::image_resize::ResizeCancellation for CancelToken{fn is_cancelled(&self)->bool{CancelToken::is_cancelled(self)}}
const TTL:Duration=Duration::from_secs(900);
#[derive(Clone)]struct Source{path:PathBuf,selected:Arc<SelectedSource>}
#[derive(Clone)]struct Session{id:String,files:Vec<Source>,directory:Arc<SelectedDirectory>,destination:PathBuf,expires:Instant,preview:Option<ConversionOptions>,ready:HashSet<PathBuf>,running:Option<CancelToken>,commit_cancel:Option<LegacyCancellation>,pending_cancel:bool}
#[derive(Default)]struct Inner{session:Option<Session>,busy:bool}
#[derive(Clone,Default)]pub struct ImageResizeState{inner:Arc<Mutex<Inner>>}
struct Busy(Arc<Mutex<Inner>>);
impl Drop for Busy{fn drop(&mut self){if let Ok(mut state)=self.0.lock(){state.busy=false;}}}
impl ImageResizeState{fn claim(&self)->Result<Busy,String>{let mut state=self.inner.lock().map_err(|_|"Image session unavailable")?;if state.busy{return Err("Image operation already active".into())}state.busy=true;Ok(Busy(self.inner.clone()))}}
fn owner(window:&WebviewWindow)->Result<(),String>{if window.label()=="main"{Ok(())}else{Err("Image tools only available in main window".into())}}
fn get(state:&ImageResizeState,id:&str)->Result<Session,String>{let inner=state.inner.lock().map_err(|_|"Image session unavailable")?;inner.session.as_ref().filter(|s|s.id==id&&Instant::now()<s.expires).cloned().ok_or_else(||"Image selection expired; select again".into())}
fn local(path:FilePath)->Result<PathBuf,String>{match path{FilePath::Path(p)=>Ok(p),_=>Err("Select ordinary local files".into())}}
fn label(path:&Path)->String{path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()}
fn error(e:impl std::fmt::Display)->String{e.to_string()}
#[derive(Deserialize)]#[serde(rename_all="camelCase")]
pub struct Sizing{mode:String,value:u32,width:u32,height:u32,keep_aspect:bool,allow_upscale:bool,#[serde(default)]output_format:Option<String>,#[serde(default)]jpeg_quality:Option<u8>}
impl TryFrom<Sizing> for ConversionOptions{type Error=String;fn try_from(s:Sizing)->Result<Self,String>{let mode=match s.mode.as_str(){"percent"=>SizeMode::Percent(s.value),"width"=>SizeMode::Width(s.value),"height"=>SizeMode::Height(s.value),"longest"=>SizeMode::Longest(s.value),"box"=>SizeMode::Box{width:s.width,height:s.height},_=>return Err("Unknown sizing mode".into())};let output=match s.output_format.as_deref().unwrap_or("preserve"){"preserve"=>OutputFormat::Preserve,"png"=>OutputFormat::Png,"jpeg"=>OutputFormat::Jpeg{quality:s.jpeg_quality.unwrap_or(90)},"webp"=>OutputFormat::WebP,"bmp"=>OutputFormat::Bmp,_=>return Err("Unknown image output format".into())};Ok(Self{resize:ResizeOptions{mode,keep_aspect:s.keep_aspect,allow_upscale:s.allow_upscale},output})}}
#[derive(Serialize)]#[serde(rename_all="camelCase")] pub struct SessionView{id:String,names:Vec<String>,destination:String}
#[derive(Clone,Serialize)]#[serde(rename_all="camelCase")]pub struct ImageRow{name:String,status:String,original:Option<(u32,u32)>,target:Option<(u32,u32)>,destination:Option<String>,warning:Vec<String>,error:Option<String>}
fn row(path:&Path,status:&str,plan:Option<&ResizePlan>,error:Option<String>)->ImageRow{ImageRow{name:label(path),status:status.into(),original:plan.map(|p|p.original),target:plan.map(|p|p.target),destination:plan.map(|p|label(&p.destination)),warning:plan.map(|p|p.warnings.iter().map(|w|(*w).to_owned()).collect()).unwrap_or_default(),error}}
#[derive(Clone,Serialize)]#[serde(rename_all="camelCase")]struct ImageProgress{session_id:String,done:usize,total:usize,row:ImageRow}
#[tauri::command]
pub async fn prepare_image_resize(window:WebviewWindow,state:State<'_,ImageResizeState>,app_state:State<'_,AppState>,sv:bool)->Result<Option<SessionView>,String>{
 owner(&window)?;let busy=state.claim()?;let picker=app_state.jobs.begin_selection("main").map_err(|e|crate::jobs_ipc::dispatch_error(e).message)?;let inner=state.inner.clone();{inner.lock().map_err(|_|"Image session unavailable")?.session=None;}
 tauri::async_runtime::spawn_blocking(move||{let (_busy,_picker)=(busy,picker);let text=|en:&'static str,sv_text:&'static str|if sv{sv_text}else{en};
  let Some(paths)=window.dialog().file().set_parent(&window).set_title(text("Select local image files","Välj lokala bildfiler")).add_filter("JPEG / PNG / WebP / BMP",&["jpg","jpeg","png","webp","bmp"]).blocking_pick_files()else{return Ok(None)};
  if paths.is_empty()||paths.len()>MAX_FILES{return Err(format!("Select 1–{} images",MAX_FILES))}let mut files=Vec::new();let mut seen=HashSet::new();for path in paths{let path=local(path)?;if !seen.insert(path.clone()){return Err("Duplicate selected image path".into())}files.push(Source{selected:Arc::new(SelectedSource::pick(&path).map_err(error)?),path});}
  let Some(destination)=window.dialog().file().set_parent(&window).set_title(text("Choose destination for NEW image copies","Välj målmapp för NYA bildkopior")).blocking_pick_folder()else{return Ok(None)};let destination=local(destination)?;let directory=Arc::new(SelectedDirectory::pick(&destination).map_err(error)?);
  let display=format!("{destination:?}");if display.chars().count()>1024{return Err("Destination path too long to confirm".into())}let message=if sv{format!("Läs {} bilder som du valde i systemväljaren (högst 16 MiB per fil), spara nya verifierade kopior i:\n{}\n\nOriginal och befintliga filer ändras inte. Högst 128 MiB utdata totalt. Avbrytning innan batchen sparas lämnar inga kopior. Bekräfta?",files.len(),display)}else{format!("Read {} images selected in the native chooser (up to 16 MiB per file); save new verified copies in:\n{}\n\nOriginals and existing files stay unchanged. Up to 128 MiB output total. Cancellation before publication leaves no copies. Confirm?",files.len(),display)};
  if window.dialog().message(message).title("FluxFiles").parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show_with_result()!=MessageDialogResult::Ok{return Ok(None)}
  for file in &files{file.selected.verify().map_err(error)?;}directory.verify().map_err(error)?;let mut nonce=[0u8;24];getrandom::fill(&mut nonce).map_err(|_|"Image session unavailable")?;let id=nonce.iter().map(|b|format!("{b:02x}")).collect::<String>();let result=SessionView{id:id.clone(),names:files.iter().map(|f|label(&f.path)).collect(),destination:destination.to_string_lossy().into_owned()};inner.lock().map_err(|_|"Image session unavailable")?.session=Some(Session{id,files,directory,destination,expires:Instant::now()+TTL,preview:None,ready:HashSet::new(),running:None,commit_cancel:None,pending_cancel:false});Ok(Some(result))
 }).await.map_err(error)?
}
struct Running(Arc<Mutex<Inner>>,String,bool);
impl Drop for Running{fn drop(&mut self){if let Ok(mut state)=self.0.lock(){if let Some(s)=state.session.as_mut().filter(|s|s.id==self.1){s.running=None;s.commit_cancel=None;s.pending_cancel=false;if self.2{s.preview=None;s.ready.clear();}}}}}
#[tauri::command]
pub async fn preview_image_resize(window:WebviewWindow,state:State<'_,ImageResizeState>,app_state:State<'_,AppState>,session_id:String,options:Sizing)->Result<Vec<ImageRow>,String>{
 owner(&window)?;let busy=state.claim()?;let session=get(&state,&session_id)?;let options=ConversionOptions::try_from(options)?;let reservation=app_state.jobs.reserve_legacy().map_err(|e|crate::jobs_ipc::dispatch_error(e).message)?;let token=CancelToken::new();let inner=state.inner.clone();{let mut lock=inner.lock().map_err(|_|"Image session unavailable")?;let s=lock.session.as_mut().filter(|s|s.id==session_id).ok_or("Selection ended")?;s.preview=None;s.ready.clear();if s.pending_cancel{token.cancel()}s.running=Some(token.clone());}
 let running=Running(inner.clone(),session_id.clone(),false);
 tauri::async_runtime::spawn_blocking(move||{let (_busy,_running,_reservation)=(busy,running,reservation);let mut rows=Vec::new();let mut names=HashSet::new();let mut ready=HashSet::new();session.directory.verify().map_err(error)?;for source in &session.files{if token.is_cancelled(){return Err("Preview cancelled".into())}let p=&source.path;
  let result=source.selected.snapshot(&token).map_err(error).and_then(|data|image_convert::preview_snapshot(p,&session.destination,options,&data,&token).map_err(error));if token.is_cancelled(){return Err("Preview cancelled".into())}match result{Ok(plan)=>{let conflict=session.directory.absent(&plan.destination).is_err()||!names.insert(plan.destination.clone());if !conflict&&source.selected.verify().is_ok(){ready.insert(p.clone());rows.push(row(p,"ready",Some(&plan),None));}else{rows.push(row(p,"skipped",Some(&plan),Some("Destination conflict or source changed".into())));}},Err(e)=>rows.push(row(p,"failed",None,Some(e)))} }
  let mut lock=inner.lock().map_err(|_|"Image session unavailable")?;if token.is_cancelled(){return Err("Preview cancelled".into())}let current=lock.session.as_mut().filter(|s|s.id==session_id).ok_or("Selection ended")?;current.preview=Some(options);current.ready=ready;Ok(rows)
 }).await.map_err(error)?
}
#[tauri::command]
pub async fn run_image_resize(app:AppHandle,window:WebviewWindow,state:State<'_,ImageResizeState>,app_state:State<'_,AppState>,session_id:String,options:Sizing)->Result<Vec<ImageRow>,String>{
 owner(&window)?;let busy=state.claim()?;let session=get(&state,&session_id)?;let options=ConversionOptions::try_from(options)?;if session.preview!=Some(options)||session.ready.is_empty(){return Err("Preview current image options first".into())}let mut reservation=app_state.jobs.reserve_legacy().map_err(|e|crate::jobs_ipc::dispatch_error(e).message)?;let token=reservation.token().clone();let cap=reservation.cancellation();let inner=state.inner.clone();{let mut lock=inner.lock().map_err(|_|"Image session unavailable")?;let s=lock.session.as_mut().filter(|s|s.id==session_id).ok_or("Selection ended")?;if s.pending_cancel{cap.cancel().map_err(error)?;}s.running=Some(token.clone());s.commit_cancel=Some(cap);}
 let running=Running(inner,session_id.clone(),true);
 tauri::async_runtime::spawn_blocking(move||{let (_busy,_running)=(busy,running);let dir=&session.directory;dir.verify().map_err(error)?;let mut rows=Vec::new();let mut staged:Vec<(usize,ResizePlan,StagedImage)>=Vec::new();let mut aggregate=0usize;
  for (i,source) in session.files.iter().enumerate(){if token.is_cancelled(){staged.clear();let _=reservation.finish_verified_cancelled();return Err("Image batch cancelled before publication; no copies saved".into())}let p=&source.path;if !session.ready.contains(p){rows.push(row(p,"skipped",None,Some("Not ready in last preview".into())));continue}
   let result=source.selected.snapshot(&token).map_err(error).and_then(|bytes|image_convert::encode_snapshot(p,&session.destination,options,&bytes,&token).map_err(error));
   let (plan,encoded)=match result{Ok(value)=>value,Err(e)=>{rows.push(row(p,"failed",None,Some(e)));continue}};aggregate=aggregate.checked_add(encoded.len()).filter(|n|*n<=MAX_BATCH_OUTPUT).ok_or("Image batch exceeds 128 MiB verified output; use a smaller batch")?;
   match source.selected.verify().and_then(|_|dir.stage(&plan.destination,&encoded,&token)){Ok(stage)=>{rows.push(row(p,"ready",Some(&plan),None));staged.push((i,plan,stage));},Err(e)=>rows.push(row(p,"failed",Some(&plan),Some(error(e))))}
  }
  if token.is_cancelled(){staged.clear();let _=reservation.finish_verified_cancelled();return Err("Image batch cancelled before publication; no copies saved".into())}
  let mut ready=Vec::new();for (i,plan,stage) in staged{let source=&session.files[i];if source.selected.verify().is_err()||dir.absent(&plan.destination).is_err(){rows[i]=row(&source.path,"failed",Some(&plan),Some("Selection or destination changed before publication".into()));}else{ready.push((i,plan,stage))}}
  if token.is_cancelled(){ready.clear();let _=reservation.finish_verified_cancelled();return Err("Image batch cancelled before publication; no copies saved".into())}if ready.is_empty(){return Ok(rows)}
  // Single shared gate: accepted cancellation before this leaves zero visible
  // outputs. Later cancellation is TooLate. Every file uses atomic new name.
  match reservation.begin_verified_commit(){Ok(())=>{},Err(JobError::Cancelled)=>{ready.clear();let _=reservation.finish_verified_cancelled();return Err("Image batch cancelled before publication; no copies saved".into())},Err(_)=>return Err("Verified image publication not permitted".into())}
  for (i,plan,stage) in ready{let source=&session.files[i];rows[i]=if source.selected.verify().is_err(){row(&source.path,"failed",Some(&plan),Some("Selected image changed".into()))}else{match dir.publish(stage){Ok(synced)=>{let mut result=row(&source.path,"saved",Some(&plan),None);if !synced{result.warning.push("Copy saved; directory sync unavailable".into())}result},Err(e)=>row(&source.path,"failed",Some(&plan),Some(error(e)))}};}
  reservation.finish_verified_success().map_err(|_|"Image publication finished; completion state could not be recorded")?;
  for (i,result) in rows.iter().enumerate(){let _=app.emit_to("main","fluxfiles:image-resize-progress",ImageProgress{session_id:session_id.clone(),done:i+1,total:rows.len(),row:result.clone()});}Ok(rows)
 }).await.map_err(error)?
}
#[tauri::command]
pub fn cancel_image_resize(window:WebviewWindow,state:State<'_,ImageResizeState>,session_id:String)->Result<(),String>{owner(&window)?;let mut lock=state.inner.lock().map_err(|_|"Image session unavailable")?;let s=lock.session.as_mut().filter(|s|s.id==session_id&&(Instant::now()<s.expires||s.running.is_some())).ok_or("Selection expired")?;if let Some(cap)=&s.commit_cancel{return cap.cancel().map_err(|e|if e==JobError::TooLate{"Verified images are already being published".into()}else{error(e)})}if let Some(token)=&s.running{token.cancel()}else{s.pending_cancel=true}Ok(())}
#[tauri::command]
pub fn close_image_resize(window:WebviewWindow,state:State<'_,ImageResizeState>,session_id:String)->Result<(),String>{owner(&window)?;let mut lock=state.inner.lock().map_err(|_|"Image session unavailable")?;if let Some(s)=lock.session.as_ref().filter(|s|s.id==session_id){if let Some(cap)=&s.commit_cancel{let _=cap.cancel();}else if let Some(token)=&s.running{token.cancel()}lock.session=None;}Ok(())}
