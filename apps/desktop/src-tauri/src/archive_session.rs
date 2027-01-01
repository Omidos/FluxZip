//! Native Linux VFS sessions bind index and preview to exact content handles.
//! No passwords or member content retained by the session.
use super::{ArchiveVfsIndex,FilePreview,index_listing,describe_bytes,media_snapshot::{PinnedFile,exists_regular}};
use fluxzip_core::{ArchiveError,ArchiveFormat,CancelToken,Result,detect_format_from_path};
use fluxzip_core::safety::{vfs_name,PREVIEW_BYTE_LIMIT};
use fluxzip_router::FluxZipRouter;
use std::{collections::HashSet,io::{Read,Seek,SeekFrom},path::{Path,PathBuf},sync::{Arc,Mutex,Condvar},time::{Duration,Instant}};
pub(crate) const SESSION_CHANGED:&str="Archive selection changed or expired; reindex before previewing.";
fn stale()->ArchiveError{ArchiveError::InvalidInput(SESSION_CHANGED.into())}
fn check(cancel:&CancelToken)->Result<()>{if cancel.is_cancelled(){Err(ArchiveError::Cancelled)}else{Ok(())}}
fn token()->Result<String>{let mut bytes=[0u8;24];getrandom::fill(&mut bytes).map_err(|_|ArchiveError::Other("Secure archive session token unavailable".into()))?;Ok(bytes.iter().map(|b|format!("{b:02x}")).collect())}
fn valid_request(v:&str)->bool{!v.is_empty()&&v.len()<=64&&v.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')}
fn unchanged_error(err:ArchiveError)->ArchiveError{if matches!(err,ArchiveError::Cancelled){err}else{stale()}}
/// Existing .zip.001 convention, explicit cap and no following symlinks.
fn volume_manifest(path:&Path,format:ArchiveFormat,cancel:&CancelToken)->Result<Vec<PathBuf>>{
    check(cancel)?;
    let raw=path.to_str().ok_or_else(stale)?;
    if format==ArchiveFormat::Zip{
        if let Some(base)=raw.strip_suffix(".001"){
            let mut list=Vec::new();
            for index in 1..=1000{
                check(cancel)?;let candidate=PathBuf::from(format!("{base}.{index:03}"));
                if !exists_regular(&candidate,cancel).map_err(unchanged_error)?{break}
                if index==1000{return Err(ArchiveError::InvalidInput("Too many split volumes for interactive archive preview".into()))}
                list.push(candidate);
            }
            if list.is_empty(){return Err(stale())}return Ok(list)
        }
    }
    Ok(vec![path.to_owned()])
}
/// Native chooser supplies the path; no document bytes are read here.
/// Keep the same pinned regular local file through the consent dialog.
pub(crate) struct SelectedIso{origin:PathBuf,file:PinnedFile,len:u64}
impl SelectedIso{
    pub(crate) fn pick_native(path:&Path,cancel:&CancelToken)->Result<Self>{
        if !path.extension().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("iso")){return Err(ArchiveError::Unsupported("Select an ordinary local .iso file".into()))}
        let file=PinnedFile::open(path,cancel).map_err(unchanged_error)?;
        let len=file.handle().lock().map_err(|_|stale())?.metadata()?.len();
        if len<20*2048||len>4*1024*1024*1024||len%2048!=0{return Err(ArchiveError::Unsupported("Only bounded contiguous ISO9660 images up to 4 GiB are supported".into()))}
        Ok(Self{origin:path.to_owned(),file,len})
    }
    pub(crate) fn len(&self)->u64{self.len}
}
#[derive(Debug,serde::Serialize)]#[serde(rename_all="camelCase")]
pub(crate) struct IsoPreview{pub name:String,pub kind:&'static str,pub size_bytes:u64,pub displayed_bytes:usize,pub text:String,pub truncated:bool}
fn iso_preview(entry:&str,data:Vec<u8>)->IsoPreview{
    let name=entry.rsplit('/').next().unwrap_or(entry).to_owned();let size_bytes=data.len()as u64;
    if let Ok(text)=std::str::from_utf8(&data){if text.chars().all(|c|!c.is_control()||matches!(c,'\n'|'\r'|'\t')){
        let mut end=text.len().min(64*1024);while !text.is_char_boundary(end){end-=1}
        return IsoPreview{name,kind:"text",size_bytes,displayed_bytes:end,text:text[..end].to_owned(),truncated:end<data.len()}
    }}
    let end=data.len().min(256);let text=data[..end].chunks(16).map(|row|row.iter().map(|b|format!("{b:02X}")).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
    IsoPreview{name,kind:"hex",size_bytes,displayed_bytes:end,text,truncated:end<data.len()}
}
struct IndexedArchive{origin:PathBuf,format:ArchiveFormat,volumes:Vec<PinnedFile>,members:HashSet<String>}
impl IndexedArchive{
    fn open(router:&FluxZipRouter,path:&Path,password:Option<&str>,cancel:&CancelToken)->Result<(Self,ArchiveVfsIndex)>{
        check(cancel)?;
        let first=PinnedFile::open(path,cancel).map_err(unchanged_error)?;
        let mut format=detect_format_from_path(path);
        if format==ArchiveFormat::Unknown{
            // Preserve magic fallback, but sniff only the actual pinned handle.
            let handle=first.handle();let mut file=handle.lock().map_err(|_|stale())?;
            file.seek(SeekFrom::Start(0))?;let mut magic=[0u8;8];let n=file.read(&mut magic)?;file.seek(SeekFrom::Start(0))?;
            if n>=4&&matches!(&magic[..4],b"PK\x03\x04"|b"PK\x05\x06"|b"PK\x07\x08"){format=ArchiveFormat::Zip}
            else if n>=6&&&magic[..6]==b"7z\xBC\xAF\x27\x1C"{format=ArchiveFormat::SevenZip}
        }
        if !matches!(format,ArchiveFormat::Zip|ArchiveFormat::SevenZip|ArchiveFormat::TarZst){return Err(ArchiveError::Unsupported("Pinned archive browsing supports ZIP, 7z and TAR.ZST".into()))}
        let manifest=volume_manifest(path,format,cancel)?;let split=manifest.len()>1;
        let mut volumes=Vec::with_capacity(manifest.len());let mut first=Some(first);
        for selected in manifest{
            check(cancel)?;
            let file=if selected==path{first.take().ok_or_else(stale)?}else{PinnedFile::open(&selected,cancel).map_err(unchanged_error)?};
            if split&&file.link_count()!=1{return Err(stale())}volumes.push(file);
        }
        let mut session=Self{origin:path.to_owned(),format,volumes,members:HashSet::new()};
        session.verify(cancel)?;
        let files=session.volumes.iter().map(PinnedFile::handle).collect::<Vec<_>>();
        let listed=router.list_for_vfs_pinned(path,format,&files,password,cancel);
        session.verify(cancel)?;
        let index=index_listing(listed?,cancel)?;
        session.members=index.entries.iter().filter(|row|!row.is_dir).map(|row|row.path.clone()).collect();
        Ok((session,index))
    }
    fn verify(&self,cancel:&CancelToken)->Result<()>{
        check(cancel)?;
        let actual=volume_manifest(&self.origin,self.format,cancel)?;
        if actual.len()!=self.volumes.len()||!actual.iter().zip(&self.volumes).all(|(path,file)|path==file.path()){return Err(stale())}
        for file in &self.volumes{file.verify(cancel).map_err(unchanged_error)?}Ok(())
    }
    fn preview_bytes(&self,router:&FluxZipRouter,entry:&str,password:Option<&str>,cancel:&CancelToken)->Result<Vec<u8>>{
        self.verify(cancel)?;
        let canonical=vfs_name(entry)?;
        if canonical!=entry||!self.members.contains(entry){return Err(ArchiveError::InvalidInput("Choose an exact file from the indexed archive".into()))}
        let files=self.volumes.iter().map(PinnedFile::handle).collect::<Vec<_>>();
        let result=router.preview_entry_pinned(&self.origin,self.format,&files,&canonical,password,cancel);
        self.verify(cancel)?;let data=result?;
        if data.len() as u64>PREVIEW_BYTE_LIMIT{return Err(ArchiveError::InvalidInput("Archive preview exceeds the safety limit".into()))}
        Ok(data)
    }
    fn preview(&self,router:&FluxZipRouter,entry:&str,password:Option<&str>,cancel:&CancelToken)->Result<FilePreview>{
        let bytes=self.preview_bytes(router,entry,password,cancel)?;Ok(describe_bytes(entry.rsplit('/').next().unwrap_or(entry).to_owned(),bytes))
    }
}
struct Pending{id:String,cancel:CancelToken}
struct Live{id:String,origin:PathBuf,native_iso:bool,expires:Instant,session:Arc<Mutex<IndexedArchive>>,active:Option<(String,CancelToken)>}
#[derive(Default)]
struct Store{pending:Option<Pending>,live:Option<Live>,shutdown:bool}
impl Store{
    fn clear_live(&mut self){if let Some(live)=self.live.take(){if let Some((_,cancel))=live.active{cancel.cancel()}}}
    fn expire(&mut self){if self.live.as_ref().is_some_and(|s|Instant::now()>=s.expires){self.clear_live()}}
}
#[derive(Default)]
struct Shared{store:Mutex<Store>,wake:Condvar,worker:Mutex<()>}
pub(crate) struct ArchiveSessions{inner:Arc<Shared>}
impl Default for ArchiveSessions{
    fn default()->Self{
        let inner=Arc::new(Shared::default());let worker=inner.clone();
        // One expiry worker for the whole application; checked expiry remains
        // fail-closed if the OS cannot allocate this thread.
        let _=std::thread::Builder::new().name("archive-session-expiry".into()).spawn(move||{
            let Ok(mut state)=worker.store.lock() else{return};
            loop{
                if state.shutdown{return}state.expire();
                if let Some(deadline)=state.live.as_ref().map(|live|live.expires){
                    let Ok((next,_))=worker.wake.wait_timeout(state,deadline.saturating_duration_since(Instant::now())) else{return};state=next;
                }else{let Ok(next)=worker.wake.wait(state) else{return};state=next}
            }
        });
        Self{inner}
    }
}
impl Drop for ArchiveSessions{
    fn drop(&mut self){if let Ok(mut state)=self.inner.store.lock(){state.shutdown=true;if let Some(pending)=state.pending.take(){pending.cancel.cancel()}state.clear_live();self.inner.wake.notify_all()}}
}
pub(crate) struct IndexTicket{store:Arc<Shared>,id:String}
impl Drop for IndexTicket{fn drop(&mut self){if let Ok(mut store)=self.store.store.lock(){if store.pending.as_ref().is_some_and(|p|p.id==self.id){store.pending=None}}}}
impl IndexTicket{
    pub(crate) fn index(self,router:&FluxZipRouter,path:&Path,password:Option<&str>,cancel:&CancelToken)->Result<ArchiveVfsIndex>{
        check(cancel)?;
        let _worker=self.store.worker.try_lock().map_err(|_|ArchiveError::InvalidInput("Previous archive operation is still stopping; retry.".into()))?;
        check(cancel)?;
        let (session,index)=IndexedArchive::open(router,path,password,cancel)?;
        self.finish(session,index,false,cancel)
    }
    pub(crate) fn index_iso(self,router:&FluxZipRouter,selected:SelectedIso,cancel:&CancelToken)->Result<ArchiveVfsIndex>{
        check(cancel)?;let _worker=self.store.worker.try_lock().map_err(|_|ArchiveError::InvalidInput("Previous archive operation is still stopping; retry.".into()))?;
        let mut session=IndexedArchive{origin:selected.origin,format:ArchiveFormat::Iso,volumes:vec![selected.file],members:HashSet::new()};
        session.verify(cancel)?;let handles=session.volumes.iter().map(PinnedFile::handle).collect::<Vec<_>>();
        let listed=router.list_for_vfs_pinned(&session.origin,ArchiveFormat::Iso,&handles,None,cancel);session.verify(cancel)?;
        let index=index_listing(listed?,cancel)?;session.members=index.entries.iter().filter(|row|!row.is_dir).map(|row|row.path.clone()).collect();self.finish(session,index,true,cancel)
    }
    fn finish(&self,session:IndexedArchive,mut index:ArchiveVfsIndex,native_iso:bool,cancel:&CancelToken)->Result<ArchiveVfsIndex>{
        let mut store=self.store.store.lock().map_err(|_|stale())?;check(cancel)?;
        if !store.pending.as_ref().is_some_and(|p|p.id==self.id){return Err(stale())}
        store.pending=None;store.live=Some(Live{id:self.id.clone(),origin:session.origin.clone(),native_iso,expires:Instant::now()+Duration::from_secs(300),session:Arc::new(Mutex::new(session)),active:None});
        index.session=Some(self.id.clone());self.store.wake.notify_all();Ok(index)
    }
}
pub(crate) struct PreviewTicket{store:Arc<Shared>,session_id:String,request_id:String,native_iso:bool,session:Arc<Mutex<IndexedArchive>>}
impl Drop for PreviewTicket{
    fn drop(&mut self){if let Ok(mut store)=self.store.store.lock(){if let Some(live)=store.live.as_mut().filter(|s|s.id==self.session_id){if live.active.as_ref().is_some_and(|(id,_)|id==&self.request_id){live.active=None}}}}
}
impl PreviewTicket{
    pub(crate) fn preview(self,router:&FluxZipRouter,entry:&str,password:Option<&str>,cancel:&CancelToken)->Result<FilePreview>{
        if self.native_iso{return Err(stale())}self.with_preview(cancel,|session|session.preview(router,entry,password,cancel))
    }
    pub(crate) fn preview_iso(self,router:&FluxZipRouter,entry:&str,cancel:&CancelToken)->Result<IsoPreview>{
        if !self.native_iso{return Err(stale())}self.with_preview(cancel,|session|session.preview_bytes(router,entry,None,cancel).map(|data|iso_preview(entry,data)))
    }
    fn with_preview<T>(self,cancel:&CancelToken,read:impl FnOnce(&IndexedArchive)->Result<T>)->Result<T>{
        check(cancel)?;
        let _worker=self.store.worker.try_lock().map_err(|_|ArchiveError::InvalidInput("Previous archive operation is still stopping; retry.".into()))?;
        check(cancel)?;
        // Serialise same-session shared File cursor access even when earlier
        // IPC work was abandoned or its cancellation is still in progress.
        let result=read(&*self.session.lock().map_err(|_|stale())?);
        let mut store=self.store.store.lock().map_err(|_|stale())?;store.expire();
        if !store.live.as_ref().is_some_and(|live|live.id==self.session_id&&live.active.as_ref().is_some_and(|(id,_)|id==&self.request_id)){return Err(stale())}
        check(cancel)?;
        if matches!(&result,Err(ArchiveError::InvalidInput(message)) if message==SESSION_CHANGED){store.clear_live()}
        result
    }
}
impl ArchiveSessions{
    pub(crate) fn begin(&self,window:&str,request:&str,cancel:CancelToken)->Result<IndexTicket>{
        if window!="main"||!valid_request(request){return Err(stale())}
        let id=token()?;let mut store=self.inner.store.lock().map_err(|_|stale())?;
        if let Some(previous)=store.pending.take(){previous.cancel.cancel()}store.clear_live();
        store.pending=Some(Pending{id:id.clone(),cancel});self.inner.wake.notify_all();Ok(IndexTicket{store:self.inner.clone(),id})
    }
    pub(crate) fn acquire(&self,window:&str,session:&str,path:&Path,request:&str,cancel:CancelToken)->Result<PreviewTicket>{
        self.acquire_kind(window,session,Some(path),request,cancel)
    }
    pub(crate) fn acquire_iso(&self,window:&str,session:&str,request:&str,cancel:CancelToken)->Result<PreviewTicket>{
        self.acquire_kind(window,session,None,request,cancel)
    }
    fn acquire_kind(&self,window:&str,session:&str,path:Option<&Path>,request:&str,cancel:CancelToken)->Result<PreviewTicket>{
        if window!="main"||!valid_request(request){return Err(stale())}
        let mut store=self.inner.store.lock().map_err(|_|stale())?;store.expire();
        let live=store.live.as_mut().filter(|s|s.id==session&&match path{Some(p)=>!s.native_iso&&s.origin==p,None=>s.native_iso}).ok_or_else(stale)?;
        let generation=token()?;if let Some((_,previous))=live.active.take(){previous.cancel()}
        live.active=Some((generation.clone(),cancel));
        Ok(PreviewTicket{store:self.inner.clone(),session_id:session.to_owned(),request_id:generation,native_iso:live.native_iso,session:live.session.clone()})
    }
    pub(crate) fn revoke_iso(&self,window:&str,session:&str)->bool{
        if window!="main"{return false}let Ok(mut store)=self.inner.store.lock()else{return false};
        if store.live.as_ref().is_some_and(|s|s.id==session&&s.native_iso){store.clear_live();self.inner.wake.notify_all();true}else{false}
    }
    pub(crate) fn revoke(&self,window:&str,session:&str)->bool{
        if window!="main"{return false}
        let Ok(mut store)=self.inner.store.lock() else{return false};
        if store.live.as_ref().is_some_and(|s|s.id==session){store.clear_live();self.inner.wake.notify_all();return true}
        if store.pending.as_ref().is_some_and(|s|s.id==session){if let Some(pending)=store.pending.take(){pending.cancel.cancel()}return true}false
    }
}

#[cfg(test)]
mod tests{
 use super::*;
 use fluxzip_core::{ArchiveEngine,CompressionSettings};
 use std::{fs,io::{Seek,SeekFrom,Write},os::unix::fs::symlink};
 fn create(router:&FluxZipRouter,root:&Path,name:&str,format:ArchiveFormat,data:&[u8])->PathBuf{
    let file=root.join("member.txt");fs::write(&file,data).unwrap();let output=root.join(name);
    router.compress(&[file],&output,&CompressionSettings{format,..Default::default()},&CancelToken::new(),None).unwrap();output
 }
 fn begin(store:&ArchiveSessions,router:&FluxZipRouter,path:&Path)->ArchiveVfsIndex{
    let cancel=CancelToken::new();store.begin("main","index-1",cancel.clone()).unwrap().index(router,path,None,&cancel).unwrap()
 }
 #[test]
 fn actual_handles_for_zip_7z_tar_zst_and_replacement(){
    let dir=tempfile::tempdir().unwrap();let router=FluxZipRouter::new();let root=dir.path();
    for (format,name) in [(ArchiveFormat::Zip,"old.zip"),(ArchiveFormat::SevenZip,"old.7z"),(ArchiveFormat::TarZst,"old.tar.zst")]{
        let original=create(&router,root,name,format,b"indexed bytes");let cancel=CancelToken::new();
        let (session,index)=IndexedArchive::open(&router,&original,None,&cancel).unwrap();
        assert!(index.entries.iter().any(|e|e.path=="member.txt"));
        let handles=session.volumes.iter().map(PinnedFile::handle).collect::<Vec<_>>();
        assert_eq!(router.preview_entry_pinned(&original,format,&handles,"member.txt",None,&cancel).unwrap(),b"indexed bytes");
        fs::rename(&original,root.join(format!("{name}.previous"))).unwrap();create(&router,root,name,format,b"changed bytes");
        // Direct decoder proof: even after path swap the actual old File
        // supplies bytes in all formats. Session itself rejects the swap.
        assert_eq!(router.preview_entry_pinned(&original,format,&handles,"member.txt",None,&cancel).unwrap(),b"indexed bytes");
        assert!(matches!(session.preview(&router,"member.txt",None,&cancel),Err(ArchiveError::InvalidInput(message)) if message==SESSION_CHANGED));
    }
 }
 #[test]
 fn member_scope_expiry_generation_and_window(){
    let dir=tempfile::tempdir().unwrap();let router=FluxZipRouter::new();let file=create(&router,dir.path(),"one.zip",ArchiveFormat::Zip,b"first");
    let store=ArchiveSessions::default();let id=begin(&store,&router,&file).session.unwrap();
    assert!(store.acquire("other",&id,&file,"preview-1",CancelToken::new()).is_err());
    assert!(store.acquire("main","forged",&file,"preview-1",CancelToken::new()).is_err());
    assert!(store.acquire("main",&id,&dir.path().join("another.zip"),"preview-1",CancelToken::new()).is_err());
    let cancel=CancelToken::new();let ticket=store.acquire("main",&id,&file,"preview-2",cancel.clone()).unwrap();
    assert!(ticket.preview(&router,"not-indexed.txt",None,&cancel).is_err());
    let first=CancelToken::new();let old=store.acquire("main",&id,&file,"same-request",first.clone()).unwrap();
    let second=CancelToken::new();let now=store.acquire("main",&id,&file,"same-request",second.clone()).unwrap();
    assert!(first.is_cancelled());drop(old);assert_eq!(now.preview(&router,"member.txt",None,&second).unwrap().text.as_deref(),Some("first"));
    let mut state=store.inner.store.lock().unwrap();state.live.as_mut().unwrap().expires=Instant::now()+Duration::from_millis(1);
    store.inner.wake.notify_all();drop(state);
    let deadline=Instant::now()+Duration::from_secs(2);
    while store.inner.store.lock().unwrap().live.is_some()&&Instant::now()<deadline{std::thread::sleep(Duration::from_millis(2))}
    assert!(store.inner.store.lock().unwrap().live.is_none());assert!(store.acquire("main",&id,&file,"preview-3",CancelToken::new()).is_err());
 }
 #[test]
 fn split_zip_all_handles_and_external_sibling_rejected(){
    let d=tempfile::tempdir().unwrap();let router=FluxZipRouter::new();let root=d.path();
    let source=root.join("random.bin");let mut seed=0x12345678u32;let payload=(0..700_000).map(|_|{seed^=seed<<13;seed^=seed>>17;seed^=seed<<5;seed as u8}).collect::<Vec<_>>();fs::write(&source,&payload).unwrap();
    let output=root.join("parts.zip");let summary=router.compress(&[source],&output,&CompressionSettings{volume_size:Some(128*1024),block_size:65536,..Default::default()},&CancelToken::new(),None).unwrap();
    assert!(summary.output_paths.len()>1);let first=&summary.output_paths[0];let second=&summary.output_paths[1];
    let cancel=CancelToken::new();let (session,index)=IndexedArchive::open(&router,first,None,&cancel).unwrap();
    assert_eq!(index.entries[0].path,"random.bin");assert_eq!(session.volumes.len(),summary.output_paths.len());
    let handles=session.volumes.iter().map(PinnedFile::handle).collect::<Vec<_>>();
    let old=root.join("old-volume");fs::rename(second,&old).unwrap();symlink(&old,second).unwrap();
    assert_eq!(router.preview_entry_pinned(first,ArchiveFormat::Zip,&handles,"random.bin",None,&cancel).unwrap(),payload);
    assert!(session.verify(&cancel).is_err());assert!(IndexedArchive::open(&router,first,None,&cancel).is_err());
    fs::remove_file(second).unwrap();fs::rename(&old,second).unwrap();
    let extra=root.join(format!("parts.zip.{:03}",summary.output_paths.len()+1));fs::write(&extra,b"x").unwrap();assert!(session.verify(&cancel).is_err());
 }
 #[test]
 fn aliases_fifo_same_size_change_rejected(){
    let d=tempfile::tempdir().unwrap();let router=FluxZipRouter::new();let root=d.path();let file=create(&router,root,"one.zip",ArchiveFormat::Zip,b"abcd");
    let cancel=CancelToken::new();let link=root.join("alias.zip");symlink(&file,&link).unwrap();assert!(IndexedArchive::open(&router,&link,None,&cancel).is_err());
    let parent=root.join("parent");fs::create_dir(&parent).unwrap();let via=root.join("parent-link");symlink(&parent,&via).unwrap();
    let sub=create(&router,&parent,"inside.zip",ArchiveFormat::Zip,b"abcd");assert!(IndexedArchive::open(&router,&via.join(sub.file_name().unwrap()),None,&cancel).is_err());
    let pipe=root.join("fifo.zip");rustix::fs::mknodat(rustix::fs::CWD,&pipe,rustix::fs::FileType::Fifo,rustix::fs::Mode::RUSR|rustix::fs::Mode::WUSR,0).unwrap();
    assert!(IndexedArchive::open(&router,&pipe,None,&cancel).is_err());
    let (session,_)=IndexedArchive::open(&router,&file,None,&cancel).unwrap();let old=fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(10));let mut modified=fs::OpenOptions::new().write(true).open(&file).unwrap();modified.seek(SeekFrom::Start(5)).unwrap();modified.write_all(&[0xAA]).unwrap();modified.set_times(fs::FileTimes::new().set_modified(old)).unwrap();assert!(session.verify(&cancel).is_err());
 }
 #[test]
 fn encrypted_sessions_use_supplied_password_and_preserve_preview_cap(){
    let d=tempfile::tempdir().unwrap();let router=FluxZipRouter::new();let root=d.path();let source=root.join("secret.txt");fs::write(&source,b"private synthetic member").unwrap();
    let cancel=CancelToken::new();
    for (format,name) in [(ArchiveFormat::Zip,"secret.zip"),(ArchiveFormat::SevenZip,"secret.7z")]{
        let path=root.join(name);router.compress(&[source.clone()],&path,&CompressionSettings{format,password:Some("fixture-only-password".into()),encrypt_headers:format==ArchiveFormat::SevenZip,..Default::default()},&cancel,None).unwrap();
        let (session,index)=IndexedArchive::open(&router,&path,Some("fixture-only-password"),&cancel).unwrap();
        assert!(index.encrypted);assert!(session.preview(&router,"secret.txt",Some("wrong"),&cancel).is_err());
        assert_eq!(session.preview(&router,"secret.txt",Some("fixture-only-password"),&cancel).unwrap().text.as_deref(),Some("private synthetic member"));
    }
    let huge=root.join("large.bin");fs::write(&huge,vec![42u8;(PREVIEW_BYTE_LIMIT+1) as usize]).unwrap();
    let zip=root.join("large.zip");router.compress(&[huge],&zip,&CompressionSettings::default(),&cancel,None).unwrap();
    let (session,_)=IndexedArchive::open(&router,&zip,None,&cancel).unwrap();
    assert!(session.preview(&router,"large.bin",None,&cancel).is_err());
 }
 #[test]
 fn running_worker_blocks_new_archive_reads(){
    let d=tempfile::tempdir().unwrap();let router=FluxZipRouter::new();let path=create(&router,d.path(),"a.zip",ArchiveFormat::Zip,b"ok");
    let store=ArchiveSessions::default();let held=store.inner.worker.lock().unwrap();let cancel=CancelToken::new();
    let attempt=store.begin("main","queued",cancel.clone()).unwrap().index(&router,&path,None,&cancel);
    assert!(matches!(attempt,Err(ArchiveError::InvalidInput(message)) if message.contains("still stopping")));
    assert!(store.inner.store.lock().unwrap().live.is_none());drop(held);
    assert!(begin(&store,&router,&path).session.is_some());
 }
 #[test]
 fn abandoned_ticket_and_revocation_cancel_without_reauthorizing(){
    let d=tempfile::tempdir().unwrap();let router=FluxZipRouter::new();let file=create(&router,d.path(),"a.zip",ArchiveFormat::Zip,b"ok");
    let store=ArchiveSessions::default();let cancelled=CancelToken::new();let abandoned=store.begin("main","old-index",cancelled.clone()).unwrap();
    let live=begin(&store,&router,&file);assert!(cancelled.is_cancelled());assert!(abandoned.index(&router,&file,None,&cancelled).is_err());
    let id=live.session.unwrap();let cancel=CancelToken::new();let preview=store.acquire("main",&id,&file,"read",cancel.clone()).unwrap();
    assert!(!store.revoke("other",&id));assert!(store.revoke("main",&id));assert!(cancel.is_cancelled());
    assert!(preview.preview(&router,"member.txt",None,&cancel).is_err());assert!(store.acquire("main",&id,&file,"again",CancelToken::new()).is_err());
 }
}
#[cfg(test)]mod iso_native_tests{
 use super::*;use std::{fs,io::{Seek,SeekFrom,Write},os::unix::fs::symlink};
 const B:usize=2048;
 fn dual32(b:&mut[u8],n:u32){b[..4].copy_from_slice(&n.to_le_bytes());b[4..8].copy_from_slice(&n.to_be_bytes())}fn dual16(b:&mut[u8],n:u16){b[..2].copy_from_slice(&n.to_le_bytes());b[2..4].copy_from_slice(&n.to_be_bytes())}
 fn rec(name:&[u8],block:u32,len:u32,dir:bool)->Vec<u8>{let mut r=vec![0;33+name.len()+usize::from(name.len()%2==0)];r[0]=r.len()as u8;dual32(&mut r[2..10],block);dual32(&mut r[10..18],len);r[18..25].copy_from_slice(&[126,1,1,0,0,0,0]);r[25]=if dir{2}else{0};dual16(&mut r[28..32],1);r[32]=name.len()as u8;r[33..33+name.len()].copy_from_slice(name);r}
 fn fixture(path:&Path)->Vec<u8>{let mut b=vec![0;24*B];let p=&mut b[16*B..17*B];p[..7].copy_from_slice(b"\x01CD001\x01");p[8..72].fill(b' ');p[40..47].copy_from_slice(b"ADAPTER");dual32(&mut p[80..88],24);dual16(&mut p[120..124],1);dual16(&mut p[124..128],1);dual16(&mut p[128..132],B as u16);dual32(&mut p[132..140],10);p[140..144].copy_from_slice(&18u32.to_le_bytes());p[148..152].copy_from_slice(&19u32.to_be_bytes());p[156..190].copy_from_slice(&rec(&[0],20,B as u32,true));p[190..813].fill(b' ');for start in [813,830,847,864]{p[start..start+16].copy_from_slice(b"2026010100000000");}p[881]=1;b[17*B..17*B+7].copy_from_slice(b"\xffCD001\x01");for (block,le) in [(18,true),(19,false)]{let table=&mut b[block*B..block*B+10];table[..2].copy_from_slice(&[1,0]);table[2..6].copy_from_slice(&if le{20u32.to_le_bytes()}else{20u32.to_be_bytes()});table[6..8].copy_from_slice(&if le{1u16.to_le_bytes()}else{1u16.to_be_bytes()});}
 let text=b"<img src=x onerror=alert(1)>";let bytes=b"\0\x01\xff\x42";let records=[rec(&[0],20,B as u32,true),rec(&[1],20,B as u32,true),rec(b"DATA.BIN;1",21,bytes.len()as u32,false),rec(b"TEXT.TXT;1",22,text.len()as u32,false)];let mut at=20*B;for r in records{b[at..at+r.len()].copy_from_slice(&r);at+=r.len()}b[21*B..21*B+bytes.len()].copy_from_slice(bytes);b[22*B..22*B+text.len()].copy_from_slice(text);fs::write(path,&b).unwrap();b}
 fn router()->FluxZipRouter{FluxZipRouter::with_sevenzip_binary("/nonexistent/synthetic-only".into())}
 fn index(store:&ArchiveSessions,router:&FluxZipRouter,path:&Path)->String{let token=CancelToken::new();let selected=SelectedIso::pick_native(path,&token).unwrap();assert_eq!(selected.len(),24*B as u64);let report=store.begin("main","iso-index",token.clone()).unwrap().index_iso(router,selected,&token).unwrap();assert_eq!(report.format,ArchiveFormat::Iso);assert_eq!(report.entries.len(),2);report.session.unwrap()}
 #[test]fn selected_iso_pathless_scope_inert_text_and_hex_and_revocation(){let d=tempfile::tempdir().unwrap();let path=d.path().join("selected.iso");let original=fixture(&path);let r=router();let store=ArchiveSessions::default();let id=index(&store,&r,&path);assert!(store.acquire("main",&id,&path,"raw-preview",CancelToken::new()).is_err());assert!(store.acquire_iso("other",&id,"iso-preview",CancelToken::new()).is_err());assert!(store.acquire_iso("main","forged","iso-preview",CancelToken::new()).is_err());let token=CancelToken::new();let ticket=store.acquire_iso("main",&id,"text",token.clone()).unwrap();let text=ticket.preview_iso(&r,"TEXT.TXT",&token).unwrap();assert_eq!(text.kind,"text");assert_eq!(text.text,"<img src=x onerror=alert(1)>");assert!(!text.truncated);let token=CancelToken::new();let binary=store.acquire_iso("main",&id,"hex",token.clone()).unwrap().preview_iso(&r,"DATA.BIN",&token).unwrap();assert_eq!((binary.kind,binary.text.as_str()),("hex","00 01 FF 42"));let token=CancelToken::new();assert!(store.acquire_iso("main",&id,"absent",token.clone()).unwrap().preview_iso(&r,"../TEXT.TXT",&token).is_err());assert!(store.revoke_iso("main",&id));assert!(store.acquire_iso("main",&id,"closed",CancelToken::new()).is_err());assert_eq!(fs::read(path).unwrap(),original);}
 #[test]fn native_iso_preconsent_and_postindex_identity_and_cancel_fail_closed(){let d=tempfile::tempdir().unwrap();let path=d.path().join("chosen.iso");let original=fixture(&path);let r=router();let store=ArchiveSessions::default();let token=CancelToken::new();let selected=SelectedIso::pick_native(&path,&token).unwrap();fs::rename(&path,d.path().join("original.iso")).unwrap();fixture(&path);assert!(store.begin("main","before-consent",token.clone()).unwrap().index_iso(&r,selected,&token).is_err());let id=index(&store,&r,&path);let old=fs::metadata(&path).unwrap().modified().unwrap();std::thread::sleep(Duration::from_millis(5));let mut f=fs::OpenOptions::new().write(true).open(&path).unwrap();f.seek(SeekFrom::Start(22*B as u64)).unwrap();f.write_all(b"X").unwrap();f.set_times(fs::FileTimes::new().set_modified(old)).unwrap();let token=CancelToken::new();assert!(store.acquire_iso("main",&id,"changed",token.clone()).unwrap().preview_iso(&r,"TEXT.TXT",&token).is_err());assert!(store.acquire_iso("main",&id,"again",CancelToken::new()).is_err());let alias=d.path().join("alias.iso");symlink(&path,&alias).unwrap();assert!(SelectedIso::pick_native(&alias,&CancelToken::new()).is_err());let pipe=d.path().join("pipe.iso");rustix::fs::mknodat(rustix::fs::CWD,&pipe,rustix::fs::FileType::Fifo,rustix::fs::Mode::RUSR|rustix::fs::Mode::WUSR,0).unwrap();assert!(SelectedIso::pick_native(&pipe,&CancelToken::new()).is_err());let token=CancelToken::new();let selected=SelectedIso::pick_native(&path,&token).unwrap();let ticket=store.begin("main","cancel",token.clone()).unwrap();token.cancel();assert!(matches!(ticket.index_iso(&r,selected,&token),Err(ArchiveError::Cancelled)));assert_eq!(fs::read(d.path().join("original.iso")).unwrap(),original);}
 #[test]fn text_hex_truncation_and_iso_expiry(){let text=iso_preview("folder/file.txt",vec![b'a';65537]);assert_eq!(text.displayed_bytes,65536);assert!(text.truncated);let hex=iso_preview("binary",vec![0xff;257]);assert_eq!(hex.displayed_bytes,256);assert!(hex.truncated);let d=tempfile::tempdir().unwrap();let path=d.path().join("chosen.iso");fixture(&path);let r=router();let store=ArchiveSessions::default();let id=index(&store,&r,&path);let mut state=store.inner.store.lock().unwrap();state.live.as_mut().unwrap().expires=Instant::now()+Duration::from_millis(1);store.inner.wake.notify_all();drop(state);std::thread::sleep(Duration::from_millis(20));assert!(store.acquire_iso("main",&id,"expired",CancelToken::new()).is_err());}
}
