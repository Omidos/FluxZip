//! Native-only image -> PDF. Job reservation + cancellation scoped to one request.
use crate::{AppState, file_manager, image_pdf, jobs_ipc};
use tauri::{AppHandle, State, WebviewWindow};
#[cfg(target_os="linux")]
use crate::jobs_dispatch::LegacyCancellation;
#[cfg(target_os="linux")]
use crate::jobs::JobError;
#[cfg(target_os="linux")]
use fluxzip_core::CancelToken;
#[cfg(target_os="linux")]
use std::{path::PathBuf,collections::VecDeque,sync::{Arc,Mutex}};

#[cfg(target_os="linux")]
#[derive(Default)]
struct Requests{active:Option<(String,LegacyCancellation)>,cancelled:VecDeque<String>}
#[derive(Default)]
pub struct ImagePdfState { #[cfg(target_os="linux")] requests:Arc<Mutex<Requests>> }
#[cfg(target_os="linux")]
struct ActiveGuard{ requests:Arc<Mutex<Requests>>, id:String }
#[cfg(target_os="linux")]
impl Drop for ActiveGuard{
    fn drop(&mut self){if let Ok(mut a)=self.requests.lock(){if a.active.as_ref().is_some_and(|(id,_)|id==&self.id){a.active=None;}}}
}
fn valid_id(id:&str)->bool{id.len()==32&&id.bytes().all(|b|b.is_ascii_hexdigit())}
#[cfg(target_os="linux")]
fn cancelled(token:&CancelToken)->Result<(),String>{if token.is_cancelled(){Err("Image conversion cancelled".into())}else{Ok(())}}

#[tauri::command]
pub fn cancel_image_pdf(window:WebviewWindow, state:State<'_,ImagePdfState>, request_id:String)->Result<bool,String>{
    if window.label()!="main"||!valid_id(&request_id){return Err("Invalid image conversion request".into())}
    #[cfg(not(target_os="linux"))]
    {let _=(state,request_id);Ok(false)}
    #[cfg(target_os="linux")]
    {
        let mut requests=state.requests.lock().map_err(|_|"Image conversion state unavailable")?;
        if let Some((_,cap))=requests.active.as_ref().filter(|(id,_)|id==&request_id){
            match cap.cancel(){Ok(())=>Ok(true),Err(JobError::TooLate)=>Err("Verified output is already being published".into()),Err(_)=>Ok(false)}
        }else{
            // Delayed run following an early cancel must not open a picker.
            if !requests.cancelled.iter().any(|id|id==&request_id){
                if requests.cancelled.len()>=64{requests.cancelled.pop_front();}
                requests.cancelled.push_back(request_id);
            }
            Ok(false)
        }
    }
}
#[tauri::command]
pub async fn images_to_pdf_native(app:AppHandle, window:WebviewWindow, global:State<'_,AppState>, state:State<'_,ImagePdfState>, request_id:String,sv:bool)->Result<Option<String>,String>{
    #[cfg(not(target_os="linux"))]
    {let _=(app,window,global,state,request_id,sv);return Err("Image-to-PDF verified native adapter is currently Linux only".into());}
    #[cfg(target_os="linux")]
    {
        if window.label()!="main"||!valid_id(&request_id){return Err("Invalid image conversion request".into())}
        // Same lock domain as archive/file mutations and queue. Hold until the blocking
        // worker (including native selection and publication) actually returns.
        let mut reservation=global.jobs.reserve_legacy().map_err(|e|jobs_ipc::dispatch_error(e).message)?;
        let token=reservation.token().clone();
        let requests=state.requests.clone();
        let guard={
            let mut slot=requests.lock().map_err(|_|"Image conversion state unavailable")?;
            if let Some(i)=slot.cancelled.iter().position(|id|id==&request_id){slot.cancelled.remove(i);return Err("Image conversion cancelled".into())}
            if slot.active.is_some(){return Err("An image conversion is active".into())}
            slot.active=Some((request_id.clone(),reservation.cancellation()));
            ActiveGuard {requests:requests.clone(),id:request_id}
        };
        tauri::async_runtime::spawn_blocking(move||{
            use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
            let _active=guard;
            let source=app.dialog().file().set_title(if sv{"Välj JPEG/PNG"}else{"Select JPEG/PNG images"}).add_filter("JPEG/PNG",&["jpg","jpeg","png"]).blocking_pick_files();
            cancelled(&token)?;
            let Some(paths)=source else{return Ok(None)};
            if paths.is_empty()||paths.len()>image_pdf::MAX_IMAGES{return Err("Choose 1–32 images".into())}
            let paths:Vec<PathBuf>=paths.into_iter().map(|p|p.into_path().map_err(|e|e.to_string())).collect::<Result<_,_>>()?;
            // Bind actual read descriptors (and their parent chain) directly after
            // native picker returns, before the explicit order confirmation.
            let mut selected=Vec::new();let mut remaining=image_pdf::MAX_TOTAL_SOURCE_BYTES;
            for p in paths {
                cancelled(&token)?;
                let item=file_manager::prepare_image_pdf_source(&p,remaining,&token).map_err(|e|e.to_string())?;
                remaining=remaining.checked_sub(item.len()).ok_or("Aggregate image source limit exceeded")?;
                selected.push(item);
            }
            // OS chooser order may differ from click order. Explicitly show actual page order.
            let order=selected.iter().enumerate().map(|(i,p)|format!("{}. {:?}",i+1,p.path())).collect::<Vec<_>>().join("\n");
            let message=if sv {format!("PDF-sidordning:\n{order}\n\nOriginalen ändras inte. Färgprofiler och metadata sparas inte.")}else{format!("PDF page order:\n{order}\n\nOriginals are unchanged. Colour profiles and metadata are not copied.")};
            if message.len()>3500{return Err("Image paths are too long for safe confirmation; choose fewer images".into())}
            if !app.dialog().message(message).title(if sv{"Bekräfta sidordning"}else{"Confirm page order"}).buttons(MessageDialogButtons::OkCancelCustom(if sv{"Fortsätt"}else{"Continue"}.into(),if sv{"Avbryt"}else{"Cancel"}.into())).blocking_show(){return Ok(None)}
            cancelled(&token)?;
            let mut snapshots=Vec::new();
            for item in selected {
                cancelled(&token)?;
                snapshots.push(item.snapshot(&token).map_err(|e|e.to_string())?);
            }
            let pdf=image_pdf::images_to_pdf(&snapshots,&||token.is_cancelled())?;
            drop(snapshots);cancelled(&token)?;
            let dest=app.dialog().file().set_title(if sv{"Spara ny PDF (ersätter aldrig befintlig fil)"}else{"Save new PDF (never replaces existing file)"}).set_file_name("images.pdf").add_filter("PDF",&["pdf"]).blocking_save_file();
            cancelled(&token)?;
            let Some(dest)=dest else{return Ok(None)};
            let path=dest.into_path().map_err(|e|e.to_string())?;
            let prepared=file_manager::prepare_new_pdf(&path).map_err(|e|e.to_string())?;
            let display=format!("{path:?}");
            if display.len()>3000{return Err("Target path too long for safe confirmation".into())}
            if !app.dialog().message(format!("Create this NEW PDF?\n{display}\n\nOriginals are unchanged. Existing files are never replaced.")).title("Confirm new PDF filename").buttons(MessageDialogButtons::OkCancelCustom("Create new PDF".into(),"Cancel".into())).blocking_show(){return Ok(None)}
            cancelled(&token)?;
            file_manager::write_prepared_pdf(prepared,&pdf,&mut reservation).map(|p|Some(p.to_string_lossy().into_owned())).map_err(|e|e.to_string())

        }).await.map_err(|e|e.to_string())?
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn request_ids_are_bounded(){assert!(valid_id("00112233445566778899aabbccddeeff"));assert!(!valid_id("x"));assert!(!valid_id(&"0".repeat(33)));}
}
