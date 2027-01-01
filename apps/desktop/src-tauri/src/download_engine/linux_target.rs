//! Linux-only anchored publication. O_TMPFILE + linkat from an open descriptor
//! means no named staging leaf exists for somebody to replace, and linkat
//! cannot follow a swapped destination parent path. Unsupported filesystems
//! fail closed; no unsafe named fallback.
use super::{AuthorizedTarget,DownloadError,Result,Staging};
use rustix::{fs::{self,AtFlags,Mode,OFlags,PROC_SUPER_MAGIC},io::Errno};
use std::{ffi::OsString,fs::File,io::{Read,Write,Seek,SeekFrom},os::fd::AsRawFd,path::{Component,Path,PathBuf},sync::Arc};

fn open_dir(path:&Path)->Result<File>{
    if !path.is_absolute(){return Err(DownloadError::InvalidDestination)}
    let flags=OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC;
    let mut dir=fs::open("/",flags,Mode::empty()).map_err(|_|DownloadError::InvalidDestination)?;
    // Open each component from the previously held directory. Do not follow
    // symlinks, accept parent traversal, or let canonicalize silently redirect.
    for part in path.components(){
        match part{
            Component::RootDir=>{},
            Component::Normal(name)=>{dir=fs::openat(&dir,name,flags,Mode::empty()).map_err(|_|DownloadError::InvalidDestination)?;},
            _=>return Err(DownloadError::InvalidDestination),
        }
    }
    Ok(File::from(dir))
}
fn check_local(file:&File)->Result<()>{
    let magic=fs::fstatfs(file).map_err(|_|DownloadError::UnsupportedFilesystem)?.f_type as u32;
    // Explicit filesystem allowlist; FUSE, NFS, SMB, overlay and unknown
    // providers fail closed. O_TMPFILE support is independently required.
    if !matches!(magic,0xef53|0x01021994|0x58465342|0x9123683e|0xf2f52010){
        return Err(DownloadError::UnsupportedFilesystem)
    }
    Ok(())
}
fn proc_fd_dir()->Result<File>{
    let nofollow=OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC;
    let procroot=fs::open("/proc",nofollow,Mode::empty()).map_err(|_|DownloadError::UnsupportedFilesystem)?;
    if fs::fstatfs(&procroot).map_err(|_|DownloadError::UnsupportedFilesystem)?.f_type!=PROC_SUPER_MAGIC{return Err(DownloadError::UnsupportedFilesystem)}
    // The verified procfs kernel-generated "self" link is intentionally
    // followed relative to the held proc root. This is not a user path.
    let process=fs::openat(&procroot,"self",OFlags::RDONLY|OFlags::DIRECTORY|OFlags::CLOEXEC,Mode::empty()).map_err(|_|DownloadError::UnsupportedFilesystem)?;
    if fs::fstatfs(&process).map_err(|_|DownloadError::UnsupportedFilesystem)?.f_type!=PROC_SUPER_MAGIC{return Err(DownloadError::UnsupportedFilesystem)}
    let fd=fs::openat(&process,"fd",nofollow,Mode::empty()).map_err(|_|DownloadError::UnsupportedFilesystem)?;
    if fs::fstatfs(&fd).map_err(|_|DownloadError::UnsupportedFilesystem)?.f_type!=PROC_SUPER_MAGIC{return Err(DownloadError::UnsupportedFilesystem)}
    Ok(File::from(fd))
}
fn ids(file:&File)->Result<(u64,u64)>{
    let stat=fs::fstat(file).map_err(|_|DownloadError::Io)?;
    Ok((stat.st_dev as u64,stat.st_ino as u64))
}
pub struct LinuxTarget{
    parent:PathBuf,
    dir:File,
    name:OsString,
    identity:(u64,u64),
    seal:Arc<()>,
}
/// The actual inode is private and cannot be replaced with another File via
/// a mutable generic file accessor. Seal binds this stage to one target.
pub struct LinuxStage{file:File,seal:Arc<()>}
impl LinuxTarget{
    /// Call ONLY from the trusted native file-save picker, before confirmation.
    /// Caller should show the exact selected path before any network request.
    /// This API is not itself an authorization boundary and is never exposed
    /// directly to a webview.
    pub fn from_native_selection(path:&Path)->Result<Self>{
        let parent=path.parent().ok_or(DownloadError::InvalidDestination)?.to_path_buf();
        if path.components().any(|c|matches!(c,Component::ParentDir|Component::CurDir)){
            return Err(DownloadError::InvalidDestination)
        }
        let name=path.file_name().ok_or(DownloadError::InvalidDestination)?.to_owned();
        if parent==Path::new("/")||name.is_empty(){return Err(DownloadError::InvalidDestination)}
        let dir=open_dir(&parent)?;
        check_local(&dir)?;
        let identity=ids(&dir)?;
        let target=Self{parent,dir,name,identity,seal:Arc::new(())};
        target.ensure_current()?;
        Ok(target)
    }
    pub(crate) fn parent_path(&self)->&Path{&self.parent}
}
impl Staging for LinuxStage{
    fn write(&mut self,b:&[u8])->Result<()>{self.file.write_all(b).map_err(|_|DownloadError::Io)}
    fn sync_and_len(&mut self)->Result<u64>{self.file.flush().map_err(|_|DownloadError::Io)?;self.file.sync_all().map_err(|_|DownloadError::Io)?;self.file.metadata().map(|m|m.len()).map_err(|_|DownloadError::Io)}
    fn rewind(&mut self)->Result<()>{self.file.seek(SeekFrom::Start(0)).map(|_|()).map_err(|_|DownloadError::Io)}
    fn read(&mut self,b:&mut[u8])->Result<usize>{self.file.read(b).map_err(|_|DownloadError::Io)}
    // No directory-entry cleanup can touch a substituted file.
    fn abandon(self)->Result<()>{drop(self);Ok(())}
}
impl AuthorizedTarget for LinuxTarget{
    type Stage=LinuxStage;
    fn ensure_current(&self)->Result<()>{
        let current=open_dir(&self.parent).map_err(|_|DownloadError::DestinationChanged)?;
        check_local(&self.dir)?;
        check_local(&current)?;
        if ids(&current)?!=self.identity||ids(&self.dir)?!=self.identity{
            return Err(DownloadError::DestinationChanged)
        }
        match fs::statat(&self.dir,&self.name,AtFlags::SYMLINK_NOFOLLOW){
            Ok(_)=>Err(DownloadError::ExistingDestination),
            Err(Errno::NOENT)=>Ok(()),
            Err(_)=>Err(DownloadError::Io),
        }
    }
    fn create_stage(&self)->Result<LinuxStage>{
        self.ensure_current()?;
        let flags=OFlags::TMPFILE|OFlags::RDWR|OFlags::CLOEXEC;
        let fd=fs::openat(&self.dir,".",flags,Mode::RUSR|Mode::WUSR)
            .map_err(|_|DownloadError::UnsupportedFilesystem)?;
        Ok(LinuxStage{file:File::from(fd),seal:self.seal.clone()})
    }
    fn publish(&self,stage:LinuxStage)->Result<bool>{
        if !Arc::ptr_eq(&self.seal,&stage.seal){return Err(DownloadError::InvalidDestination)}
        self.ensure_current()?;
        // AT_EMPTY_PATH may require CAP_DAC_READ_SEARCH; procfs link source
        // + SYMLINK_FOLLOW is the documented unprivileged alternative.
        // The source is the currently held file object, not a path to a named
        // staging inode. The destination is anchored to the held directory FD.
        let procfd=proc_fd_dir()?;
        let source=stage.file.as_raw_fd().to_string();
        let resolved=fs::statat(&procfd,source.as_str(),AtFlags::empty()).map_err(|_|DownloadError::Io)?;
        let expected=fs::fstat(&stage.file).map_err(|_|DownloadError::Io)?;
        if resolved.st_dev!=expected.st_dev||resolved.st_ino!=expected.st_ino{return Err(DownloadError::InvalidDestination)}
        fs::linkat(&procfd,source.as_str(),&self.dir,&self.name,AtFlags::SYMLINK_FOLLOW)
            .map_err(|e|if e==Errno::EXIST{DownloadError::ExistingDestination}else{DownloadError::Io})?;
        // Do not falsely report a failed copy if the link was made but
        // directory sync cannot be supported by this filesystem.
        Ok(self.dir.sync_all().is_ok())
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::{fs,os::unix::fs::symlink};
    #[test]fn anonymous_no_clobber_and_renamed_parent(){
        let base=tempfile::tempdir().unwrap();
        let dir=base.path().join("chosen");fs::create_dir(&dir).unwrap();
        let dest=dir.join("result");
        let target=LinuxTarget::from_native_selection(&dest).unwrap();
        let mut stage=target.create_stage().unwrap();
        stage.write(b"file bytes").unwrap();stage.sync_and_len().unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(),0);
        target.publish(stage).unwrap();assert_eq!(fs::read(&dest).unwrap(),b"file bytes");
        assert_eq!(LinuxTarget::from_native_selection(&dest).err().unwrap(),DownloadError::ExistingDestination);
        let target=LinuxTarget::from_native_selection(&dir.join("another")).unwrap();
        let mut stage=target.create_stage().unwrap();stage.write(b"secret").unwrap();
        fs::rename(&dir,base.path().join("old")).unwrap();fs::create_dir(&dir).unwrap();
        assert_eq!(target.publish(stage).unwrap_err(),DownloadError::DestinationChanged);
        assert_eq!(fs::read_dir(&dir).unwrap().count(),0);
        assert_eq!(fs::read_dir(base.path().join("old")).unwrap().count(),1);
    }
    #[test]fn rejects_foreign_stage(){
        let base=tempfile::tempdir().unwrap();
        let a=LinuxTarget::from_native_selection(&base.path().join("a")).unwrap();
        let b=LinuxTarget::from_native_selection(&base.path().join("b")).unwrap();
        let mut stage=a.create_stage().unwrap();stage.write(b"must remain anonymous").unwrap();
        assert_eq!(b.publish(stage).unwrap_err(),DownloadError::InvalidDestination);
        assert_eq!(fs::read_dir(base.path()).unwrap().count(),0);
    }
    #[test]fn rejects_symlink_and_late_conflict(){
        let base=tempfile::tempdir().unwrap();let dir=base.path().join("chosen");fs::create_dir(&dir).unwrap();
        let alias=base.path().join("alias");symlink(&dir,&alias).unwrap();
        assert!(LinuxTarget::from_native_selection(&alias.join("target")).is_err());
        let target=LinuxTarget::from_native_selection(&dir.join("target")).unwrap();
        let mut stage=target.create_stage().unwrap();stage.write(b"download").unwrap();
        fs::write(dir.join("target"),b"other").unwrap();
        assert_eq!(target.publish(stage).unwrap_err(),DownloadError::ExistingDestination);
        assert_eq!(fs::read(dir.join("target")).unwrap(),b"other");
        assert_eq!(fs::read_dir(&dir).unwrap().count(),1);
    }
}
