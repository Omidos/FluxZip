//! Linux-only worker isolation. Install before reading any document bytes.
//! No inherited descriptors beyond three fixed pipes/devnull; no open/network,
//! process creation, executable launches, ptrace, external metadata, or IPC
//! syscalls allowed after the kernel filter. Fails closed if unsupported.
use std::io;
const AS_BYTES:libc::rlim_t=256*1024*1024;
const MAX_FILE:libc::rlim_t=16*1024*1024;
fn err()->io::Error{io::Error::last_os_error()}
fn limit(resource:libc::__rlimit_resource_t,value:libc::rlim_t)->io::Result<()>{
    let l=libc::rlimit{rlim_cur:value,rlim_max:value};
    if unsafe{libc::setrlimit(resource,&l)}!=0{return Err(err())}
    let mut actual=libc::rlimit{rlim_cur:0,rlim_max:0};
    if unsafe{libc::getrlimit(resource,&mut actual)}!=0{return Err(err())}
    if actual.rlim_cur!=value||actual.rlim_max!=value{return Err(io::Error::other("hard limit unavailable"))}Ok(())
}
#[cfg(target_arch="x86_64")]
const AUDIT_ARCH:u32=0xc000003e;
#[cfg(target_arch="aarch64")]
const AUDIT_ARCH:u32=0xc00000b7;
const LD:u16=0x20;const JEQ:u16=0x15;const RET:u16=0x06;
const ALLOW:u32=0x7fff0000;const KILL:u32=0x80000000;const DENY:u32=0x00050000|libc::EPERM as u32;
fn stmt(code:u16,k:u32)->libc::sock_filter{libc::sock_filter{code,jt:0,jf:0,k}}
fn jump(k:u32,jt:u8,jf:u8)->libc::sock_filter{libc::sock_filter{code:JEQ,jt,jf,k}}
pub fn install()->io::Result<()>{
    #[cfg(not(any(target_arch="x86_64",target_arch="aarch64")))]
    return Err(io::Error::other("unsupported worker architecture"));
    #[cfg(any(target_arch="x86_64",target_arch="aarch64"))]
    {
        if unsafe{libc::syscall(libc::SYS_close_range,3u32,u32::MAX,0u32)}!=0{return Err(err())}
        limit(libc::RLIMIT_AS,AS_BYTES)?;limit(libc::RLIMIT_CPU,3)?;limit(libc::RLIMIT_FSIZE,MAX_FILE)?;
        limit(libc::RLIMIT_CORE,0)?;limit(libc::RLIMIT_NOFILE,3)?;
        if unsafe{libc::prctl(libc::PR_SET_NO_NEW_PRIVS,1,0,0,0)}!=0{return Err(err())}
        let mut filter=vec![stmt(LD,4),jump(AUDIT_ARCH,1,0),stmt(RET,KILL),stmt(LD,0)];
        // All allowed descriptors are fixed, already-open stdio only.
        let allowed=[
            libc::SYS_read,libc::SYS_write,libc::SYS_readv,libc::SYS_writev,libc::SYS_close,
            libc::SYS_fstat,libc::SYS_lseek,libc::SYS_mmap,libc::SYS_munmap,libc::SYS_mremap,
            libc::SYS_mprotect,libc::SYS_madvise,libc::SYS_brk,libc::SYS_futex,
            libc::SYS_rt_sigaction,libc::SYS_rt_sigprocmask,libc::SYS_rt_sigreturn,
            libc::SYS_sigaltstack,libc::SYS_clock_gettime,libc::SYS_getpid,libc::SYS_gettid,
            libc::SYS_getrandom,libc::SYS_sched_yield,libc::SYS_restart_syscall,
            libc::SYS_exit,libc::SYS_exit_group,
        ];
        for n in allowed{filter.push(jump(n as u32,0,1));filter.push(stmt(RET,ALLOW));}
        filter.push(stmt(RET,DENY));
        let program=libc::sock_fprog{len:filter.len() as u16,filter:filter.as_mut_ptr()};
        if unsafe{libc::prctl(libc::PR_SET_SECCOMP,libc::SECCOMP_MODE_FILTER,&program)}!=0{return Err(err())}
        Ok(())
    }
}
// Test-only proof mode of this standalone candidate. No personal file paths.
#[cfg(feature="proof-probes")]
pub fn probe()->io::Result<()>{
    if std::env::vars_os().next().is_some(){return Err(io::Error::other("inherited environment"))}
    let mut b=[0u8;1];if unsafe{libc::read(100,b.as_mut_ptr().cast(),1)}!= -1||err().raw_os_error()!=Some(libc::EBADF){return Err(io::Error::other("inherited descriptor not closed"))}
    let fd=unsafe{libc::open(c"/dev/null".as_ptr(),libc::O_RDONLY)};
    if fd>=0{unsafe{libc::close(fd)};return Err(io::Error::other("filesystem unexpectedly available"))}
    if err().raw_os_error()!=Some(libc::EPERM){return Err(io::Error::other("filesystem denial not verified"))}
    let fd=unsafe{libc::socket(libc::AF_INET,libc::SOCK_STREAM,0)};
    if fd>=0{unsafe{libc::close(fd)};return Err(io::Error::other("network unexpectedly available"))}
    if err().raw_os_error()!=Some(libc::EPERM){return Err(io::Error::other("socket denial not verified"))}
    let ptr=unsafe{libc::mmap(std::ptr::null_mut(),512*1024*1024,libc::PROT_NONE,libc::MAP_PRIVATE|libc::MAP_ANONYMOUS,-1,0)};
    if ptr!=libc::MAP_FAILED{unsafe{libc::munmap(ptr,512*1024*1024)};return Err(io::Error::other("memory cap failed"))}
    if err().raw_os_error()!=Some(libc::ENOMEM){return Err(io::Error::other("address-space denial not verified"))}
    Ok(())
}
