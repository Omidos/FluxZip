//! Tauri adapter for batch resize. Native confirmation authorizes a fixed set of
//! paths; later IPC calls only carry a short-lived session ID and sizing options.
use crate::image_resize::{self, FileState, ResizeCancellation, ResizeError, ResizeOptions, ResizePlan, SizeMode};
use fluxzip_core::CancelToken;
use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::{Duration, Instant, SystemTime}};
use tauri::{AppHandle, Emitter, State, WebviewWindow};
#[cfg(not(mobile))]
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

impl ResizeCancellation for CancelToken {
    fn is_cancelled(&self) -> bool { CancelToken::is_cancelled(self) }
}
const SESSION_TTL: Duration = Duration::from_secs(900);
const MAX_NATIVE_CONFIRM: usize = 12;
const MAX_FILES: usize = 2048;

#[derive(Clone, Debug)]
struct Identity {
    canonical: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(not(windows))] created: Option<SystemTime>,
    // Stable volume + 128-bit file ID acquired with the shared metadata-only
    // Windows helper. Its fully shared handle prevents ID reuse while the
    // selected object is authorized; no read/write/delete sharing is denied.
    #[cfg(windows)] stable: Arc<crate::file_manager::WindowsRenameIdentity>,
    #[cfg(unix)] dev: u64,
    #[cfg(unix)] ino: u64,
    directory: bool,
}
impl Identity {
    fn read(path: &Path, directory: bool) -> Result<Self, String> {
        if !path.is_absolute() { return Err("Select an absolute local path in the file manager".into()); }
        let meta=crate::file_manager::checked(path).map_err(|e|e.to_string())?;
        if meta.file_type().is_symlink() || if directory {!meta.is_dir()} else {!meta.is_file()} {
            return Err("Select a regular file or directory; links and provider URLs are not supported".into());
        }
        let canonical=fs::canonicalize(path).map_err(|e|e.to_string())?;
        // The existing file manager guard rejects all symlink/reparse ancestors and ..
        // before canonicalization; repeat it on the resulting path.
        let current=crate::file_manager::checked(&canonical).map_err(|e|e.to_string())?;
        if current.file_type().is_symlink() || if directory {!current.is_dir()} else {!current.is_file()} {
            return Err("Selected resource changed".into());
        }
        #[cfg(unix)] use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        let stable=Arc::new(crate::file_manager::windows_identity(&canonical,&current).map_err(|e|e.to_string())?.0);
        Ok(Self{canonical,len:current.len(),modified:current.modified().ok(),
            #[cfg(not(windows))] created:current.created().ok(),
            #[cfg(windows)] stable,
            #[cfg(unix)] dev:current.dev(),#[cfg(unix)] ino:current.ino(),directory})
    }
    fn unchanged(&self) -> Result<(),String> {
        let now=Self::read(&self.canonical,self.directory)?;
        let mut same=now.canonical==self.canonical;
        #[cfg(not(windows))] {same &= now.created==self.created;}
        #[cfg(windows)] {same &= self.stable.same_id(&now.stable);}
        #[cfg(unix)] {same &= now.dev==self.dev && now.ino==self.ino;}
        if !self.directory {same &= now.len==self.len && now.modified==self.modified;}
        if same {Ok(())} else {Err("Selection changed; select and confirm it again".into())}
    }
}
#[derive(Clone)]
struct Session {
    id:String, owner:String, files:Vec<Identity>, directory:Identity, expires:Instant,
    previewed:Option<ResizeOptions>, preview_ready:std::collections::HashSet<PathBuf>, running:Option<CancelToken>, pending_cancel:bool,
}
#[derive(Default)]
struct Inner { next:u64, session:Option<Session>, busy:bool }
#[derive(Default)]
pub struct ImageResizeState { inner:Arc<Mutex<Inner>> }
struct Busy(Arc<Mutex<Inner>>);
impl Drop for Busy { fn drop(&mut self){if let Ok(mut inner)=self.0.lock(){inner.busy=false;}} }
fn claim(state:&ImageResizeState)->Result<Busy,String>{
    let mut inner=state.inner.lock().map_err(|_|"Image session lock unavailable")?;
    if inner.busy{return Err("An image resize operation is already active".into());}
    inner.busy=true;Ok(Busy(state.inner.clone()))
}
fn main_window(window:&WebviewWindow)->Result<(),String>{
    if window.label()=="main"{Ok(())}else{Err("Image resize is only available in the main window".into())}
}
fn get_session(state:&ImageResizeState,window:&WebviewWindow,id:&str)->Result<Session,String>{
    main_window(window)?;
    let inner=state.inner.lock().map_err(|_|"Image session lock unavailable")?;
    inner.session.as_ref().filter(|s|s.owner==window.label()&&s.id==id&&(Instant::now()<s.expires||s.running.is_some())).cloned().ok_or_else(||"Image selection expired; confirm it again".into())
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Sizing {
    mode:String,value:u32,width:u32,height:u32,keep_aspect:bool,allow_upscale:bool,
}
impl TryFrom<Sizing> for ResizeOptions {
    type Error=String;
    fn try_from(s:Sizing)->Result<Self,String>{
        let mode=match s.mode.as_str(){
            "percent"=>SizeMode::Percent(s.value),"width"=>SizeMode::Width(s.value),"height"=>SizeMode::Height(s.value),"longest"=>SizeMode::Longest(s.value),
            "box"=>SizeMode::Box{width:s.width,height:s.height},_=>return Err("Unknown sizing mode".into()),
        };
        Ok(Self{mode,keep_aspect:s.keep_aspect,allow_upscale:s.allow_upscale})
    }
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct SessionView {id:String, names:Vec<String>, destination:String}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct ImageRow {
    name:String, status:String, original:Option<(u32,u32)>, target:Option<(u32,u32)>,
    destination:Option<String>, warning:Vec<String>, error:Option<String>,
}
fn label(path:&Path)->String{path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()}
fn row(path:&Path,status:&str,plan:Option<&ResizePlan>,error:Option<String>)->ImageRow{
    ImageRow{name:label(path),status:status.into(),original:plan.map(|p|p.original),target:plan.map(|p|p.target),destination:plan.map(|p|label(&p.destination)),warning:plan.map(|p|p.warnings.iter().map(|w|(*w).to_owned()).collect()).unwrap_or_default(),error}
}
fn finish_row(result:&image_resize::FileOutcome)->ImageRow{
    match &result.state {
        FileState::Saved(plan)=>row(&result.source,"saved",Some(plan),None),
        FileState::Skipped(e)=>row(&result.source,"skipped",None,Some(e.to_string())),
        FileState::Failed(e)=>row(&result.source,"failed",None,Some(e.to_string())),
        FileState::Cancelled=>row(&result.source,"cancelled",None,None),
    }
}

/// Bind all paths to one native, user-visible selection decision. For large
/// batches (or a very long path display), the OS source picker is used instead
/// of a potentially truncated confirmation dialog. No image bytes are read yet.
#[tauri::command]
pub async fn prepare_image_resize(app:AppHandle,window:WebviewWindow,state:State<'_,ImageResizeState>,source_paths:Vec<String>,sv:bool)->Result<Option<SessionView>,String>{
    #[cfg(mobile)] {let _=(app,window,state,source_paths,sv);return Err("Batch resize requires the desktop local file adapter; mobile provider support is not ready".into());}
    #[cfg(not(mobile))]
    {
    main_window(&window)?;
    let guard=claim(&state)?;
    // Invalidate any previous session before opening another native chooser.
    {state.inner.lock().map_err(|_|"Image session lock unavailable")?.session=None;}
    let inner=state.inner.clone();
    let owner=window.label().to_owned();
    tauri::async_runtime::spawn_blocking(move||{
        let _busy=guard;
        if source_paths.is_empty() || source_paths.len()>MAX_FILES {return Err("Select 1–2048 images".into());}
        let suggested:Vec<PathBuf>=source_paths.into_iter().map(PathBuf::from).collect();
        let use_picker=suggested.len()>MAX_NATIVE_CONFIRM || suggested.iter().map(|p|format!("{p:?}").len()).sum::<usize>()>2500;
        let files=if use_picker {
            let mut picker=app.dialog().file().set_title(if sv{"Bekräfta bildurval"}else{"Confirm source images"}).add_filter(if sv{"Bilder"}else{"Images"},&["jpg","jpeg","png","webp","bmp"]);
            if let Some(parent)=suggested.first().and_then(|p|p.parent()).filter(|p|p.is_absolute()) {picker=picker.set_directory(parent);}
            let Some(paths)=picker.blocking_pick_files() else {return Ok(None);};
            paths.into_iter().map(|p|p.into_path().map_err(|e|e.to_string()).and_then(|p|Identity::read(&p,false))).collect::<Result<Vec<_>,String>>()?
        }else{
            suggested.iter().map(|p|Identity::read(p,false)).collect::<Result<Vec<_>,String>>()?
        };
        if files.is_empty() || files.len()>MAX_FILES {return Err("Select 1–2048 images".into());}
        let mut seen=std::collections::HashSet::new();
        if files.iter().any(|f|!seen.insert(f.canonical.clone())){return Err("Selection contains duplicate source paths".into());}
        let mut folder=app.dialog().file().set_title(if sv{"Välj målmapp för nya bildkopior"}else{"Choose destination for new image copies"});
        if let Some(parent)=files.first().and_then(|f|f.canonical.parent()){folder=folder.set_directory(parent);}
        let Some(folder)=folder.blocking_pick_folder() else{return Ok(None);};
        let directory=Identity::read(&folder.into_path().map_err(|e|e.to_string())?,true)?;
        if !use_picker {
            let list=files.iter().map(|f|format!("• {:?}",f.canonical)).collect::<Vec<_>>().join("\n");
            let message=if sv {format!("Tillåt att FluxFiles läser dessa lokala bilder:\n{list}\n\nSparar endast nya kopior i:\n{:?}\n\nOriginalen ändras inte. Befintliga filer skrivs aldrig över.",directory.canonical)} else {format!("Allow FluxFiles to read these local images:\n{list}\n\nCreate new copies only in:\n{:?}\n\nOriginals are unchanged. Existing files are never overwritten.",directory.canonical)};
            // Canonicalization may expand a short alias; don't hide a long list.
            if message.len()>3500{return Err(if sv{"Sökvägarna är för långa för säker bekräftelse. Flytta till kortare sökvägar eller använd systemväljaren i en större markering."}else{"Paths are too long for safe confirmation. Use shorter paths or the native picker in a larger selection."}.into());}
            if !app.dialog().message(message).title(if sv{"Bekräfta bildfiler"}else{"Confirm image files"}).buttons(MessageDialogButtons::OkCancelCustom(if sv{"Tillåt"}else{"Allow"}.into(),if sv{"Avbryt"}else{"Cancel"}.into())).blocking_show(){return Ok(None);}
        }
        for file in &files{file.unchanged()?;} directory.unchanged()?;
        let mut inner=inner.lock().map_err(|_|"Image session lock unavailable")?;
        inner.next=inner.next.checked_add(1).ok_or("Session IDs exhausted")?;
        let id=format!("image-{}",inner.next);
        let view=SessionView{id:id.clone(),names:files.iter().map(|f|label(&f.canonical)).collect(),destination:directory.canonical.to_string_lossy().into_owned()};
        inner.session=Some(Session{id,owner,files,directory,expires:Instant::now()+SESSION_TTL,previewed:None,preview_ready:Default::default(),running:None,pending_cancel:false});
        Ok(Some(view))
    }).await.map_err(|e|e.to_string())?
    }
}

// Keep preview cancellation in the trusted session too: decoding a large
// selection can take time, and closing/cancelling must stop remaining work.
struct PreviewRunning(Arc<Mutex<Inner>>,String);
impl Drop for PreviewRunning{fn drop(&mut self){if let Ok(mut state)=self.0.lock(){if let Some(s)=state.session.as_mut().filter(|s|s.id==self.1){s.running=None;s.pending_cancel=false;}}}}
#[tauri::command]
pub async fn preview_image_resize(window:WebviewWindow,state:State<'_,ImageResizeState>,session_id:String,options:Sizing)->Result<Vec<ImageRow>,String>{
    let guard=claim(&state)?;let session=get_session(&state,&window,&session_id)?;
    let options=ResizeOptions::try_from(options)?;
    let inner=state.inner.clone();
    let cancel=CancelToken::new();
    {let mut s=inner.lock().map_err(|_|"Image session lock unavailable")?;let current=s.session.as_mut().filter(|s|s.id==session_id).ok_or("Selection ended")?;
     current.previewed=None;current.preview_ready.clear();if current.pending_cancel{cancel.cancel();}current.running=Some(cancel.clone());}
    let running=PreviewRunning(inner.clone(),session_id.clone());
    tauri::async_runtime::spawn_blocking(move||{
        let (_busy,_running)=(guard,running);
        session.directory.unchanged()?;
        let mut rows=Vec::with_capacity(session.files.len());
        let mut destinations=std::collections::HashSet::new();let mut ready=std::collections::HashSet::new();
        for source in &session.files {
            if cancel.is_cancelled(){return Err("Preview cancelled".into());}
            let p=&source.canonical;
            if let Err(e)=source.unchanged(){rows.push(row(p,"failed",None,Some(e)));continue;}
            let preview=image_resize::preview(p,&session.directory.canonical,options,&cancel);
            if cancel.is_cancelled(){return Err("Preview cancelled".into());}
            if let Err(e)=session.directory.unchanged().and_then(|_|source.unchanged()){rows.push(row(p,"failed",None,Some(e)));continue;}
            match preview{
                Ok(plan)=>{
                    let conflict=fs::symlink_metadata(&plan.destination).is_ok()||!destinations.insert(plan.destination.clone());
                    if !conflict{ready.insert(p.clone());}
                    rows.push(row(p,if conflict{"skipped"}else{"ready"},Some(&plan),if conflict{Some("Destination already exists or two sources have the same output name".into())}else{None}));
                }
                Err(ResizeError::Cancelled)=>return Err("Preview cancelled".into()),
                Err(e@ResizeError::Unsupported(_))=>rows.push(row(p,"skipped",None,Some(e.to_string()))),
                Err(e)=>rows.push(row(p,"failed",None,Some(e.to_string()))),
            }
        }
        let mut state=inner.lock().map_err(|_|"Image session lock unavailable")?;
        if cancel.is_cancelled(){return Err("Preview cancelled".into());}
        if let Some(current)=state.session.as_mut().filter(|s|s.id==session_id){current.previewed=Some(options);current.preview_ready=ready;}else{return Err("Selection ended".into());}
        Ok(rows)
    }).await.map_err(|e|e.to_string())?
}

#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
struct ImageProgress {session_id:String,done:usize,total:usize,row:ImageRow}
// Transitional lock compatible with f50232c. No resize can overlap operations
// that use current AppState.active_cancel, until shared per-resource jobs replace it.
struct GlobalOperation(Arc<Mutex<Option<CancelToken>>>);
impl Drop for GlobalOperation{fn drop(&mut self){if let Ok(mut guard)=self.0.lock(){*guard=None;}}}
struct Running(Arc<Mutex<Inner>>,String);
impl Drop for Running{fn drop(&mut self){if let Ok(mut state)=self.0.lock(){if let Some(s)=state.session.as_mut().filter(|s|s.id==self.1){s.running=None; s.previewed=None; s.preview_ready.clear(); s.pending_cancel=false;}}}}

#[tauri::command]
pub async fn run_image_resize(app:AppHandle,window:WebviewWindow,state:State<'_,ImageResizeState>,app_state:State<'_,crate::AppState>,session_id:String,options:Sizing)->Result<Vec<ImageRow>,String>{
    let guard=claim(&state)?;let session=get_session(&state,&window,&session_id)?;let options=ResizeOptions::try_from(options)?;
    if session.previewed!=Some(options){return Err("Preview the current resize settings first".into());}
    let token=CancelToken::new();let slot=app_state.active_cancel.clone();
    {let mut active=slot.lock().map_err(|_|"File operation lock unavailable")?;if active.is_some(){return Err("Another file operation is active; finish it before resizing".into());}*active=Some(token.clone());}
    let global=GlobalOperation(slot);
    {let mut inner=state.inner.lock().map_err(|_|"Image session lock unavailable")?;let current=inner.session.as_mut().filter(|s|s.id==session_id).ok_or("Selection ended")?;if current.pending_cancel{token.cancel();}current.running=Some(token.clone());}
    let running=Running(state.inner.clone(),session_id.clone());
    tauri::async_runtime::spawn_blocking(move||{
        let (_busy,_global,_running)=(guard,global,running);
        let mut rows=Vec::with_capacity(session.files.len());
        for (i,source) in session.files.iter().enumerate(){
            let result=if token.is_cancelled(){row(&source.canonical,"cancelled",None,None)}else if !session.preview_ready.contains(&source.canonical){row(&source.canonical,"skipped",None,Some("Not ready in the last preview".into()))}else if let Err(e)=session.directory.unchanged().and_then(|_|source.unchanged()){row(&source.canonical,"failed",None,Some(e))}else{
                let result=image_resize::resize_one_checked(&source.canonical,&session.directory.canonical,options,&token,||session.directory.unchanged().and_then(|_|source.unchanged()).map_err(|_|ResizeError::Invalid("Authorized source or destination identity changed")));
                let outcome=image_resize::FileOutcome{source:source.canonical.clone(),state:match result{Ok(p)=>FileState::Saved(p),Err(ResizeError::Cancelled)=>FileState::Cancelled,Err(e@(ResizeError::Unsupported(_)|ResizeError::Conflict(_)))=>FileState::Skipped(e),Err(e)=>FileState::Failed(e)}};
                finish_row(&outcome)
            };
            let _=app.emit_to(session.owner.as_str(),"fluxfiles:image-resize-progress",ImageProgress{session_id:session_id.clone(),done:i+1,total:session.files.len(),row:result.clone()});
            rows.push(result);
        }
        Ok(rows)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub fn cancel_image_resize(window:WebviewWindow,state:State<'_,ImageResizeState>,session_id:String)->Result<(),String>{
    main_window(&window)?;
    let mut inner=state.inner.lock().map_err(|_|"Image session lock unavailable")?;
    let current=inner.session.as_mut().filter(|s|s.owner==window.label()&&s.id==session_id&&(Instant::now()<s.expires||s.running.is_some())).ok_or("Image selection expired; confirm it again")?;
    if let Some(token)=&current.running{token.cancel();}else{current.pending_cancel=true;}
    Ok(())
}
#[tauri::command]
pub fn close_image_resize(window:WebviewWindow,state:State<'_,ImageResizeState>,session_id:String)->Result<(),String>{
    main_window(&window)?;let mut inner=state.inner.lock().map_err(|_|"Image session lock unavailable")?;
    if let Some(session)=inner.session.as_ref().filter(|s|s.id==session_id&&s.owner==window.label()){
        if let Some(token)=&session.running{token.cancel();}
        // Revoke immediately. Workers already own their cancellation token and
        // immutable selection; closing cannot leave an authorization replayable.
        inner.session=None;
    }
    Ok(())
}


#[cfg(all(test,windows))]
mod windows_identity_tests {
    use super::*;
    use std::{fs::{File,FileTimes},time::Duration};

    #[test]
    fn windows_image_source_same_name_and_size_replacement_is_rejected() {
        let temp=tempfile::tempdir().unwrap();
        let parent=temp.path().canonicalize().unwrap();
        let chosen=parent.join("selected.png");
        let moved=parent.join("original-held.png");
        fs::write(&chosen,b"same length").unwrap();
        let stamp=SystemTime::now()-Duration::from_secs(60);
        File::options().write(true).open(&chosen).unwrap().set_times(FileTimes::new().set_modified(stamp)).unwrap();
        let identity=Identity::read(&chosen,false).unwrap();
        // Metadata-only handle must share delete, so this ordinary rename works.
        fs::rename(&chosen,&moved).unwrap();
        fs::write(&chosen,b"same length").unwrap();
        File::options().write(true).open(&chosen).unwrap().set_times(FileTimes::new().set_modified(stamp)).unwrap();
        assert_eq!(fs::metadata(&chosen).unwrap().len(),identity.len);
        assert_eq!(fs::metadata(&chosen).unwrap().modified().ok(),identity.modified);
        assert!(identity.unchanged().is_err(),"same name/size/mtime replacement must fail stable ID check");
        assert_eq!(fs::read(moved).unwrap(),b"same length");
        assert_eq!(fs::read(chosen).unwrap(),b"same length");
    }

    #[test]
    fn windows_image_directory_identity_ignores_entry_updates_but_blocks_replacement() {
        let temp=tempfile::tempdir().unwrap();
        let parent=temp.path().canonicalize().unwrap();
        let chosen=parent.join("destination");
        let moved=parent.join("original-directory");
        fs::create_dir(&chosen).unwrap();
        let identity=Identity::read(&chosen,true).unwrap();
        // Adding a new copy changes directory mtime; it is still the same ID.
        fs::write(chosen.join("new-copy.png"),b"synthetic copy").unwrap();
        identity.unchanged().unwrap();
        // Fully shared retained handle permits rename, but must detect a new dir
        // at the exact same path before any subsequent output is committed.
        fs::rename(&chosen,&moved).unwrap();
        fs::create_dir(&chosen).unwrap();
        assert!(identity.unchanged().is_err());
        assert_eq!(fs::read(moved.join("new-copy.png")).unwrap(),b"synthetic copy");
        assert_eq!(fs::read_dir(chosen).unwrap().count(),0);
    }
}
