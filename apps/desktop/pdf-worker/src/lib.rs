//! Standalone private Linux worker proof; not wired into FluxFiles IPC/UI.
//! Host must provide selected immutable snapshots, trusted bundled sidecar
//! executable, and one selected destination directory descriptor. No parser
//! executes in the parent. Native consent and shared job guard remain future
//! integration gates. This proof accepts only limited ordinary PDFs.
#[cfg(not(target_os="linux"))]
compile_error!("This isolated PDF proof is Linux only");
mod protocol;
pub use protocol::{Doc,MAX_INPUT,MAX_OUTPUT};
mod supervisor;
pub use supervisor::{TrustedWorker,VerifiedPdf,Cancellation,supervise};
#[cfg(feature="proof-probes")]
pub use supervisor::proof_probe;
use std::{ffi::{CString,OsStr},fs::File,io::{self,Read,Seek,SeekFrom,Write},os::{fd::{AsRawFd,FromRawFd},unix::ffi::OsStrExt},sync::atomic::{AtomicBool,Ordering}};
fn failure()->io::Error{io::Error::other("PDF proof failed")}
fn os_err()->io::Error{io::Error::last_os_error()}
pub struct Receipt{pub directory_synced:bool}
/// Publish verified worker bytes into a NEW name in the exact already-open
/// native-selected directory. No path based temporary file, no overwrite.
/// Cancellation and shared job commit gate must approve immediately before
/// the atomic link. No changes after the commit boundary are rolled back.
pub fn publish_new(dir:&File,name:&OsStr,verified:&VerifiedPdf,cancel:&AtomicBool,begin_commit:impl FnOnce()->io::Result<()>)->io::Result<Receipt>{
    let data=verified.as_bytes();
    let leaf=name.as_bytes();
    if leaf.is_empty()||leaf.len()>255||leaf.contains(&b'/')||leaf.contains(&b'\\')||
       std::str::from_utf8(leaf).ok().is_none_or(|s|s.chars().any(char::is_control)||!s.to_ascii_lowercase().ends_with(".pdf"))||
       !data.starts_with(b"%PDF-")||data.len()>MAX_OUTPUT||cancel.load(Ordering::Acquire){return Err(failure())}
    let leaf=CString::new(leaf).map_err(|_|failure())?;let dirfd=dir.as_raw_fd();
    if !dir.metadata()?.is_dir(){return Err(failure())}
    let fd=unsafe{libc::openat(dirfd,c".".as_ptr(),libc::O_TMPFILE|libc::O_RDWR|libc::O_CLOEXEC,0o600)};
    if fd<0{return Err(os_err())}
    let mut stage=unsafe{File::from_raw_fd(fd)};
    for chunk in data.chunks(64*1024){if cancel.load(Ordering::Acquire){return Err(failure())}stage.write_all(chunk)?}
    stage.flush()?;stage.seek(SeekFrom::Start(0))?;
    let mut checked=Vec::new();(&mut stage).take((MAX_OUTPUT+1)as u64).read_to_end(&mut checked)?;
    if checked!=data{return Err(failure())}drop(checked);stage.sync_all()?;
    // Use verified procfs link to the held anonymous fd, not a reconstructed
    // user path. O_TMPFILE unsupported filesystem fails closed.
    let proc=unsafe{libc::open(c"/proc/self/fd".as_ptr(),libc::O_DIRECTORY|libc::O_PATH|libc::O_CLOEXEC)};
    if proc<0{return Err(os_err())}let proc=unsafe{File::from_raw_fd(proc)};
    let mut st=std::mem::MaybeUninit::<libc::statfs>::uninit();
    if unsafe{libc::fstatfs(proc.as_raw_fd(),st.as_mut_ptr())}!=0{return Err(os_err())}
    if unsafe{st.assume_init()}.f_type!=0x9fa0{return Err(failure())}
    let fdname=CString::new(stage.as_raw_fd().to_string()).unwrap();
    if cancel.load(Ordering::Acquire){return Err(failure())}
    begin_commit()?;
    if unsafe{libc::linkat(proc.as_raw_fd(),fdname.as_ptr(),dirfd,leaf.as_ptr(),libc::AT_SYMLINK_FOLLOW)}!=0{return Err(os_err())}
    Ok(Receipt{directory_synced:dir.sync_all().is_ok()})
}
