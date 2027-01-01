//! Shared Linux PDF sidecar supervisor. No parser dependency in the desktop host.
use super::protocol::{self,Doc,MAX_OUTPUT};
use sha2::{Digest,Sha256};
use std::{ffi::CString,fs::File,io::{self,Read,Write},os::fd::{AsRawFd,FromRawFd},path::PathBuf,process::{Command,Stdio},sync::atomic::{AtomicBool,Ordering},thread,time::{Duration,Instant}};
pub trait Cancellation{fn cancelled(&self)->bool;}
impl Cancellation for AtomicBool{fn cancelled(&self)->bool{self.load(Ordering::Acquire)}}
const MAX_HELPER:usize=32*1024*1024;
/// Fixed compile-time embedded image -> sealed immutable anonymous executable.
/// No input/user path or installed executable is opened by this host.
pub struct TrustedWorker{file:File}
impl TrustedWorker{
    pub fn from_embedded(image:&[u8],expected:&str)->io::Result<Self>{
        if image.is_empty()||image.len()>MAX_HELPER||expected.len()!=64||
            !Sha256::digest(image).iter().map(|b|format!("{b:02x}")).collect::<String>().eq_ignore_ascii_case(expected){return Err(failure())}
        let fd=unsafe{libc::memfd_create(c"fluxpdf-worker".as_ptr(),libc::MFD_CLOEXEC|libc::MFD_ALLOW_SEALING)};
        if fd<0{return Err(io::Error::last_os_error())}
        let mut writable=unsafe{File::from_raw_fd(fd)};writable.write_all(image)?;writable.flush()?;
        if unsafe{libc::fchmod(writable.as_raw_fd(),0o500)}!=0{return Err(failure())}
        let seals=libc::F_SEAL_WRITE|libc::F_SEAL_GROW|libc::F_SEAL_SHRINK|libc::F_SEAL_SEAL;
        if unsafe{libc::fcntl(writable.as_raw_fd(),libc::F_ADD_SEALS,seals)}!=0{return Err(failure())}
        let actual=unsafe{libc::fcntl(writable.as_raw_fd(),libc::F_GET_SEALS)};
        if actual<0||actual&seals!=seals{return Err(failure())}
        let proc=unsafe{libc::open(c"/proc/self/fd".as_ptr(),libc::O_DIRECTORY|libc::O_PATH|libc::O_CLOEXEC)};
        if proc<0{return Err(failure())}let proc=unsafe{File::from_raw_fd(proc)};
        let mut st=std::mem::MaybeUninit::<libc::statfs>::uninit();
        if unsafe{libc::fstatfs(proc.as_raw_fd(),st.as_mut_ptr())}!=0||unsafe{st.assume_init()}.f_type!=0x9fa0{return Err(failure())}
        let name=CString::new(writable.as_raw_fd().to_string()).unwrap();
        let fd=unsafe{libc::openat(proc.as_raw_fd(),name.as_ptr(),libc::O_RDONLY|libc::O_CLOEXEC)};
        if fd<0{return Err(failure())}let file=unsafe{File::from_raw_fd(fd)};
        let actual=unsafe{libc::fcntl(file.as_raw_fd(),libc::F_GET_SEALS)};
        if actual<0||actual&seals!=seals{return Err(failure())}
        Ok(Self{file})
    }
    fn exec_path(&self)->PathBuf{PathBuf::from(format!("/proc/self/fd/{}",self.file.as_raw_fd()))}
}

fn failure()->io::Error{io::Error::other("PDF worker failed or was cancelled; no output published")}
pub struct VerifiedPdf(Vec<u8>);
impl VerifiedPdf{pub fn as_bytes(&self)->&[u8]{&self.0}}
pub fn supervise(worker:&TrustedWorker,docs:&[Doc],cancel:&impl Cancellation)->io::Result<VerifiedPdf>{
    let frame=protocol::encode(docs)?;
    let bytes=run(worker,"--worker",frame,cancel,Duration::from_secs(5))?;
    if !bytes.starts_with(b"%PDF-")||bytes.len()>MAX_OUTPUT{return Err(failure())}Ok(VerifiedPdf(bytes))
}
// This mode selection is only reachable by proof integration tests, not by
// values from the PDF frame or a future renderer. Production should omit probes.
#[cfg(feature="proof-probes")]
#[doc(hidden)]
pub fn proof_probe(worker:&TrustedWorker,mode:&str,cancel:&impl Cancellation,wall:Duration)->io::Result<Vec<u8>>{
    if !matches!(mode,"--sandbox-probe"|"--hang-probe"|"--oversize-probe"){return Err(failure())}
    run(worker,mode,Vec::new(),cancel,wall)
}
fn run(worker:&TrustedWorker,mode:&str,frame:Vec<u8>,cancel:&impl Cancellation,wall:Duration)->io::Result<Vec<u8>>{
    if cancel.cancelled(){return Err(failure())}
    // Absolute binary is determined by trusted application packaging/test
    // harness, not a document path or renderer input. No inherited env.
    let started=Instant::now();
    let mut child=Command::new(worker.exec_path()).arg(mode).env_clear().current_dir("/")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut input=child.stdin.take().ok_or_else(failure)?;
    let output=child.stdout.take().ok_or_else(failure)?;
    // Concurrent, capped pipes eliminate child/parent pipe deadlocks; on
    // timeout or cancel, killing the child releases both pipe endpoints.
    let send=thread::Builder::new().spawn(move||input.write_all(&frame));
    let send=match send{Ok(t)=>t,Err(e)=>{let _=child.kill();let _=child.wait();return Err(e)}};
    let read=thread::Builder::new().spawn(move||->io::Result<Vec<u8>>{
        let mut bytes=Vec::new();output.take((MAX_OUTPUT+1) as u64).read_to_end(&mut bytes)?;
        if bytes.len()>MAX_OUTPUT{return Err(failure())}Ok(bytes)
    });
    let read=match read{Ok(t)=>t,Err(e)=>{let _=child.kill();let _=child.wait();let _=send.join();return Err(e)}};
    let status=loop{
        if cancel.cancelled()||started.elapsed()>wall{
            let _=child.kill();let _=child.wait();break Err(failure())
        }
        match child.try_wait(){Ok(Some(status))=>break Ok(status),Ok(None)=>thread::sleep(Duration::from_millis(5)),Err(e)=>{let _=child.kill();let _=child.wait();break Err(e)}}
    };
    let written=send.join().map_err(|_|failure())?;
    let result=read.join().map_err(|_|failure())?;
    if cancel.cancelled()||!status?.success(){return Err(failure())}
    written?;result
}
