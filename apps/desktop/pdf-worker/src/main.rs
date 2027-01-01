#[cfg(not(target_os="linux"))]
compile_error!("This isolated PDF proof is Linux only");
mod pdf;
mod protocol;
mod sandbox;
fn main(){
    use std::io::Write;
    // Do not process any untrusted input or emit detailed parser errors before
    // kernel hard limits and syscall isolation are fully installed.
    let mode=std::env::args().nth(1).unwrap_or_default();
    if sandbox::install().is_err(){std::process::exit(72)}
    #[cfg(feature="proof-probes")]
    if mode=="--sandbox-probe"{
        if sandbox::probe().is_err(){std::process::exit(73)}
        let _=std::io::stdout().write_all(b"sandbox-ok");return
    }
    #[cfg(feature="proof-probes")]
    if mode=="--hang-probe"{loop{std::hint::spin_loop()}}
    #[cfg(feature="proof-probes")]
    if mode=="--oversize-probe"{
        let mut out=std::io::stdout().lock();
        let data=[0u8;65536];for _ in 0..=protocol::MAX_OUTPUT/data.len(){if out.write_all(&data).is_err(){std::process::exit(75)}}
        return
    }
    if mode!="--worker"{std::process::exit(74)}
    let result=protocol::read_frame().and_then(pdf::compose);
    match result{
        Ok(bytes)=>{if std::io::stdout().lock().write_all(&bytes).is_err(){std::process::exit(75)}},
        Err(_)=>std::process::exit(76),
    }
}
