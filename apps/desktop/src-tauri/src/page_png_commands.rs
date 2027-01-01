//! Explicit export of an already-rendered selected PDF page. No PDF parsing/path input.
use crate::{AppState,file_manager,jobs_ipc,page_png};
use tauri::{AppHandle,State,WebviewWindow};
#[tauri::command]
pub async fn save_rendered_page_png(app:AppHandle,window:WebviewWindow,state:State<'_,AppState>,request:tauri::ipc::Request<'_>)->Result<Option<String>,String>{
    #[cfg(not(target_os="linux"))]
    {let _=(app,window,state,request);return Err("Verified rendered page export is currently Linux only".into());}
    #[cfg(target_os="linux")]
    {
        if window.label()!="main"{return Err("PDF page export requires main window".into())}
        let tauri::ipc::InvokeBody::Raw(bytes)=request.body() else{return Err("Expected raw bounded canvas PNG".into())};
        if bytes.is_empty()||bytes.len()>page_png::MAX_INPUT{return Err("Rendered page PNG exceeds byte limit".into())}
        let mut reservation=state.jobs.reserve_legacy().map_err(|e|jobs_ipc::dispatch_error(e).message)?;
        let token=reservation.token().clone();
        let data=bytes.clone();
        tauri::async_runtime::spawn_blocking(move||{
            use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};
            let validated=page_png::validate_and_reencode(&data,&||token.is_cancelled())?;
            drop(data);
            let chosen=app.dialog().file().set_title("Save rendered PDF page as new PNG").set_file_name("pdf-page.png").add_filter("PNG",&["png"]).blocking_save_file();
            if token.is_cancelled(){return Err("Cancelled".into())}
            let Some(chosen)=chosen else{return Ok(None)};
            let target=chosen.into_path().map_err(|e|e.to_string())?;
            let prepared=file_manager::prepare_new_page_png(&target).map_err(|e|e.to_string())?;
            let display=format!("{target:?}");
            if display.len()>3000{return Err("Target path too long for safe confirmation".into())}
            // Picker decides the target; a second native confirmation binds the
            // exact new filename. Never overwrite an existing file.
            if !app.dialog().message(format!("Create this NEW PNG?\n{display}\n\nThe PDF is unchanged. Existing files are never replaced.")).title("Confirm new PNG filename").buttons(MessageDialogButtons::OkCancelCustom("Create new PNG".into(),"Cancel".into())).blocking_show(){return Ok(None)}
            if token.is_cancelled(){return Err("Cancelled".into())}
            file_manager::write_prepared_page_png(prepared,&validated,&mut reservation).map(|p|Some(p.to_string_lossy().into_owned())).map_err(|e|e.to_string())
        }).await.map_err(|e|e.to_string())?
    }
}
