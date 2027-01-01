//! Native-only virtual folder alias controls: renderer supplies labels/opaque IDs,
//! never any source, destination, or config filesystem path.
use tauri::{AppHandle,State,WebviewWindow};
use serde_json::Value;
#[cfg(target_os="linux")]
use crate::{virtual_folders::AliasManager,AppState,jobs_ipc};
#[cfg(not(target_os="linux"))]
use crate::AppState;
#[cfg(target_os="linux")]
use std::sync::{Arc,Mutex};
#[derive(Default)]
pub struct VirtualFolderState{
 #[cfg(target_os="linux")] manager:Arc<Mutex<Option<AliasManager>>>,
}
fn main_window(window:&WebviewWindow)->Result<(),String>{if window.label()=="main"{Ok(())}else{Err("Virtual folders require the main window".into())}}
#[cfg(target_os="linux")]
async fn run(app:AppHandle,state:&VirtualFolderState,work:impl FnOnce(&mut AliasManager)->Result<Value,String>+Send+'static)->Result<Value,String>{
 use tauri::Manager;
 let shared=state.manager.clone();
 tauri::async_runtime::spawn_blocking(move||{
  let mut guard=shared.try_lock().map_err(|_|"Virtual folder manager busy or unavailable")?;
  if guard.is_none(){
   let config=app.path().app_config_dir().map_err(|_|"Application config directory unavailable")?;
   *guard=Some(AliasManager::open(&config)?);
  }
  work(guard.as_mut().ok_or("Virtual folder manager unavailable")?)
 }).await.map_err(|e|e.to_string())?
}
#[cfg(target_os="linux")]
fn json(x:impl serde::Serialize)->Result<Value,String>{serde_json::to_value(x).map_err(|_|"Could not serialize virtual folder view".into())}
#[tauri::command]
pub async fn virtual_folder_list(app:AppHandle,window:WebviewWindow,state:State<'_,VirtualFolderState>)->Result<Value,String>{
 main_window(&window)?;
 #[cfg(target_os="linux")]
 {run(app,&state,|m|json(m.list()?)).await}
 #[cfg(not(target_os="linux"))]
 {let _=(app,state);Err("Verified app-only virtual folders are currently Linux only".into())}
}
#[tauri::command]
pub async fn virtual_folder_attach(app:AppHandle,window:WebviewWindow,state:State<'_,VirtualFolderState>,global:State<'_,AppState>,name:String,sv:bool)->Result<Value,String>{
 main_window(&window)?;
 #[cfg(target_os="linux")]
 {
  use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};
  if !crate::virtual_folders::valid_name(&name){return Err("Invalid virtual folder name".into())}
  let mut operation=global.jobs.reserve_legacy().map_err(|e|jobs_ipc::dispatch_error(e).message)?;
  let picker=app.clone();
  run(app,&state,move|m|{
   let Some(selected)=picker.dialog().file().set_title(if sv{"Välj mapp för skrivskyddat alias"}else{"Choose folder for read-only alias"}).blocking_pick_folder() else{return Ok(Value::Null)};
   let path=selected.into_path().map_err(|e|e.to_string())?;
   let prepared=m.prepare_attach(&name,&path)?;
   let msg=if sv {format!("Lägg till alias {:?} för mappen:\n{:?}\n\nSkrivskyddad visning inne i FluxFiles. Ingen OS-montering eller ändring av källan.",prepared.name(),prepared.path())}else{format!("Add alias {:?} for this folder:\n{:?}\n\nRead-only metadata inside FluxFiles. No OS mount or source changes.",prepared.name(),prepared.path())};
   if msg.len()>5000{return Err("Selected folder path is too long to confirm safely".into())}
   if !picker.dialog().message(msg).title(if sv{"Bekräfta virtuellt mappalias"}else{"Confirm virtual folder alias"}).buttons(MessageDialogButtons::OkCancelCustom(if sv{"Lägg till"}else{"Add"}.into(),if sv{"Avbryt"}else{"Cancel"}.into())).blocking_show(){return Ok(Value::Null)}
   let list=m.attach(prepared,||operation.begin_verified_commit().map_err(|e|format!("{e}")))?;
   operation.finish_verified_success().map_err(|e|format!("Alias saved, but operation receipt failed: {e}"))?;
   json(list)
  }).await
 }
 #[cfg(not(target_os="linux"))]
 {let _=(app,state,global,name,sv);Err("Verified app-only virtual folders are currently Linux only".into())}
}
#[tauri::command]
pub async fn virtual_folder_reconnect(app:AppHandle,window:WebviewWindow,state:State<'_,VirtualFolderState>,alias_id:String,sv:bool)->Result<Value,String>{
 main_window(&window)?;
 #[cfg(target_os="linux")]
 {
  use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};
  let picker=app.clone();
  run(app,&state,move|m|{
   let alias_name=m.reconnect_name(&alias_id)?;
   // Do not seed the picker with an untrusted persisted path. User must select
   // the actual directory through the native picker again.
   let Some(selected)=picker.dialog().file().set_title(if sv{format!("Välj ursprunglig mapp för {alias_name}")}else{format!("Select original folder for {alias_name}")}).blocking_pick_folder() else{return Ok(Value::Null)};
   let path=selected.into_path().map_err(|e|e.to_string())?;
   let prepared=m.prepare_reconnect(&alias_id,&path)?;
   let msg=if sv {format!("Återanslut skrivskyddat alias {:?}:\n{:?}",prepared.name(),prepared.path())}else{format!("Reconnect read-only alias {:?}:\n{:?}",prepared.name(),prepared.path())};
   if msg.len()>5000{return Err("Selected folder path is too long to confirm safely".into())}
   if !picker.dialog().message(msg).title(if sv{"Bekräfta återanslutning"}else{"Confirm reconnection"}).buttons(MessageDialogButtons::OkCancelCustom(if sv{"Anslut"}else{"Connect"}.into(),if sv{"Avbryt"}else{"Cancel"}.into())).blocking_show(){return Ok(Value::Null)}
   json(m.reconnect(prepared)?)
  }).await
 }
 #[cfg(not(target_os="linux"))]
 {let _=(app,state,alias_id,sv);Err("Verified app-only virtual folders are currently Linux only".into())}
}
#[tauri::command]
pub async fn virtual_folder_detach(app:AppHandle,window:WebviewWindow,state:State<'_,VirtualFolderState>,global:State<'_,AppState>,alias_id:String,sv:bool)->Result<Value,String>{
 main_window(&window)?;
 #[cfg(target_os="linux")]
 {
  use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};
  let mut operation=global.jobs.reserve_legacy().map_err(|e|jobs_ipc::dispatch_error(e).message)?;
  let picker=app.clone();
  run(app,&state,move|m|{
   let prepared=m.prepare_detach(&alias_id)?;
   let msg=if sv{format!("Ta bort alias {:?}?\nMappen och alla dess filer lämnas helt oförändrade.",prepared.name())}else{format!("Detach alias {:?}?\nIts folder and every source file remain unchanged.",prepared.name())};
   if !picker.dialog().message(msg).title(if sv{"Ta bort endast alias"}else{"Detach alias only"}).buttons(MessageDialogButtons::OkCancelCustom(if sv{"Ta bort alias"}else{"Detach alias"}.into(),if sv{"Avbryt"}else{"Cancel"}.into())).blocking_show(){return Ok(Value::Null)}
   let list=m.detach(prepared,||operation.begin_verified_commit().map_err(|e|format!("{e}")))?;
   operation.finish_verified_success().map_err(|e|format!("Alias detached, but operation receipt failed: {e}"))?;
   json(list)
  }).await
 }
 #[cfg(not(target_os="linux"))]
 {let _=(app,state,global,alias_id,sv);Err("Verified app-only virtual folders are currently Linux only".into())}
}
#[tauri::command]
pub async fn virtual_folder_root(app:AppHandle,window:WebviewWindow,state:State<'_,VirtualFolderState>,alias_id:String)->Result<Value,String>{
 main_window(&window)?;
 #[cfg(target_os="linux")]
 {run(app,&state,move|m|json(m.root(&alias_id)?)).await}
 #[cfg(not(target_os="linux"))]
 {let _=(app,state,alias_id);Err("Verified app-only virtual folders are currently Linux only".into())}
}
#[tauri::command]
pub async fn virtual_folder_child(app:AppHandle,window:WebviewWindow,state:State<'_,VirtualFolderState>,view_token:String,row_index:u32)->Result<Value,String>{
 main_window(&window)?;
 #[cfg(target_os="linux")]
 {run(app,&state,move|m|json(m.child(&view_token,row_index)?)).await}
 #[cfg(not(target_os="linux"))]
 {let _=(app,state,view_token,row_index);Err("Verified app-only virtual folders are currently Linux only".into())}
}
#[tauri::command]
pub async fn virtual_folder_up(app:AppHandle,window:WebviewWindow,state:State<'_,VirtualFolderState>,view_token:String)->Result<Value,String>{
 main_window(&window)?;
 #[cfg(target_os="linux")]
 {run(app,&state,move|m|json(m.up(&view_token)?)).await}
 #[cfg(not(target_os="linux"))]
 {let _=(app,state,view_token);Err("Verified app-only virtual folders are currently Linux only".into())}
}
