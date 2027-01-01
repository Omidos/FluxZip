use crate::clean_disk::ScanReport;
use serde::Serialize;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use tauri::{AppHandle, State,WebviewWindow};

/// Dedicated preview cancellation. Never shares the archive/file operation token.
#[derive(Default)]
pub(crate) struct CleanDiskControl {
    #[cfg(target_os="linux")]
    selection:Arc<Mutex<crate::duplicate_consent::Selection<crate::clean_disk::AuthorizedCleanRoot>>>,
    active: Arc<Mutex<Option<(String,Arc<AtomicBool>)>>>,
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct CleanRoot { label: &'static str, path: String, requires_subfolder: bool }

#[cfg(target_os = "linux")]
fn roots(app:&AppHandle)->Vec<(std::path::PathBuf,crate::clean_disk::ScopeKind,&'static str,bool)> {
    use crate::clean_disk::ScopeKind;
    use tauri::Manager;
    use std::path::PathBuf;
    let mut list=vec![
        (PathBuf::from("/tmp"),ScopeKind::Temporary,"temp",true),
        (PathBuf::from("/var/tmp"),ScopeKind::Temporary,"temp",true),
    ];
    // App-specific OS-resolved cache/log directories, never entire AppData,
    // Home, shared caches or arbitrary environment-derived user paths.
    if let Ok(path)=app.path().app_cache_dir() {
        list.push((path,ScopeKind::AppCache,"app-cache",false));
    }
    if let Ok(path)=app.path().app_log_dir() {
        list.push((path,ScopeKind::AppLogs,"app-log",false));
    }
    list
}

#[cfg(target_os="linux")]
struct ActiveScan {
    active:Arc<Mutex<Option<(String,Arc<AtomicBool>)>>>,
    id:String,
}
#[cfg(target_os="linux")]
impl Drop for ActiveScan {
    fn drop(&mut self){
        if let Ok(mut active)=self.active.lock(){
            if active.as_ref().is_some_and(|(id,_)|id==&self.id){*active=None}
        }
    }
}

#[tauri::command]
pub(crate) fn clean_disk_roots(window:WebviewWindow,app:AppHandle)->Vec<CleanRoot> {
    if window.label()!="main"{return vec![]}
    #[cfg(target_os = "linux")]
    { roots(&app).into_iter().filter_map(|(path,_,label,requires_subfolder)|Some(CleanRoot{
        label,path:path.to_str()?.to_owned(),requires_subfolder
    })).collect() }
    #[cfg(not(target_os = "linux"))]
    { let _=app;vec![] }
}

#[tauri::command]
pub(crate) fn begin_clean_disk_selection(window:WebviewWindow,control:State<'_,CleanDiskControl>)->Result<String,String>{
    #[cfg(target_os="linux")] {control.selection.lock().map_err(|_|"Selection unavailable.")?.begin(window.label())}
    #[cfg(not(target_os="linux"))] {let _=(window,control);Err("Unsupported platform.".into())}
}
#[tauri::command]
pub(crate) async fn pick_clean_disk_folder(app:AppHandle,window:WebviewWindow,control:State<'_,CleanDiskControl>,token:String,slot:usize)->Result<Option<String>,String>{
    #[cfg(target_os="linux")] {
        use tauri_plugin_dialog::{DialogExt,FilePath};
        if slot!=0{return Err("Invalid slot.".into())}
        let lease=crate::duplicate_consent::Picker::start(control.selection.clone(),window.label(),&token,slot)?;
        let picker=window.clone();
        let picked=tauri::async_runtime::spawn_blocking(move||{
            let result=match picker.dialog().file().set_title("Choose local folder").set_parent(&picker).blocking_pick_folder(){
                Some(FilePath::Path(path))=>crate::clean_disk::AuthorizedCleanRoot::pick(&path,&roots(&app).into_iter().map(|(root,kind,_,_)|(root,kind)).collect::<Vec<_>>()).map(Some),
                Some(_)=>Err("Only local filesystem folders are supported.".into()),None=>Ok(None),
            };
            // Complete selection and release picker inside the worker, even
            // if the renderer invocation is abandoned. Drop covers panic.
            match result {
                Ok(value)=>{let display=value.as_ref().map(|r|r.display().to_owned());lease.finish(value)?;Ok(display)},
                Err(error)=>{let _=lease.finish(None);Err(error)}
            }
        }).await;
        picked.map_err(|_|"Picker failed.".to_string())?
    }
    #[cfg(not(target_os="linux"))] {let _=(app,window,control,token,slot);Err("Unsupported platform.".into())}
}
#[tauri::command]
pub(crate) fn clear_clean_disk_selection(window:WebviewWindow,control:State<'_,CleanDiskControl>,token:String,slot:usize)->Result<(),String>{
    #[cfg(target_os="linux")] {control.selection.lock().map_err(|_|"Selection unavailable.")?.clear(window.label(),&token,slot)}
    #[cfg(not(target_os="linux"))] {let _=(window,control,token,slot);Err("Unsupported platform.".into())}
}
#[tauri::command]
pub(crate) fn revoke_clean_disk_selection(window:WebviewWindow,control:State<'_,CleanDiskControl>,token:String)->bool{
    #[cfg(target_os="linux")] {control.selection.lock().is_ok_and(|mut s|s.revoke(window.label(),&token))}
    #[cfg(not(target_os="linux"))] {let _=(window,control,token);false}
}
#[tauri::command]
pub(crate) async fn scan_clean_disk(window:WebviewWindow,control:State<'_,CleanDiskControl>,scan_id:String,token:String)->Result<ScanReport,String>{
    #[cfg(not(target_os="linux"))] {let _=(window,control,scan_id,token);Err("Unsupported platform.".into())}
    #[cfg(target_os="linux")] {
        use tauri_plugin_dialog::{DialogExt,MessageDialogButtons,MessageDialogKind,MessageDialogResult};
        if window.label()!="main"||scan_id.is_empty()||scan_id.len()>64||!scan_id.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'){return Err("Invalid scan identifier.".into())}
        let cancel=Arc::new(AtomicBool::new(false));
        let roots={
            let mut active=control.active.lock().map_err(|_|"Scan control unavailable.")?;
            if active.is_some(){return Err("Another analysis is running.".into())}
            let roots=control.selection.lock().map_err(|_|"Selection unavailable.")?.consume(window.label(),&token)?;
            *active=Some((scan_id.clone(),cancel.clone()));roots
        };
        let lease=ActiveScan{active:control.active.clone(),id:scan_id.clone()};
        let result=tauri::async_runtime::spawn_blocking(move||{
            let _lease=lease;
            let display=roots.iter().map(|r|format!("{:?}",r.display())).collect::<Vec<_>>().join("\n");
            if display.chars().count()>2050{return Err("Paths are too long to confirm safely.".into())}
            let message=format!("Read filenames and file metadata only; no file content reads, deletion or upload.\nDirectory/file access times may change.\nProceed with these folders?\n{display}");
            let allowed=window.dialog().message(message).title("Authorize one local scan").kind(MessageDialogKind::Info).buttons(MessageDialogButtons::OkCancel).parent(&window).blocking_show_with_result();
            if allowed!=MessageDialogResult::Ok||cancel.load(Ordering::Acquire){return Err("Analysis cancelled.".into())}
            crate::clean_disk::analyze_authorized(roots.into_iter().next().ok_or("Missing selection.")?,&cancel)
        }).await;
        result.map_err(|_|"The read-only analysis could not finish.".to_string())?
    }
}
#[tauri::command]
pub(crate) fn cancel_clean_disk_scan(window:WebviewWindow,control:State<'_,CleanDiskControl>,scan_id:String)->bool {
    if window.label()!="main"{return false}
    let Ok(active)=control.active.lock() else {return false};
    if let Some((id,cancel))=active.as_ref().filter(|(id,_)|id==&scan_id) {
        let _=id;
        cancel.store(true,Ordering::Release);
        true
    } else {false}
}
