#![cfg(feature="proof-probes")]
use fluxpdf_worker::{supervise,proof_probe,publish_new,Doc,TrustedWorker};
use sha2::{Digest,Sha256};
use std::{fs::{self,File},os::fd::AsRawFd,path::{Path,PathBuf},sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
fn worker_path()->&'static Path{Path::new(env!("CARGO_BIN_EXE_fluxpdf-worker"))}
fn worker()->TrustedWorker{let bytes=fs::read(worker_path()).unwrap();let digest=Sha256::digest(&bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();TrustedWorker::from_embedded(&bytes,&digest).unwrap()}
fn fixture(name:&str)->Vec<u8>{fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()}
fn doc(name:&str,pages:Vec<u32>)->Doc{(fixture(name),pages)}
fn cancelled()->AtomicBool{AtomicBool::new(false)}
struct Temp(PathBuf);
impl Temp{fn new()->Self{let p=std::env::temp_dir().join(format!("fluxpdf-proof-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&p).unwrap();Self(p)}}
impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]fn worker_isolation_hard_limits_and_no_inherited_descriptor(){
    let t=Temp::new();let path=t.0.join("synthetic.txt");fs::write(&path,b"synthetic").unwrap();let f=File::open(path).unwrap();
    // Inheritable test fd. Worker must close it prior to isolation.
    let fd=unsafe{libc::fcntl(f.as_raw_fd(),libc::F_DUPFD,100)};assert_eq!(fd,100);
    let result=proof_probe(&worker(),"--sandbox-probe",&cancelled(),Duration::from_secs(2));
    unsafe{libc::close(fd)};
    assert_eq!(result.unwrap(),b"sandbox-ok");
}
#[test]fn merge_extract_order_text_crop_rotation_and_no_clobber(){
    let a=fixture("a.pdf");let b=fixture("b.pdf");
    let result=supervise(&worker(),&[(a.clone(),vec![3,1]),(b.clone(),vec![2])],&cancelled()).unwrap();
    let pdf=lopdf::Document::load_mem(result.as_bytes()).unwrap();
    assert_eq!(pdf.get_pages().len(),3);
    for (n,text) in [(1,"Gamma synthetic"),(2,"Alpha synthetic"),(3,"Epsilon synthetic")]{
        assert!(pdf.extract_text(&[n]).unwrap().contains(text));
    }
    let id=pdf.get_pages()[&1];let page=pdf.get_dictionary(id).unwrap();
    assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(),90);
    assert_eq!(page.get(b"CropBox").unwrap().as_array().unwrap().len(),4);
    assert_eq!(fixture("a.pdf"),a);assert_eq!(fixture("b.pdf"),b);
    let all=supervise(&worker(),&[doc("a.pdf",vec![]),doc("b.pdf",vec![])],&cancelled()).unwrap();
    assert_eq!(lopdf::Document::load_mem(all.as_bytes()).unwrap().get_pages().len(),5);
    let one=supervise(&worker(),&[doc("a.pdf",vec![2])],&cancelled()).unwrap();
    assert!(lopdf::Document::load_mem(one.as_bytes()).unwrap().extract_text(&[1]).unwrap().contains("Beta synthetic"));
    let t=Temp::new();let dir=File::open(&t.0).unwrap();
    publish_new(&dir,Path::new("result.pdf").as_os_str(),&result,&cancelled(),||Ok(())).unwrap();
    assert_eq!(fs::read(t.0.join("result.pdf")).unwrap(),result.as_bytes());
    assert!(publish_new(&dir,Path::new("result.pdf").as_os_str(),&one,&cancelled(),||Ok(())).is_err());
    assert_eq!(fs::read(t.0.join("result.pdf")).unwrap(),result.as_bytes());
    let denied=Path::new("denied.pdf").as_os_str();assert!(publish_new(&dir,denied,&one,&cancelled(),||Err(std::io::Error::other("denied"))).is_err());assert!(!t.0.join(denied).exists());
    let cancel=AtomicBool::new(true);assert!(publish_new(&dir,Path::new("cancelled.pdf").as_os_str(),&one,&cancel,||Ok(())).is_err());assert!(!t.0.join("cancelled.pdf").exists());
    assert_eq!(fs::read_dir(&t.0).unwrap().count(),1);
}
#[test]fn encrypted_external_bomb_cycle_fail_closed_and_bounded(){
    for name in ["encrypted.pdf","encrypted_empty.pdf","external.pdf","bomb.pdf","nested_bomb.pdf","object_stream_bomb.pdf","cycle.pdf","reachable_action.pdf"]{
        let now=Instant::now();assert!(supervise(&worker(),&[doc(name,vec![])],&cancelled()).is_err(),"{name} unexpectedly accepted");
        assert!(now.elapsed()<Duration::from_secs(6),"{name} exceeded timeout");
    }
    assert!(supervise(&worker(),&[doc("a.pdf",vec![4])],&cancelled()).is_err());
    assert!(supervise(&worker(),&[doc("flate.pdf",vec![])],&cancelled()).is_ok());
    assert!(supervise(&worker(),&[doc("object_stream.pdf",vec![])],&cancelled()).is_ok());
}
#[test]fn hard_wall_and_cancellation_stop_worker(){
    let now=Instant::now();assert!(proof_probe(&worker(),"--hang-probe",&cancelled(),Duration::from_millis(100)).is_err());
    assert!(now.elapsed()<Duration::from_secs(2));
    let cancel=cancelled();let now=Instant::now();
    std::thread::scope(|s|{s.spawn(||{std::thread::sleep(Duration::from_millis(50));cancel.store(true,Ordering::Release)});assert!(proof_probe(&worker(),"--hang-probe",&cancel,Duration::from_secs(5)).is_err());});
    assert!(now.elapsed()<Duration::from_secs(2));
}

#[test]fn hard_cpu_limit_and_independent_parent_output_cap(){
    use std::{process::{Command,Stdio},os::unix::process::ExitStatusExt};
    let mut child=Command::new(worker_path()).arg("--hang-probe").env_clear().current_dir("/")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let now=Instant::now();
    loop{
        if let Some(status)=child.try_wait().unwrap(){
            assert!(matches!(status.signal(),Some(libc::SIGKILL|libc::SIGXCPU)),"unexpected exit {status:?}");break
        }
        if now.elapsed()>Duration::from_secs(10){let _=child.kill();let _=child.wait();panic!("hard CPU limit not observed")}
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(proof_probe(&worker(),"--oversize-probe",&cancelled(),Duration::from_secs(5)).is_err());
}

#[test]fn no_active_page_or_catalog_action_transferred(){
    let result=supervise(&worker(),&[doc("actions.pdf",vec![1])],&cancelled()).unwrap();
    let pdf=lopdf::Document::load_mem(result.as_bytes()).unwrap();
    assert!(pdf.extract_text(&[1]).unwrap().contains("Delta synthetic"));
    assert!(!result.as_bytes().windows(b"synthetic-inert-marker".len()).any(|x|x==b"synthetic-inert-marker"));
    let page=pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();assert!(!page.has(b"AA"));assert!(!page.has(b"Annots"));
    let catalog=pdf.get_dictionary(pdf.trailer.get(b"Root").unwrap().as_reference().unwrap()).unwrap();assert!(!catalog.has(b"OpenAction"));
}

#[test]fn helper_digest_and_sealed_execution_survive_original_buffer_mutation(){
    let mut bytes=fs::read(worker_path()).unwrap();let digest=Sha256::digest(&bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();
    assert!(TrustedWorker::from_embedded(&bytes,&"00".repeat(32)).is_err());
    let trusted=TrustedWorker::from_embedded(&bytes,&digest).unwrap();bytes.fill(0);
    assert!(TrustedWorker::from_embedded(&bytes,&digest).is_err());
    assert_eq!(proof_probe(&trusted,"--sandbox-probe",&cancelled(),Duration::from_secs(2)).unwrap(),b"sandbox-ok");
}
