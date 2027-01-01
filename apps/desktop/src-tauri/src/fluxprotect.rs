//! Private Linux-only FluxProtect foundation: bounded, immutable, encrypted
//! single-file snapshots and verified restore into a NEW native-selected file.
//! No native command or raw renderer path. Native caller must obtain explicit
//! confirmation of both selected paths and hold the shared job reservation.
#![cfg(target_os="linux")]
use fluxzip_core::{ArchiveEngine,ArchiveError,CancelToken,CompressionSettings,OverwritePolicy,Result};
use fluxzip_zip_engine::ParallelZipEngine;
use rustix::{fd::{OwnedFd,AsRawFd},fs::{self,AtFlags,FileType,Mode,OFlags,Stat},io::Errno,process::geteuid};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{ffi::OsString,fs::File,io::{Read,Write,Seek,SeekFrom},os::unix::ffi::OsStrExt,path::{Component,Path,PathBuf},time::{Duration,UNIX_EPOCH}};
const MAX_FILE:u64=4*1024*1024;
const MAX_ARCHIVE:u64=6*1024*1024;
const MAX_MANIFEST:u64=4096;
const CHUNK:usize=64*1024;
const PAYLOAD:&str="payload.bin";
const MANIFEST:&str="manifest.json";
fn invalid(s:&str)->ArchiveError{ArchiveError::InvalidInput(s.into())}
fn changed()->ArchiveError{invalid("Selected source or destination changed; select again")}
fn check(token:&CancelToken)->Result<()>{if token.is_cancelled(){Err(ArchiveError::Cancelled)}else{Ok(())}}
fn digest(b:&[u8])->[u8;32]{Sha256::digest(b).into()}
fn local(fd:&OwnedFd)->bool{fs::fstatfs(fd).is_ok_and(|s|matches!(s.f_type as u64&0xffff_ffff,0xef53|0x58465342|0x9123683e|0xf2f52010|0x01021994|0x794c7630|0x858458f6))}
fn valid_path(path:&Path)->bool{let bytes=path.as_os_str().as_bytes();bytes.len()<=4096&&bytes.first()==Some(&b'/')&&!bytes[1..].split(|b|*b==b'/').any(|p|p.is_empty()||p==b"."||p==b"..")}
pub(crate) fn open_dir(path:&Path)->Result<OwnedFd>{
 if path!=Path::new("/")&&!valid_path(path){return Err(invalid("Choose an absolute local path without links or aliases"))}
 let flags=OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC;let mut fd=fs::open("/",flags,Mode::empty()).map_err(|_|changed())?;
 if !local(&fd){return Err(changed())}
 for c in path.components(){match c{Component::RootDir=>{},Component::Normal(n)=>{fd=fs::openat(&fd,n,flags,Mode::empty()).map_err(|_|changed())?;if !local(&fd){return Err(changed())}},_=>return Err(changed())}}Ok(fd)
}
pub(crate) fn procfd()->Result<OwnedFd>{let fd=fs::open("/proc/self/fd",OFlags::PATH|OFlags::DIRECTORY|OFlags::CLOEXEC,Mode::empty()).map_err(|_|changed())?;if !fs::fstatfs(&fd).is_ok_and(|s|s.f_type==fs::PROC_SUPER_MAGIC){return Err(changed())}Ok(fd)}
pub(crate) fn ids(fd:&OwnedFd)->Result<(u64,u64)>{let s=fs::fstat(fd).map_err(|_|changed())?;Ok((s.st_dev as u64,s.st_ino as u64))}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Stamp{dev:u64,ino:u64,len:u64,mode:u32,uid:u32,gid:u32,nlink:u64,mtime:(i64,i64),ctime:(i64,i64)}
impl Stamp{fn from(s:&Stat)->Option<Self>{if FileType::from_raw_mode(s.st_mode)!=FileType::RegularFile||s.st_nlink==0{return None}Some(Self{dev:s.st_dev as u64,ino:s.st_ino as u64,len:u64::try_from(s.st_size).ok()?,mode:s.st_mode,uid:s.st_uid,gid:s.st_gid,nlink:s.st_nlink as u64,mtime:(s.st_mtime as i64,s.st_mtime_nsec as i64),ctime:(s.st_ctime as i64,s.st_ctime_nsec as i64)})}}
fn valid_name(s:&str)->bool{!s.is_empty()&&s.len()<=255&&!matches!(s,"."|"..")&&!s.chars().any(|c|c.is_control()||matches!(c,'/'|'\\'))}
fn open_file(path:&Path)->Result<(OwnedFd,Stamp)>{if !valid_path(path){return Err(changed())};let parent=open_dir(path.parent().ok_or_else(changed)?)?;let fd=fs::openat(&parent,path.file_name().ok_or_else(changed)?,OFlags::PATH|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()).map_err(|_|changed())?;let s=fs::fstat(&fd).map_err(|_|changed())?;if !local(&fd){return Err(changed())};let stamp=Stamp::from(&s).ok_or_else(changed)?;Ok((fd,stamp))}
pub(crate) struct PinnedFile{path:PathBuf,fd:OwnedFd,stamp:Stamp,name:String}
impl PinnedFile{
 pub(crate) fn size(&self)->u64{self.stamp.len}
 pub(crate) fn pick(path:&Path,max:u64)->Result<Self>{let (fd,stamp)=open_file(path)?;if stamp.len>max{return Err(invalid("Snapshot exceeds the bounded file limit"))};let name=path.file_name().and_then(|n|n.to_str()).filter(|n|valid_name(n)).ok_or_else(||invalid("Unsupported source filename"))?.to_owned();Ok(Self{path:path.to_owned(),fd,stamp,name})}
 pub(crate) fn verify(&self)->Result<()>{let current=open_file(&self.path)?.1;let pinned=fs::fstat(&self.fd).ok().and_then(|s|Stamp::from(&s));if current!=self.stamp||pinned!=Some(self.stamp){return Err(changed())}Ok(())}
 fn unchanged(&self,file:&File)->Result<()>{let current=open_file(&self.path)?.1;let pinned=fs::fstat(&self.fd).ok().and_then(|s|Stamp::from(&s));let open=fs::fstat(file).ok().and_then(|s|Stamp::from(&s));if current!=self.stamp||pinned!=Some(self.stamp)||open!=Some(self.stamp){return Err(changed())}Ok(())}
 pub(crate) fn read(&self,token:&CancelToken)->Result<Vec<u8>>{check(token)?;let proc=procfd()?;let no=self.fd.as_raw_fd().to_string();let fd=fs::openat(&proc,no.as_str(),OFlags::RDONLY|OFlags::NONBLOCK|OFlags::CLOEXEC,Mode::empty()).map_err(|_|changed())?;let mut file=File::from(fd);self.unchanged(&file)?;let mut data=Vec::with_capacity(self.stamp.len as usize);let mut buf=[0u8;CHUNK];let mut left=self.stamp.len;while left>0{check(token)?;let n=left.min(CHUNK as u64)as usize;file.read_exact(&mut buf[..n])?;data.extend_from_slice(&buf[..n]);left-=n as u64}check(token)?;self.unchanged(&file)?;Ok(data)}
}
pub(crate) struct Output{parent:PathBuf,dir:OwnedFd,identity:(u64,u64),name:OsString}
impl Output{
 pub(crate) fn pick(path:&Path)->Result<Self>{if !valid_path(path){return Err(changed())};let parent=path.parent().ok_or_else(changed)?.to_owned();if parent==Path::new("/"){return Err(invalid("Choose a destination folder"))};let name=path.file_name().ok_or_else(changed)?.to_os_string();if !name.to_str().is_some_and(valid_name){return Err(invalid("Unsupported destination filename"))};let dir=open_dir(&parent)?;let identity=ids(&dir)?;let result=Self{parent,dir,identity,name};result.current()?;Ok(result)}
 fn current(&self)->Result<()>{if ids(&open_dir(&self.parent)?)?!=self.identity||ids(&self.dir)?!=self.identity{return Err(changed())}match fs::statat(&self.dir,&self.name,AtFlags::SYMLINK_NOFOLLOW){Err(Errno::NOENT)=>Ok(()),Ok(_)=>Err(ArchiveError::AlreadyExists("Selected destination already exists".into())),Err(_)=>Err(changed())}}
 pub(crate) fn publish(self,data:&[u8],mtime:Option<(i64,u32)>,control:&impl Control)->Result<bool>{let token=control.token();check(token)?;self.current()?;
 let fd=fs::openat(&self.dir,".",OFlags::TMPFILE|OFlags::RDWR|OFlags::CLOEXEC,Mode::RUSR|Mode::WUSR).map_err(|_|invalid("Destination does not support safe anonymous publication"))?;let mut file=File::from(fd);for chunk in data.chunks(CHUNK){check(token)?;file.write_all(chunk)?}file.flush()?;
 file.seek(SeekFrom::Start(0))?;let mut sha=Sha256::new();let mut buf=[0u8;CHUNK];let mut received=0u64;loop{check(token)?;let n=file.read(&mut buf)?;if n==0{break}sha.update(&buf[..n]);received+=n as u64;}
 if received!=data.len()as u64||<[u8;32]>::from(sha.finalize())!=digest(data){return Err(ArchiveError::CorruptArchive("Staged bytes failed verification".into()))}
 if let Some((sec,nanos))=mtime{let time=mtime_value(sec,nanos).ok_or_else(||invalid("Unsupported saved modification time"))?;file.set_times(std::fs::FileTimes::new().set_modified(time))?;}
 file.sync_all()?;let proc=procfd()?;let no=file.as_raw_fd().to_string();self.current()?;check(token)?;control.begin_commit()?;self.current()?;
 fs::linkat(&proc,no.as_str(),&self.dir,&self.name,AtFlags::SYMLINK_FOLLOW).map_err(|e|if e==Errno::EXIST{ArchiveError::AlreadyExists("Selected destination already exists".into())}else{invalid("Could not publish verified snapshot without overwrite")})?;
 Ok(fs::openat(&self.dir,".",OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()).ok().is_some_and(|fd|File::from(fd).sync_all().is_ok()))
 }
}
fn mtime_value(sec:i64,nanos:u32)->Option<std::time::SystemTime>{if nanos>=1_000_000_000{return None}let base=if sec>=0{UNIX_EPOCH.checked_add(Duration::from_secs(sec as u64))?}else{UNIX_EPOCH.checked_sub(Duration::from_secs(sec.unsigned_abs()))?};base.checked_add(Duration::from_nanos(nanos as u64))}
struct PrivateStage{path:PathBuf,fd:OwnedFd,root:OwnedFd,identity:(u64,u64),closed:bool}
impl PrivateStage{
 fn path(&self)->&Path{&self.path}
 fn current(&self)->Result<()>{if ids(&open_dir(&self.path)?)?!=self.identity||ids(&self.fd)?!=self.identity{return Err(changed())}Ok(())}
 fn cleanup(&mut self)->Result<()>{if self.closed{return Ok(())}self.closed=true;
 // Never recursively delete a path that may have been substituted. Attempt
 // every expected leaf on the original held directory, even after errors.
 let mut failed=false;
 for name in [PAYLOAD,MANIFEST,"snapshot.zip"]{match fs::unlinkat(&self.fd,name,AtFlags::empty()){Ok(())|Err(Errno::NOENT)=>{},Err(_)=>failed=true}}
 if self.current().is_err(){failed=true}else if let Some(leaf)=self.path.file_name(){if fs::unlinkat(&self.root,leaf,AtFlags::REMOVEDIR).is_err(){failed=true}}else{failed=true}
 if failed{Err(invalid("Private staging cleanup incomplete; no output published"))}else{Ok(())}}
 fn close(mut self)->Result<()>{self.cleanup()}
 fn run<T>(self,work:impl FnOnce(&Self)->Result<T>)->Result<T>{let result=work(&self);self.close()?;result}
 fn write(&self,name:&str,b:&[u8])->Result<()>{if !matches!(name,PAYLOAD|MANIFEST|"snapshot.zip"){return Err(invalid("Unexpected staging leaf"))}self.current()?;let fd=fs::openat(&self.fd,name,OFlags::WRONLY|OFlags::CREATE|OFlags::EXCL|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::RUSR|Mode::WUSR).map_err(|_|invalid("Private staging write failed"))?;let mut f=File::from(fd);f.write_all(b)?;f.sync_all()?;self.current()}

}
impl Drop for PrivateStage{fn drop(&mut self){let _=self.cleanup();}}
fn private_stage()->Result<PrivateStage>{
 // Native ZIP writer accepts paths; transient plaintext only in verified
 // private 0700 tmpfs, not selected destinations. Tmpfs can swap.
 if geteuid().as_raw()==0{return Err(invalid("Do not run backup elevated"))}
 let root=open_dir(Path::new("/dev/shm"))?;if !fs::fstatfs(&root).is_ok_and(|s|s.f_type as u64==0x01021994){return Err(invalid("Private tmpfs staging unavailable"))}
 use std::os::unix::fs::PermissionsExt;
 // Disarm TempDir's recursive destructor immediately, before fallible checks.
 let path=tempfile::Builder::new().prefix(".flux-protect-").permissions(std::fs::Permissions::from_mode(0o700)).tempdir_in("/dev/shm")?.keep();let fd=open_dir(&path)?;let meta=fs::fstat(&fd).map_err(|_|changed())?;
 if meta.st_mode&0o077!=0||meta.st_uid!=geteuid().as_raw()||!fs::fstatfs(&fd).is_ok_and(|s|s.f_type as u64==0x01021994){return Err(invalid("Private tmpfs staging unavailable"))}
 let identity=ids(&fd)?;Ok(PrivateStage{path,fd,root,identity,closed:false})
}
fn archive_bytes(path:&Path,token:&CancelToken)->Result<Vec<u8>>{PinnedFile::pick(path,MAX_ARCHIVE)?.read(token)}
#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest{pub version:u32,pub source_name:String,pub bytes:u64,pub sha256:[u8;32],pub modified_seconds:i64,pub modified_nanos:u32}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Receipt{pub manifest:Manifest,pub snapshot_sha256:[u8;32],pub directory_synced:bool}
pub trait Control{fn token(&self)->&CancelToken;fn begin_commit(&self)->Result<()>;}
fn password_valid(p:&str)->Result<()>{if p.is_empty()||p.len()>1024{return Err(invalid("Provide a nonempty bounded backup password"))}Ok(())}
fn read_verified(path:&Path,password:&str,token:&CancelToken)->Result<(Manifest,Vec<u8>)>{let engine=ParallelZipEngine::new();let listing=engine.list_for_vfs(path,token)?;
 if listing.entries.len()!=2||!listing.encrypted{return Err(ArchiveError::CorruptArchive("Unexpected snapshot entries".into()))}
 for e in &listing.entries{if e.is_dir||!e.encrypted||match e.path.as_str(){PAYLOAD=>e.uncompressed_size>MAX_FILE,MANIFEST=>e.uncompressed_size>MAX_MANIFEST,_=>true}{return Err(ArchiveError::CorruptArchive("Unexpected snapshot entry".into()))}}
 let text=engine.preview_entry(path,MANIFEST,Some(password),token)?;if text.len()as u64>MAX_MANIFEST{return Err(invalid("Snapshot manifest exceeds limit"))};let m:Manifest=serde_json::from_slice(&text).map_err(|_|ArchiveError::CorruptArchive("Invalid snapshot manifest".into()))?;
 if m.version!=1||!valid_name(&m.source_name)||m.bytes>MAX_FILE||mtime_value(m.modified_seconds,m.modified_nanos).is_none(){return Err(ArchiveError::CorruptArchive("Unsupported snapshot manifest".into()))}
 let data=engine.preview_entry(path,PAYLOAD,Some(password),token)?;if data.len()as u64!=m.bytes||digest(&data)!=m.sha256{return Err(ArchiveError::CorruptArchive("Snapshot checksum mismatch".into()))}Ok((m,data))}
/// Construct only in native picker worker BEFORE explicit confirmation of
/// source and destination. The request is one-shot (execute consumes it).
pub struct BackupRequest{source:PinnedFile,target:Output}
impl BackupRequest{
 pub fn from_native_selection(source:&Path,destination:&Path)->Result<Self>{if destination.extension().and_then(|s|s.to_str()).is_none_or(|s|!s.eq_ignore_ascii_case("zip")){return Err(invalid("Select a new .zip snapshot name"))}Ok(Self{source:PinnedFile::pick(source,MAX_FILE)?,target:Output::pick(destination)?})}
 pub fn execute(self,password:&str,control:&impl Control)->Result<Receipt>{password_valid(password)?;let token=control.token();check(token)?;self.target.current()?;
 let data=self.source.read(token)?;let manifest=Manifest{version:1,source_name:self.source.name.clone(),bytes:data.len()as u64,sha256:digest(&data),modified_seconds:self.source.stamp.mtime.0,modified_nanos:u32::try_from(self.source.stamp.mtime.1).map_err(|_|changed())?};
 let (bytes,snapshot_sha256)=private_stage()?.run(|stage|{let payload=stage.path().join(PAYLOAD);let meta=stage.path().join(MANIFEST);let archive=stage.path().join("snapshot.zip");stage.write(PAYLOAD,&data)?;
 let manifest_bytes=serde_json::to_vec(&manifest).map_err(|_|invalid("Snapshot manifest encoding failed"))?;if manifest_bytes.len()as u64>MAX_MANIFEST{return Err(invalid("Snapshot manifest exceeds limit"))};stage.write(MANIFEST,&manifest_bytes)?;
 let engine=ParallelZipEngine::new();let settings=CompressionSettings{password:Some(password.to_owned()),threads:1,overwrite:OverwritePolicy::Error,..Default::default()};
 stage.current()?;engine.compress(&[payload,meta],&archive,&settings,token,None)?;stage.current()?;check(token)?;
 let bytes=archive_bytes(&archive,token)?;let snapshot_sha256=digest(&bytes);stage.current()?;let (checked_manifest,checked_data)=read_verified(&archive,password,token)?;stage.current()?;
 if checked_manifest!=manifest||checked_data!=data||digest(&archive_bytes(&archive,token)?)!=snapshot_sha256{return Err(ArchiveError::CorruptArchive("Backup round-trip verification failed".into()))}
 Ok((bytes,snapshot_sha256))})?;check(token)?;let directory_synced=self.target.publish(&bytes,None,control)?;Ok(Receipt{manifest,snapshot_sha256,directory_synced})
 }
}
pub struct RestoreRequest{source:PinnedFile,target:Output}
impl RestoreRequest{
 pub fn from_native_selection(snapshot:&Path,destination:&Path)->Result<Self>{Ok(Self{source:PinnedFile::pick(snapshot,MAX_ARCHIVE)?,target:Output::pick(destination)?})}
 pub fn execute(self,password:&str,control:&impl Control)->Result<Receipt>{password_valid(password)?;let token=control.token();check(token)?;self.target.current()?;let bytes=self.source.read(token)?;let snapshot_sha256=digest(&bytes);
 let(manifest,data)=private_stage()?.run(|stage|{let archive=stage.path().join("snapshot.zip");stage.write("snapshot.zip",&bytes)?;stage.current()?;let(manifest,data)=read_verified(&archive,password,token)?;stage.current()?;
 if digest(&archive_bytes(&archive,token)?)!=snapshot_sha256{return Err(changed())};Ok((manifest,data))})?;let directory_synced=self.target.publish(&data,Some((manifest.modified_seconds,manifest.modified_nanos)),control)?;Ok(Receipt{manifest,snapshot_sha256,directory_synced})}
}
#[cfg(test)] mod tests{
 use super::*;use std::{fs as stdfs,cell::Cell,os::unix::fs::symlink};
 struct Gate{token:CancelToken,denied:bool,cancel_at_commit:bool,commits:Cell<usize>}
 impl Gate{fn normal()->Self{Self{token:CancelToken::new(),denied:false,cancel_at_commit:false,commits:Cell::new(0)}}}
 impl Control for Gate{fn token(&self)->&CancelToken{&self.token}fn begin_commit(&self)->Result<()>{if self.cancel_at_commit{self.token.cancel();}check(&self.token)?;if self.denied{return Err(invalid("Commit denied"))}self.commits.set(self.commits.get()+1);Ok(())}}
 const PW:&str="synthetic-test-password";
 #[test]fn encrypted_versions_restore_and_metadata(){let t=tempfile::tempdir().unwrap();let src=t.path().join("Årsrapport.txt");let v1=t.path().join("v1.zip");let v2=t.path().join("v2.zip");let restored=t.path().join("restore.txt");
 stdfs::write(&src,b"version one").unwrap();let mt=UNIX_EPOCH+Duration::new(1_600_000_000,123_456_789);File::open(&src).unwrap().set_times(std::fs::FileTimes::new().set_modified(mt)).unwrap();let r1=BackupRequest::from_native_selection(&src,&v1).unwrap().execute(PW,&Gate::normal()).unwrap();assert_eq!(r1.manifest.source_name,"Årsrapport.txt");assert_eq!(r1.manifest.sha256,digest(b"version one"));let old=stdfs::read(&v1).unwrap();assert!(!old.windows(b"version one".len()).any(|x|x==b"version one"));assert!(!old.windows("Årsrapport.txt".len()).any(|x|x=="Årsrapport.txt".as_bytes()));
 stdfs::write(&src,b"version two").unwrap();BackupRequest::from_native_selection(&src,&v2).unwrap().execute(PW,&Gate::normal()).unwrap();assert_eq!(stdfs::read(&v1).unwrap(),old);let receipt=RestoreRequest::from_native_selection(&v1,&restored).unwrap().execute(PW,&Gate::normal()).unwrap();assert_eq!(receipt.manifest,r1.manifest);assert_eq!(stdfs::read(&restored).unwrap(),b"version one");assert_eq!(stdfs::metadata(&restored).unwrap().modified().unwrap(),mt);assert_eq!(stdfs::read(&src).unwrap(),b"version two");assert!(RestoreRequest::from_native_selection(&v1,&restored).is_err());assert!(BackupRequest::from_native_selection(&src,&v1).is_err());}
 #[test]fn wrong_password_corruption_and_cancel_preserve_previous(){let t=tempfile::tempdir().unwrap();let src=t.path().join("file");stdfs::write(&src,vec![42u8;65536]).unwrap();let v=t.path().join("v.zip");BackupRequest::from_native_selection(&src,&v).unwrap().execute(PW,&Gate::normal()).unwrap();let original=stdfs::read(&v).unwrap();let wrong=t.path().join("wrong");assert!(matches!(RestoreRequest::from_native_selection(&v,&wrong).unwrap().execute("wrong-test-password",&Gate::normal()),Err(ArchiveError::WrongPassword|ArchiveError::CorruptArchive(_))));assert!(!wrong.exists());let corrupt=t.path().join("corrupt.zip");let mut damaged=original.clone();damaged[0]=0;stdfs::write(&corrupt,&damaged).unwrap();let rejected=t.path().join("rejected");assert!(RestoreRequest::from_native_selection(&corrupt,&rejected).unwrap().execute(PW,&Gate::normal()).is_err());assert!(!rejected.exists());let interrupted=t.path().join("interrupted.zip");let mut g=Gate::normal();g.cancel_at_commit=true;assert!(matches!(BackupRequest::from_native_selection(&src,&interrupted).unwrap().execute(PW,&g),Err(ArchiveError::Cancelled)));assert!(!interrupted.exists());let no=t.path().join("denied");let mut g=Gate::normal();g.denied=true;assert!(RestoreRequest::from_native_selection(&v,&no).unwrap().execute(PW,&g).is_err());assert!(!no.exists());assert_eq!(stdfs::read(&v).unwrap(),original);}
 #[test]fn selected_path_replacement_symlink_and_late_conflict_fail_closed(){let t=tempfile::tempdir().unwrap();let src=t.path().join("file");stdfs::write(&src,b"source").unwrap();let alias=t.path().join("alias");symlink(&src,&alias).unwrap();let v=t.path().join("v.zip");assert!(BackupRequest::from_native_selection(&alias,&v).is_err());let req=BackupRequest::from_native_selection(&src,&v).unwrap();stdfs::rename(&src,t.path().join("old")).unwrap();stdfs::write(&src,b"source").unwrap();assert!(req.execute(PW,&Gate::normal()).is_err());assert!(!v.exists());let req=BackupRequest::from_native_selection(&src,&v).unwrap();stdfs::write(&v,b"other writer").unwrap();assert!(req.execute(PW,&Gate::normal()).is_err());assert_eq!(stdfs::read(&v).unwrap(),b"other writer");let chosen=t.path().join("chosen");stdfs::create_dir(&chosen).unwrap();let dest=chosen.join("new.zip");let req=BackupRequest::from_native_selection(&src,&dest).unwrap();stdfs::rename(&chosen,t.path().join("old-dir")).unwrap();stdfs::create_dir(&chosen).unwrap();assert!(req.execute(PW,&Gate::normal()).is_err());assert!(!dest.exists());assert_eq!(stdfs::read_dir(t.path().join("old-dir")).unwrap().count(),0);}
 #[test]fn altered_encrypted_block_and_late_commit_writer_preserved(){let t=tempfile::tempdir().unwrap();let src=t.path().join("file");stdfs::write(&src,vec![42u8;65536]).unwrap();let v=t.path().join("v.zip");BackupRequest::from_native_selection(&src,&v).unwrap().execute(PW,&Gate::normal()).unwrap();let original=stdfs::read(&v).unwrap();
    let mut corrupt=original.clone();assert_eq!(&corrupt[..4],b"PK\x03\x04");let name=u16::from_le_bytes(corrupt[26..28].try_into().unwrap())as usize;let extra=u16::from_le_bytes(corrupt[28..30].try_into().unwrap())as usize;let encrypted_byte=30+name+extra+18;assert!(encrypted_byte<corrupt.len());corrupt[encrypted_byte]^=0x40;let bad=t.path().join("block.zip");stdfs::write(&bad,&corrupt).unwrap();let rejected=t.path().join("rejected");assert!(RestoreRequest::from_native_selection(&bad,&rejected).unwrap().execute(PW,&Gate::normal()).is_err());assert!(!rejected.exists());
    struct Race{token:CancelToken,path:PathBuf}impl Control for Race{fn token(&self)->&CancelToken{&self.token}fn begin_commit(&self)->Result<()>{stdfs::write(&self.path,b"unrelated synthetic writer")?;Ok(())}}
    let late=t.path().join("late");let gate=Race{token:CancelToken::new(),path:late.clone()};assert!(RestoreRequest::from_native_selection(&v,&late).unwrap().execute(PW,&gate).is_err());assert_eq!(stdfs::read(&late).unwrap(),b"unrelated synthetic writer");assert_eq!(stdfs::read(&v).unwrap(),original);
    struct MoveParent{token:CancelToken,chosen:PathBuf,old:PathBuf}impl Control for MoveParent{fn token(&self)->&CancelToken{&self.token}fn begin_commit(&self)->Result<()>{stdfs::rename(&self.chosen,&self.old)?;stdfs::create_dir(&self.chosen)?;Ok(())}}
    let chosen=t.path().join("chosen");let old=t.path().join("moved");stdfs::create_dir(&chosen).unwrap();let output=chosen.join("restored");let move_gate=MoveParent{token:CancelToken::new(),chosen:chosen.clone(),old:old.clone()};assert!(RestoreRequest::from_native_selection(&v,&output).unwrap().execute(PW,&move_gate).is_err());assert!(!output.exists());assert_eq!(stdfs::read_dir(old).unwrap().count(),0);assert_eq!(stdfs::read(&v).unwrap(),original);
 }
 #[test]fn moved_private_staging_never_removes_substituted_folder(){let stage=private_stage().unwrap();let p=stage.path().to_owned();stage.write(PAYLOAD,b"synthetic stage").unwrap();let moved=p.with_extension("moved");stdfs::rename(&p,&moved).unwrap();stdfs::create_dir(&p).unwrap();stdfs::write(p.join("sentinel"),b"do not remove").unwrap();assert!(stage.close().is_err());assert_eq!(stdfs::read(p.join("sentinel")).unwrap(),b"do not remove");assert!(!moved.join(PAYLOAD).exists());stdfs::remove_file(p.join("sentinel")).unwrap();stdfs::remove_dir(p).unwrap();stdfs::remove_dir(moved).unwrap();}
 #[test]fn cleanup_attempts_every_leaf_and_reports_early_failure(){let stage=private_stage().unwrap();let p=stage.path().to_owned();stdfs::create_dir(p.join(PAYLOAD)).unwrap();stage.write(MANIFEST,b"synthetic secret manifest").unwrap();stage.write("snapshot.zip",b"synthetic archive").unwrap();let result:Result<()>=stage.run(|_|Err(invalid("synthetic early failure")));assert!(result.unwrap_err().to_string().contains("cleanup incomplete"));assert!(!p.join(MANIFEST).exists());assert!(!p.join("snapshot.zip").exists());assert!(p.join(PAYLOAD).is_dir());stdfs::remove_dir(p.join(PAYLOAD)).unwrap();stdfs::remove_dir(p).unwrap();}
 #[test]fn worker_error_cleans_staged_plaintext(){let stage=private_stage().unwrap();let p=stage.path().to_owned();let result:Result<()>=stage.run(|stage|{stage.write(PAYLOAD,b"synthetic secret payload")?;stage.write(MANIFEST,b"synthetic secret manifest")?;Err(invalid("synthetic worker error"))});assert!(result.unwrap_err().to_string().contains("synthetic worker error"));assert!(!p.exists());}
 #[test]fn empty_file_preserved_and_extra_entry_rejected(){let t=tempfile::tempdir().unwrap();let src=t.path().join("empty");stdfs::write(&src,b"").unwrap();let v=t.path().join("empty.zip");let out=t.path().join("restored");let z=BackupRequest::from_native_selection(&src,&v).unwrap().execute(PW,&Gate::normal()).unwrap();assert_eq!(z.manifest.bytes,0);RestoreRequest::from_native_selection(&v,&out).unwrap().execute(PW,&Gate::normal()).unwrap();assert_eq!(stdfs::read(&out).unwrap(),b"");
    let stage=tempfile::tempdir().unwrap();let extra=stage.path().join("unexpected.bin");stdfs::write(&extra,b"synthetic").unwrap();let bad=t.path().join("extra.zip");let engine=ParallelZipEngine::new();let settings=CompressionSettings{password:Some(PW.into()),threads:1,..Default::default()};engine.compress(&[extra],&bad,&settings,&CancelToken::new(),None).unwrap();let reject=t.path().join("reject");assert!(RestoreRequest::from_native_selection(&bad,&reject).unwrap().execute(PW,&Gate::normal()).is_err());assert!(!reject.exists());}
 #[test]fn bounds_and_password_fail_before_output(){let t=tempfile::tempdir().unwrap();let big=t.path().join("large");File::create(&big).unwrap().set_len(MAX_FILE+1).unwrap();let v=t.path().join("v.zip");assert!(BackupRequest::from_native_selection(&big,&v).is_err());let src=t.path().join("file");stdfs::write(&src,b"x").unwrap();assert!(BackupRequest::from_native_selection(&src,&v).unwrap().execute("",&Gate::normal()).is_err());assert!(!v.exists());}
}
