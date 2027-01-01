//! Explicit-click, main-window only app-registration/installation hints.
use crate::clean_web::{self,BrowserHint};
use tauri::WebviewWindow;

#[tauri::command]
pub(crate) async fn clean_web_detect(window:WebviewWindow)->Result<Vec<BrowserHint>,String>{
    if window.label()!="main"{return Err("Clean Web is available only in the main window.".into())}
    tauri::async_runtime::spawn_blocking(clean_web::detect).await.map_err(|_|"Browser installation hints could not be checked.".to_owned())
}
