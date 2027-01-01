//! Native one-shot metadata inspector. Renderer supplies no path, device name,
//! partition offsets, or operation. All data read only after explicit consent.
use crate::{AppState,CommandError};
use tauri::{State,WebviewWindow};
fn error(code:&str,message:&str)->CommandError{CommandError{code:code.into(),message:message.into()}}
#[cfg(target_os="linux")]
type Report=crate::archive_vfs::disk_image::Report;
#[cfg(not(target_os="linux"))]
#[derive(serde::Serialize)]pub(crate) struct Report;
#[tauri::command]
pub async fn inspect_selected_disk_image(window:WebviewWindow,state:State<'_,AppState>,swedish:bool)->Result<Option<Report>,CommandError>{
 if window.label()!="main"{return Err(error("invalid_input","Disk inspector unavailable"))}
 #[cfg(not(target_os="linux"))]{let _=(state,swedish);Err(error("unsupported","Disk metadata inspection is currently Linux only"))}
 #[cfg(target_os="linux")]{
  use crate::archive_vfs::disk_image::SelectedDisk;
  use tauri_plugin_dialog::{DialogExt,FilePath,MessageDialogButtons,MessageDialogResult};
  use fluxzip_core::{ArchiveError,CancelToken};
  let jobs=state.jobs.clone();
  let safe_error=|e:ArchiveError|match e{
   ArchiveError::Cancelled=>error("cancelled","Image inspection cancelled"),
   ArchiveError::InvalidInput(message)=>error("invalid_input",&message),
   _=>error("error","Could not safely inspect the selected image")
  };
  tauri::async_runtime::spawn_blocking(move||{
   let _selection=jobs.begin_selection("main").map_err(crate::jobs_ipc::dispatch_error)?;
   let text=|en:&'static str,sv:&'static str|if swedish{sv}else{en};
   let picked=window.dialog().file().set_parent(&window).set_title(text("Select an ordinary disk image file","Välj en vanlig diskavbildningsfil")).add_filter("RAW / IMG / VHD",&["raw","img","vhd"]).blocking_pick_file();
   let Some(picked)=picked else{return Ok(None)};
   let FilePath::Path(path)=picked else{return Err(error("invalid_input","Choose an ordinary local image file"))};
   let display=format!("{path:?}");if display.chars().count()>1024{return Err(error("invalid_input","Selected path too long to confirm"))}
   // O_PATH verified regular-file descriptor and identity only; no file bytes
   // have been read. Pin before the native consent; never accept a JSON path.
   let selected=SelectedDisk::from_native_selection(&path,&CancelToken::new()).map_err(safe_error)?;
   let confirmation=window.dialog().message(format!("{}:\n{}\n{} {}\n\n{}",text("Read partition metadata from this selected file","Läs partitionsmetadata från den valda filen"),display,selected.len(),text("bytes","byte"),text("Read-only RAW/IMG and fixed VHD, 512-byte sectors. No opening partitions, mounting, device access or changes. Confirm?","Skrivskyddad RAW/IMG och fast VHD, 512-bytes sektorer. Inga partitioner öppnas, monteras eller ändras och ingen fysisk enhet används. Bekräfta?"))).title(text("Inspect disk image","Granska diskavbildning")).parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show_with_result();
   if confirmation!=MessageDialogResult::Ok{return Ok(None)}
   // Share the existing mutation domain: no in-process writer races the
   // short metadata read. External changes are checked by pinned identity.
   let reservation=jobs.reserve_legacy().map_err(crate::jobs_ipc::dispatch_error)?;
   selected.inspect(reservation.token()).map(Some).map_err(safe_error)
  }).await.map_err(|_|error("error","Disk inspection worker interrupted"))?
 }
}
