use crate::duplicate_scan::DuplicateReport;
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};
use tauri::{State,WebviewWindow};

/// Independent read-only scan control; no effect on archive or cleanup jobs.
#[derive(Default)]
pub(crate) struct DuplicateScanControl {
    #[cfg(target_os="linux")]
    selection:Arc<Mutex<crate::duplicate_consent::Selection<crate::duplicate_scan::AuthorizedRoot>>>,
    active:Arc<Mutex<Option<(String,Arc<AtomicBool>)>>>,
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
pub(crate) fn begin_duplicate_selection(window:WebviewWindow,control:State<'_,DuplicateScanControl>)->Result<String,String>{
    #[cfg(target_os="linux")] {control.selection.lock().map_err(|_|"Selection unavailable.")?.begin(window.label())}
    #[cfg(not(target_os="linux"))] {let _=(window,control);Err("Unsupported platform.".into())}
}
#[tauri::command]
pub(crate) async fn pick_duplicate_folder(window:WebviewWindow,control:State<'_,DuplicateScanControl>,token:String,slot:usize)->Result<Option<String>,String>{
    #[cfg(target_os="linux")] {
        use tauri_plugin_dialog::{DialogExt,FilePath};

        let lease=crate::duplicate_consent::Picker::start(control.selection.clone(),window.label(),&token,slot)?;
        let picker=window.clone();
        let picked=tauri::async_runtime::spawn_blocking(move||{
            let result=match picker.dialog().file().set_title("Choose local folder").set_parent(&picker).blocking_pick_folder(){
                Some(FilePath::Path(path))=>crate::duplicate_scan::AuthorizedRoot::pick(&path).map(Some),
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
    #[cfg(not(target_os="linux"))] {let _=(window,control,token,slot);Err("Unsupported platform.".into())}
}
#[tauri::command]
pub(crate) fn clear_duplicate_selection(window:WebviewWindow,control:State<'_,DuplicateScanControl>,token:String,slot:usize)->Result<(),String>{
    #[cfg(target_os="linux")] {control.selection.lock().map_err(|_|"Selection unavailable.")?.clear(window.label(),&token,slot)}
    #[cfg(not(target_os="linux"))] {let _=(window,control,token,slot);Err("Unsupported platform.".into())}
}
#[tauri::command]
pub(crate) fn revoke_duplicate_selection(window:WebviewWindow,control:State<'_,DuplicateScanControl>,token:String)->bool{
    #[cfg(target_os="linux")] {control.selection.lock().is_ok_and(|mut s|s.revoke(window.label(),&token))}
    #[cfg(not(target_os="linux"))] {let _=(window,control,token);false}
}
#[tauri::command]
pub(crate) async fn scan_duplicates(window:WebviewWindow,control:State<'_,DuplicateScanControl>,scan_id:String,token:String)->Result<DuplicateReport,String>{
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
            let message=format!("Read file content for hashing and byte comparisons; no deletion, movement or upload.\nDirectory/file access times may change.\nProceed with these folders?\n{display}");
            let allowed=window.dialog().message(message).title("Authorize one local scan").kind(MessageDialogKind::Info).buttons(MessageDialogButtons::OkCancel).parent(&window).blocking_show_with_result();
            if allowed!=MessageDialogResult::Ok||cancel.load(Ordering::Acquire){return Err("Analysis cancelled.".into())}
            crate::duplicate_scan::analyze_authorized(roots,&cancel)
        }).await;
        result.map_err(|_|"The read-only analysis could not finish.".to_string())?
    }
}
#[tauri::command]
pub(crate) fn cancel_duplicate_scan(window:WebviewWindow,control:State<'_,DuplicateScanControl>,scan_id:String)->bool{
    if window.label()!="main"{return false}
    let Ok(active)=control.active.lock() else{return false};
    if let Some((_,cancel))=active.as_ref().filter(|(id,_)|id==&scan_id){
        cancel.store(true,Ordering::Release);true
    }else{false}
}
