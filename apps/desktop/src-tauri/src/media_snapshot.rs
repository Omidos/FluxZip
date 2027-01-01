//! Linux-only direct local media snapshots. No pathname is content-opened:
//! first acquire a no-follow O_PATH descriptor, verify its regular inode,
//! then open the pinned descriptor through a verified procfs fd directory.
use fluxzip_core::{ArchiveError,CancelToken,Result};
use fluxzip_core::safety::PREVIEW_BYTE_LIMIT;
use rustix::{fd::{AsRawFd,OwnedFd},fs::{self,FileType,Mode,OFlags,Stat}};
use std::{fs::File,io::Read,os::unix::ffi::OsStrExt,path::{Component,Path,PathBuf},sync::{Arc,Mutex}};

fn denied()->ArchiveError{ArchiveError::InvalidInput("Choose an ordinary local media file with no links; selection must remain unchanged".into())}
fn check(cancel:&CancelToken)->Result<()>{if cancel.is_cancelled(){Err(ArchiveError::Cancelled)}else{Ok(())}}
fn local(fd:&OwnedFd)->bool{
    // Same conservative local filesystem allowlist used by duplicate analysis.
    fs::fstatfs(fd).is_ok_and(|s|matches!(s.f_type as u64&0xffff_ffff,
        0xef53|0x58465342|0x9123683e|0xf2f52010|0x01021994|0x794c7630|0x858458f6))
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Fingerprint{dev:u64,ino:u64,len:u64,mode:u32,uid:u32,gid:u32,links:u64,mtime:(i64,i64),ctime:(i64,i64)}
impl Fingerprint{
    fn from(s:&Stat)->Option<Self>{
        if FileType::from_raw_mode(s.st_mode)!=FileType::RegularFile||s.st_nlink==0{return None}
        Some(Self{dev:s.st_dev as u64,ino:s.st_ino as u64,len:u64::try_from(s.st_size).ok()?,mode:s.st_mode,uid:s.st_uid,gid:s.st_gid,links:s.st_nlink as u64,
            mtime:(s.st_mtime as i64,s.st_mtime_nsec as i64),ctime:(s.st_ctime as i64,s.st_ctime_nsec as i64)})
    }
}
fn optional_path_handle(path:&Path,cancel:&CancelToken)->Result<Option<(OwnedFd,Fingerprint)>>{
    check(cancel)?;
    let raw=path.as_os_str().as_bytes();
    if raw.len()>4096 || raw.first()!=Some(&b'/') || raw[1..].split(|b|*b==b'/').any(|p|p.is_empty()||p==b"."||p==b"..") {return Err(denied())}
    let mut parts=path.components();
    if parts.next()!=Some(Component::RootDir){return Err(denied())}
    let parts:Vec<_>=parts.collect();
    if parts.is_empty()||parts.len()>128{return Err(denied())}
    let dir_flags=OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC;
    let mut dir=fs::open("/",dir_flags,Mode::empty()).map_err(|_|denied())?;
    if !local(&dir){return Err(denied())}
    for part in &parts[..parts.len()-1]{
        check(cancel)?;
        let Component::Normal(name)=part else{return Err(denied())};
        dir=fs::openat(&dir,*name,dir_flags,Mode::empty()).map_err(|_|denied())?;
        if !local(&dir){return Err(denied())}
    }
    let Some(Component::Normal(name))=parts.last() else{return Err(denied())};
    let handle=match fs::openat(&dir,*name,OFlags::PATH|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()){
        Ok(handle)=>handle,
        Err(rustix::io::Errno::NOENT)=>return Ok(None),
        Err(_)=>return Err(denied()),
    };
    let st=fs::fstat(&handle).map_err(|_|denied())?;
    let identity=Fingerprint::from(&st).ok_or_else(denied)?;
    if !local(&handle){return Err(denied())}
    Ok(Some((handle,identity)))
}
fn path_handle(path:&Path,cancel:&CancelToken)->Result<(OwnedFd,Fingerprint)>{
    optional_path_handle(path,cancel)?.ok_or_else(denied)
}
/// Probe a generated sibling path without following ancestor or leaf links,
/// opening content, or reaching non-local filesystem namespaces.
pub(super) fn exists_regular(path:&Path,cancel:&CancelToken)->Result<bool>{
    optional_path_handle(path,cancel).map(|handle|handle.is_some())
}
fn unchanged(path:&Path, file:&File,pinned:&OwnedFd,identity:Fingerprint,cancel:&CancelToken)->Result<()>{
    check(cancel)?;
    let opened=fs::fstat(file).ok().and_then(|s|Fingerprint::from(&s));
    let held=fs::fstat(pinned).ok().and_then(|s|Fingerprint::from(&s));
    let (_,current)=path_handle(path,cancel)?;
    if opened!=Some(identity)||held!=Some(identity)||current!=identity{return Err(denied())}
    Ok(())
}
fn open_content(pinned:&OwnedFd)->Result<File>{
    let proc_fd=fs::open("/proc/self/fd",OFlags::PATH|OFlags::DIRECTORY|OFlags::CLOEXEC,Mode::empty()).map_err(|_|denied())?;
    if !fs::fstatfs(&proc_fd).is_ok_and(|s|s.f_type==fs::PROC_SUPER_MAGIC){return Err(denied())}
    let descriptor=pinned.as_raw_fd().to_string();
    let fd=fs::openat(&proc_fd,descriptor.as_str(),OFlags::RDONLY|OFlags::NONBLOCK|OFlags::CLOEXEC,Mode::empty()).map_err(|_|denied())?;
    Ok(File::from(fd))
}
/// Hold the actual verified content File. Drop the redundant O_PATH fd.
pub(super) struct PinnedFile{path:PathBuf,identity:Fingerprint,file:Arc<Mutex<File>>}
impl PinnedFile{
    pub(super) fn open(path:&Path,cancel:&CancelToken)->Result<Self>{
        let (pinned,identity)=path_handle(path,cancel)?;
        let file=open_content(&pinned)?;
        unchanged(path,&file,&pinned,identity,cancel)?;
        Ok(Self{path:path.to_owned(),identity,file:Arc::new(Mutex::new(file))})
    }
    pub(super) fn path(&self)->&Path{&self.path}
    pub(super) fn link_count(&self)->u64{self.identity.links}
    pub(super) fn handle(&self)->Arc<Mutex<File>>{self.file.clone()}
    pub(super) fn verify(&self,cancel:&CancelToken)->Result<()>{
        check(cancel)?;
        let file=self.file.lock().map_err(|_|denied())?;
        let opened=fs::fstat(&*file).ok().and_then(|s|Fingerprint::from(&s));
        let (_,current)=path_handle(&self.path,cancel)?;
        if opened!=Some(self.identity)||current!=self.identity{return Err(denied())}
        Ok(())
    }
}
pub(super) fn read(path:&Path,cancel:&CancelToken)->Result<Vec<u8>>{
    read_observed(path,cancel,||{})
}
fn read_observed(path:&Path,cancel:&CancelToken,mut observer:impl FnMut())->Result<Vec<u8>>{
    let (pinned,identity)=path_handle(path,cancel)?;
    if identity.len>PREVIEW_BYTE_LIMIT{return Err(ArchiveError::InvalidInput("Local audio preview supports files up to 4 MiB".into()))}
    let mut file=open_content(&pinned)?;
    unchanged(path,&file,&pinned,identity,cancel)?;
    let mut bytes=Vec::with_capacity(identity.len as usize);
    let mut chunk=[0u8;64*1024];
    // Read exactly the stat-pinned size, not an unbounded until-EOF loop.
    // The final actual-handle/path fingerprint detects same-size writes too.
    let mut remaining=identity.len;
    while remaining>0{
        check(cancel)?;
        let n=remaining.min(chunk.len() as u64) as usize;
        file.read_exact(&mut chunk[..n])?;
        bytes.extend_from_slice(&chunk[..n]);remaining-=n as u64;
        observer();
    }
    unchanged(path,&file,&pinned,identity,cancel)?;
    Ok(bytes)
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::{fs,io::{Seek,SeekFrom,Write},os::unix::fs::symlink};
    #[test]fn ordinary_handle_preserves_bytes_and_rejects_aliases(){
        let dir=tempfile::tempdir().unwrap();
        let root=dir.path().canonicalize().unwrap();
        let path=root.join("one.wav");let data=vec![42u8;150000];fs::write(&path,&data).unwrap();
        let token=CancelToken::new();
        assert_eq!(read(&path,&token).unwrap(),data);
        assert_eq!(fs::read(&path).unwrap(),data);
        let link=root.join("alias.wav");symlink(&path,&link).unwrap();assert!(read(&link,&token).is_err());
        let alias=root.join("alias");symlink(&root,&alias).unwrap();assert!(read(&alias.join("one.wav"),&token).is_err());
        assert!(read(&root.join("./one.wav"),&token).is_err());
        assert!(read(&root.join("one.wav/"),&token).is_err());
        let fifo=root.join("pipe.wav");
        rustix::fs::mknodat(rustix::fs::CWD,&fifo,rustix::fs::FileType::Fifo,Mode::RUSR|Mode::WUSR,0).unwrap();
        assert!(read(&fifo,&token).is_err());
        let huge=root.join("big.wav");File::create(&huge).unwrap().set_len(PREVIEW_BYTE_LIMIT+1).unwrap();
        assert!(read(&huge,&token).is_err());
        token.cancel();assert!(matches!(read(&path,&token),Err(ArchiveError::Cancelled)));
    }
    #[test]fn path_swapped_after_read_is_rejected(){
        let root=tempfile::tempdir().unwrap();let path=root.path().join("one.wav");let other=root.path().join("other.wav");
        let data=vec![1u8;150000];fs::write(&path,&data).unwrap();fs::write(&other,vec![2u8;150000]).unwrap();
        let mut done=false;
        let result=read_observed(&path,&CancelToken::new(),||if !done {
            done=true;fs::rename(&path,root.path().join("old")).unwrap();fs::rename(&other,&path).unwrap();
        });
        assert!(result.is_err());assert_eq!(fs::read(root.path().join("old")).unwrap(),data);
        assert_eq!(fs::read(&path).unwrap(),vec![2u8;150000]);
    }
    #[test]fn same_size_restored_mtime_mutation_is_rejected(){
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("one.wav");
        fs::write(&path,vec![3u8;150000]).unwrap();
        let old=fs::metadata(&path).unwrap().modified().unwrap();
        let mut done=false;
        let output=read_observed(&path,&CancelToken::new(),||if !done{
            done=true;std::thread::sleep(std::time::Duration::from_millis(10));
            let mut file=fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.seek(SeekFrom::Start(80000)).unwrap();file.write_all(&[9]).unwrap();
            file.set_times(std::fs::FileTimes::new().set_modified(old)).unwrap();
        });
        assert!(output.is_err());
    }
}
