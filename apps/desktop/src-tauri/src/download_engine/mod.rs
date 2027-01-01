//! Private review candidate. Not wired to any webview command.
//! Caller must confirm the exact normalized HTTPS URL and selected filename in
//! native UI, bind the destination namespace, reserve the shared job registry
//! and keep that reservation until this blocking worker returns.
use reqwest::{Url,blocking::Client,header::{ACCEPT_ENCODING,CONTENT_ENCODING,CONTENT_LENGTH,TRANSFER_ENCODING},redirect::Policy};
use sha2::{Digest,Sha256};
use std::{fmt,io::{self,Read,Write,Seek,SeekFrom},net::{IpAddr,SocketAddr},sync::Arc,time::Duration};
#[cfg(test)] use std::{fs,path::{Path,PathBuf},fs::File};
#[cfg(test)] use tempfile::NamedTempFile;
#[cfg(target_os="linux")] pub mod linux_target;

const CHUNK:usize=64*1024;
// Native confirmation must remain bounded after URL percent-encoding.
const MAX_CONFIRM_URL_BYTES:usize=1024;
const MAX_SIZE:u64=64*1024*1024*1024;
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum DownloadError{InvalidUrl,InvalidDestination,ExistingDestination,DestinationChanged,Network,UnsupportedResponse,TooLarge,Incomplete,Cancelled,Verification,Io,CommitDenied,Cleanup,UnsupportedFilesystem}
impl fmt::Display for DownloadError {
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{write!(f,"Download: {self:?}")}
}
impl std::error::Error for DownloadError{}
type Result<T>=std::result::Result<T,DownloadError>;
#[derive(Clone)]
pub struct Source(Url);
impl fmt::Debug for Source{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str("Source(<redacted URL>)")}}
impl Source {
    pub fn https(raw:&str)->Result<Self>{Self::parse(raw,false)}
    // Test-only loopback transport. Production never permits cleartext.
    #[cfg(test)]
    pub(crate) fn loopback(raw:&str)->Result<Self>{Self::parse(raw,true)}
    fn parse(raw:&str,allow_loopback:bool)->Result<Self>{
        if raw.len()>2048 || raw.chars().any(|c|c.is_control()||c.is_whitespace())||raw.contains('\\'){
            return Err(DownloadError::InvalidUrl)
        }
        let url=Url::parse(raw).map_err(|_|DownloadError::InvalidUrl)?;
        if url.as_str().len()>MAX_CONFIRM_URL_BYTES{return Err(DownloadError::InvalidUrl)}
        let test_loopback=allow_loopback&&matches!(url.scheme(),"http"|"https")&&url.host_str()==Some("127.0.0.1");
        if !(url.scheme()=="https"||test_loopback)||url.host_str().is_none()
            || !url.username().is_empty()||url.password().is_some()
            || url.fragment().is_some()||url.query().is_some() {
            return Err(DownloadError::InvalidUrl);
        }
        let host=url.host_str().ok_or(DownloadError::InvalidUrl)?;
        let host=host.trim_end_matches('.').trim_start_matches('[').trim_end_matches(']');
        if !test_loopback {
            if let Ok(ip)=host.parse::<IpAddr>() {
                if !public_ip(ip){return Err(DownloadError::InvalidUrl)}
            } else if !host.contains('.') || host.eq_ignore_ascii_case("localhost") ||
                host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".home.arpa") {
                return Err(DownloadError::InvalidUrl)
            }
        }
        Ok(Self(url))
    }
    pub fn as_str(&self)->&str{self.0.as_str()}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stage{Receiving,Verifying,Committing}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Progress{pub stage:Stage,pub bytes:u64,pub total:Option<u64>}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Receipt{pub bytes:u64,pub sha256:[u8;32],pub directory_synced:bool}

/// Implemented by the native adapter. This is intentionally not exposed to
/// IPC: a raw path or URL from JavaScript is not a filesystem capability.
/// The adapter is responsible for a directory handle/identity and must
/// implement atomic no-clobber publication in that authorized namespace.
/// `publish` may not overwrite and must leave the original intact on error.
pub trait Staging {
    fn write(&mut self,bytes:&[u8])->Result<()>;
    fn sync_and_len(&mut self)->Result<u64>;
    fn rewind(&mut self)->Result<()>;
    fn read(&mut self,buf:&mut[u8])->Result<usize>;
    fn abandon(self)->Result<()>;
}
pub trait AuthorizedTarget{
    type Stage:Staging;
    fn ensure_current(&self)->Result<()>;
    fn create_stage(&self)->Result<Self::Stage>;
    /// Returns whether directory metadata was durably synced. If publication
    /// succeeded but directory sync failed, return Ok(false), not a misleading
    /// error that invites retry of a completed write.
    fn publish(&self,stage:Self::Stage)->Result<bool>;
}

/// Hooks for a real job lease. `begin_commit` is the atomic cancellation gate.
/// The caller keeps its shared registry reservation until cleanup or success.
pub trait Control{
    fn cancelled(&self)->bool;
    fn progress(&self,progress:Progress)->Result<()>;
    fn begin_commit(&self)->Result<()>;
}
fn check(c:&impl Control)->Result<()>{if c.cancelled(){Err(DownloadError::Cancelled)}else{Ok(())}}
fn network(c:&impl Control)->DownloadError{if c.cancelled(){DownloadError::Cancelled}else{DownloadError::Network}}
fn public_ip(ip:IpAddr)->bool{
    match ip {
        IpAddr::V4(v)=>{
            let [a,b,c,_]=v.octets();
            !(v.is_private()||v.is_loopback()||v.is_link_local()||v.is_multicast()||v.is_unspecified()||
              v.is_broadcast()||v.is_documentation()||a==0||a>=240||
              (a==100&&(64..=127).contains(&b))||(a==198&&(18..=19).contains(&b))||
              (a==192&&b==0&&c==0)||(a==192&&b==88&&c==99))
        }
        IpAddr::V6(v)=>{
            let s=v.segments();
            // Fail closed to currently allocated global-unicast space; deny
            // IPv4-mapped, local, multicast, documentation and tunnel ranges.
            (s[0]&0xe000)==0x2000 && s[0]!=0x2002 && s[0]!=0x3fff && !(s[0]==0x2001&&(s[1]<0x0200||s[1]==0x0db8))
        }
    }
}
struct PublicDns;
impl reqwest::dns::Resolve for PublicDns {
    fn resolve(&self,name:reqwest::dns::Name)->reqwest::dns::Resolving {
        Box::pin(async move{
            let host=name.as_str();
            let addresses:Vec<SocketAddr>=tokio::net::lookup_host((host,0)).await?.collect();
            // Validate actual DNS results, including mixed answers. The
            // transport connects only these returned addresses; no separate
            // preflight resolver / subsequent unvalidated re-resolution.
            if addresses.is_empty()||addresses.iter().any(|a|!public_ip(a.ip())){
                return Err(io::Error::new(io::ErrorKind::PermissionDenied,"Non-public download address").into())
            }
            Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs)
        })
    }
}
fn client()->Result<Client>{
    Client::builder()
        // No system proxy, no cookies feature, no credentials or auth headers,
        // zero redirects. TLS verification remains at Rustls defaults.
        .dns_resolver(Arc::new(PublicDns))
        .no_proxy().redirect(Policy::none()).referer(false).retry(reqwest::retry::never())
        .no_gzip().no_brotli().no_deflate().no_zstd()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(12))
        .build().map_err(|_|DownloadError::Network)
}
/// Read a single confirmed URL. Transfers arbitrary bytes with fixed buffers;
/// no decompression/automatic open/execution. No URL or network diagnostic
/// (which can include private details) is printed or returned.
pub fn download(source:Source,target:&impl AuthorizedTarget,c:&impl Control)->Result<Receipt>{
    check(c)?;target.ensure_current()?;
    let client=client()?;
    // Do not accept server-provided names, content disposition, ranges, or
    // credentials. A fresh client performs exactly this selected GET.
    let response=client.get(source.0.clone()).header(ACCEPT_ENCODING,"identity")
        .send().map_err(|_|network(c))?;
    receive_response(response,&source.0,None,target,c)
}

pub(crate) fn receive_response(mut response:reqwest::blocking::Response,url:&Url,expected_length:Option<u64>,target:&impl AuthorizedTarget,c:&impl Control)->Result<Receipt>{
    check(c)?;
    // Reject redirects and partial responses, even same-origin.
    if response.status()!=reqwest::StatusCode::OK || response.url()!=url {
        return Err(DownloadError::UnsupportedResponse);
    }
    if response.headers().get_all(CONTENT_ENCODING).iter().any(|v|v.as_bytes()!=b"identity"){
        return Err(DownloadError::UnsupportedResponse);
    }
    if response.headers().get_all(CONTENT_LENGTH).iter().count()>1 {
        return Err(DownloadError::UnsupportedResponse);
    }
    // MVP requires explicit, parser-validated length. HTTP framing may
    // be normalized by Hyper before headers are exposed; do not claim raw
    // duplicate-header detection. Reject any visible transfer-encoding.
    if response.headers().contains_key(TRANSFER_ENCODING){return Err(DownloadError::UnsupportedResponse)}
    let declared=Some(response.headers().get(CONTENT_LENGTH)
        .and_then(|v|v.to_str().ok()).and_then(|s|s.parse::<u64>().ok())
        .ok_or(DownloadError::UnsupportedResponse)?);
    if expected_length.is_some() && declared!=expected_length{return Err(DownloadError::Incomplete)}
    if declared.is_some_and(|n|n>MAX_SIZE){return Err(DownloadError::TooLarge)}
    target.ensure_current()?;
    let mut stage=target.create_stage()?;
    let receipt=(||->Result<Receipt>{
        let mut digest=Sha256::new();
        let mut buf=vec![0u8;CHUNK];
        let mut bytes=0u64;
        c.progress(Progress{stage:Stage::Receiving,bytes,total:declared})?;
        loop{
            check(c)?;
            let n=response.read(&mut buf).map_err(|_|network(c))?;
            if n==0{break}
            bytes=bytes.checked_add(n as u64).ok_or(DownloadError::TooLarge)?;
            if bytes>MAX_SIZE{return Err(DownloadError::TooLarge)}
            if declared.is_some_and(|len|bytes>len){return Err(DownloadError::Incomplete)}
            stage.write(&buf[..n])?;
            digest.update(&buf[..n]);
            c.progress(Progress{stage:Stage::Receiving,bytes,total:declared})?;
        }
        if declared.is_some_and(|len|bytes!=len){return Err(DownloadError::Incomplete)}
        check(c)?;
        c.progress(Progress{stage:Stage::Verifying,bytes,total:Some(bytes)})?;
        let expected:[u8;32]=digest.finalize().into();
        if stage.sync_and_len()?!=bytes{return Err(DownloadError::Verification)}
        stage.rewind()?;
        let mut verified=Sha256::new();
        loop{
            check(c)?;
            let n=stage.read(&mut buf)?;
            if n==0{break}
            verified.update(&buf[..n]);
        }
        if <[u8;32]>::from(verified.finalize())!=expected{return Err(DownloadError::Verification)}
        target.ensure_current()?;check(c)?;
        c.begin_commit()?;
        // After the gate cancel is too late; no successful cancellation can
        // race publication. Commit itself is authorized/atomic/no-clobber.
        // The atomic gate publishes the committing phase itself. No further
        // fallible UI event may report a fictitious cancellation.
        Ok(Receipt{bytes,sha256:expected,directory_synced:false})
    })();
    match receipt{
        Err(error)=>{stage.abandon()?;Err(error)},
        Ok(mut receipt)=>{receipt.directory_synced=target.publish(stage)?;Ok(receipt)}
    }
}

/// Synthetic fixture and demonstration of the publication contract only.
/// It is not safe to wire this path-based fixture to untrusted real desktop
/// paths: a cooperating process lock is not an OS-directory capability.
#[cfg(test)]
struct TestTarget{parent:PathBuf,dest:PathBuf}
#[cfg(test)]
impl TestTarget{
    fn new(parent:&Path,name:&str)->Self{Self{parent:parent.to_owned(),dest:parent.join(name)}}
}
#[cfg(test)]
impl Staging for NamedTempFile {
    fn write(&mut self,b:&[u8])->Result<()>{self.as_file_mut().write_all(b).map_err(|_|DownloadError::Io)}
    fn sync_and_len(&mut self)->Result<u64>{let f=self.as_file_mut();f.flush().map_err(|_|DownloadError::Io)?;f.sync_all().map_err(|_|DownloadError::Io)?;f.metadata().map(|m|m.len()).map_err(|_|DownloadError::Io)}
    fn rewind(&mut self)->Result<()>{self.as_file_mut().seek(SeekFrom::Start(0)).map(|_|()).map_err(|_|DownloadError::Io)}
    fn read(&mut self,b:&mut[u8])->Result<usize>{self.as_file_mut().read(b).map_err(|_|DownloadError::Io)}
    fn abandon(self)->Result<()>{self.close().map_err(|_|DownloadError::Cleanup)}
}
#[cfg(test)]
impl AuthorizedTarget for TestTarget{
    type Stage=NamedTempFile;
    fn ensure_current(&self)->Result<()>{
        if !self.parent.is_dir(){return Err(DownloadError::DestinationChanged)}
        match fs::symlink_metadata(&self.dest){
            Ok(_)=>Err(DownloadError::ExistingDestination),
            Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(()),
            Err(_)=>Err(DownloadError::InvalidDestination)
        }
    }
    fn create_stage(&self)->Result<NamedTempFile>{NamedTempFile::new_in(&self.parent).map_err(|_|DownloadError::Io)}
    fn publish(&self,stage:NamedTempFile)->Result<bool>{
        stage.persist_noclobber(&self.dest).map(|_|File::open(&self.parent).and_then(|f|f.sync_all()).is_ok()).map_err(|e|{
            let code=if e.error.kind()==io::ErrorKind::AlreadyExists{DownloadError::ExistingDestination}else{DownloadError::Io};
            if e.file.close().is_err(){DownloadError::Cleanup}else{code}
        })
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{cell::{Cell,RefCell},net::{TcpListener,TcpStream},thread};
    struct C{cancel:Cell<bool>,limit:Option<u64>,deny_commit:bool,events:RefCell<Vec<Progress>>,commits:Cell<usize>}
    impl C{fn normal()->Self{Self{cancel:Cell::new(false),limit:None,deny_commit:false,events:RefCell::new(vec![]),commits:Cell::new(0)}}}
    impl Control for C{
        fn cancelled(&self)->bool{self.cancel.get()}
        fn progress(&self,p:Progress)->Result<()>{
            self.events.borrow_mut().push(p);
            if self.limit.is_some_and(|n|p.bytes>=n){self.cancel.set(true);}
            Ok(())
        }
        fn begin_commit(&self)->Result<()>{check(self)?;if self.deny_commit{return Err(DownloadError::CommitDenied)}self.commits.set(self.commits.get()+1);Ok(())}
    }
    fn read_request(stream:&mut TcpStream){
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut req=vec![];let mut byte=[0];
        while req.len()<8192 && !req.ends_with(b"\r\n\r\n"){
            if stream.read(&mut byte).unwrap_or(0)==0{break}req.push(byte[0]);
        }
        let request=String::from_utf8_lossy(&req).to_lowercase();
        assert!(request.starts_with("get /fixture http/"));
        assert!(!request.contains("\nauthorization:")&&!request.contains("\ncookie:")&&!request.contains("\nproxy-authorization:"));
    }
    fn serve(response:Vec<u8>)->(Source,thread::JoinHandle<()>){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let addr=listener.local_addr().unwrap();
        let worker=thread::spawn(move||{
            let(mut stream,_)=listener.accept().unwrap();read_request(&mut stream);
            let _=stream.write_all(&response);
        });
        (Source::loopback(&format!("http://{addr}/fixture")).unwrap(),worker)
    }
    fn response(body:&[u8])->Vec<u8>{
        let mut out=format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).into_bytes();out.extend(body);out
    }
    fn untouched(path:&Path){assert_eq!(fs::read_dir(path).unwrap().count(),0)}
    #[test]fn rejects_credentials_and_non_https(){
        for s in ["http://example.com/file","http://127.0.0.1/file","file:///tmp/x","ftp://example.com/x","https://u:p@example.com/x","https://example.com/x?k=y","https://example.com/x#f","https://example.com/a b","https://example.com\\x","https://127.0.0.1/a","https://10.1.2.3/a","https://[::1]/a","https://169.254.169.254/a","https://100.64.1.1/a","https://localhost/a","https://printer.local/a"]{
            assert_eq!(Source::https(s).unwrap_err(),DownloadError::InvalidUrl,"{}",s);
        }
        assert_eq!(Source::https("https://example.com/a").unwrap().as_str(),"https://example.com/a");
    }
    #[test]fn normalized_url_confirmation_cap_and_private_aliases(){
        let prefix="https://example.com/";
        let max=format!("{prefix}{}", "a".repeat(MAX_CONFIRM_URL_BYTES-prefix.len()));
        assert_eq!(Source::https(&max).unwrap().as_str().len(),MAX_CONFIRM_URL_BYTES);
        assert!(Source::https(&(max+"a")).is_err());
        let encoded=format!("{prefix}{}", "あ".repeat(150));
        assert!(encoded.len()<1024&&Url::parse(&encoded).unwrap().as_str().len()>MAX_CONFIRM_URL_BYTES);
        assert!(Source::https(&encoded).is_err());
        for v in ["https://2130706433/fixture","https://0x7f000001/fixture","https://0177.0.0.1/fixture","https://[::ffff:127.0.0.1]/fixture"]{
            assert!(Source::https(v).is_err(),"{v}");
        }
    }
    #[test]fn actual_stream_and_hash(){
        let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"copy.bin");
        let body:Vec<u8>=(0..200_123).map(|i|(i%251)as u8).collect();
        let (source,server)=serve(response(&body));let c=C::normal();
        let receipt=download(source,&target,&c).unwrap();server.join().unwrap();
        assert_eq!(receipt.bytes,body.len() as u64);
        assert_eq!(receipt.sha256,< [u8;32] >::from(Sha256::digest(&body)));
        assert_eq!(fs::read(target.dest).unwrap(),body);
        assert_eq!(fs::read_dir(t.path()).unwrap().count(),1);
        assert_eq!(c.commits.get(),1);
        assert!(c.events.borrow().iter().any(|p|p.stage==Stage::Verifying));
        assert!(c.events.borrow().windows(2).all(|p|p[0].bytes<=p[1].bytes));
    }
    #[cfg(target_os="linux")]
    #[test]
    fn actual_stream_linux_anchored_target(){
        let t=tempfile::tempdir().unwrap();
        let dest=t.path().join("download");
        let target=linux_target::LinuxTarget::from_native_selection(&dest).unwrap();
        let body:Vec<u8>=(0..135_017).map(|i|(i%251)as u8).collect();
        let (source,server)=serve(response(&body));
        let receipt=download(source,&target,&C::normal()).unwrap();
        server.join().unwrap();
        assert_eq!(receipt.bytes,body.len() as u64);
        assert_eq!(receipt.sha256,< [u8;32] >::from(Sha256::digest(&body)));
        assert_eq!(fs::read(dest).unwrap(),body);
        assert_eq!(fs::read_dir(t.path()).unwrap().count(),1);
    }
    #[test]fn chunked_without_valid_length_rejected(){
        let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"chunk");
        let (source,server)=serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n".to_vec());
        let c=C::normal();assert_eq!(download(source,&target,&c).unwrap_err(),DownloadError::UnsupportedResponse);server.join().unwrap();
        untouched(t.path());
    }
    #[test]fn public_address_policy_filters_actual_ip_results(){
        for value in ["127.0.0.1","169.254.169.254","100.64.0.1","192.0.0.8","198.18.0.1","0.1.2.3","224.0.0.1","::1","fc00::1","fe80::1","::ffff:10.0.0.1","2002:0a00:1::","2001:db8::1","3fff::1"]{
            assert!(!public_ip(value.parse().unwrap()),"{value}");
        }
        // Static classification only, no requests or DNS to these addresses.
        for value in ["8.8.8.8","1.1.1.1","2606:4700:4700::1111"]{assert!(public_ip(value.parse().unwrap()));}
    }
    #[test]fn ambiguous_transfer_encoding_not_published(){
        let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"x");
        let (source,server)=serve(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\nabc\r\n0\r\n\r\n".to_vec());
        let error=download(source,&target,&C::normal()).unwrap_err();server.join().unwrap();
        assert!(matches!(error,DownloadError::UnsupportedResponse|DownloadError::Network));
        untouched(t.path());
    }
    #[test]fn redirect_and_partial_and_encoding_rejected(){
        for headers in [
            "HTTP/1.1 302 Found\r\nLocation: https://example.invalid/never\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        ]{
            let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"x");
            let (source,server)=serve(headers.as_bytes().to_vec());
            assert_eq!(download(source,&target,&C::normal()).unwrap_err(),DownloadError::UnsupportedResponse);
            server.join().unwrap();untouched(t.path());
        }
    }
    #[test]fn oversized_and_truncated_never_published(){
        for declared in [MAX_SIZE+1,60u64]{
            let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"x");
            let (source,server)=serve(format!("HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\nshort").into_bytes());
            let e=download(source,&target,&C::normal()).unwrap_err();server.join().unwrap();
            assert!(matches!(e,DownloadError::TooLarge|DownloadError::Incomplete|DownloadError::Network));
            untouched(t.path());
        }
    }
    #[test]fn cancelled_and_commit_denied_clean_staging(){
        for cancellation in [true,false]{
            let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"x");
            let (source,server)=serve(response(&vec![7u8;200_000]));
            let mut c=C::normal();if cancellation{c.limit=Some(1)}else{c.deny_commit=true}
            let e=download(source,&target,&c).unwrap_err();server.join().unwrap();
            assert_eq!(e,if cancellation{DownloadError::Cancelled}else{DownloadError::CommitDenied});
            untouched(t.path());assert_eq!(c.commits.get(),0);
        }
    }
    #[test]fn existing_destination_never_requests_or_overwrites(){
        let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"x");
        fs::write(&target.dest,b"original").unwrap();
        let source=Source::loopback("http://127.0.0.1:1/fixture").unwrap();
        assert_eq!(download(source,&target,&C::normal()).unwrap_err(),DownloadError::ExistingDestination);
        assert_eq!(fs::read(target.dest).unwrap(),b"original");
    }
    #[test]fn target_appearing_at_commit_no_clobber(){
        struct Racing<'a>{control:C,target:&'a Path}
        impl Control for Racing<'_>{
            fn cancelled(&self)->bool{self.control.cancelled()}
            fn progress(&self,p:Progress)->Result<()>{self.control.progress(p)}
            fn begin_commit(&self)->Result<()>{fs::write(self.target,b"new unrelated file").unwrap();Ok(())}
        }
        let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"x");
        let (source,server)=serve(response(b"download"));
        let c=Racing{control:C::normal(),target:&target.dest};
        assert_eq!(download(source,&target,&c).unwrap_err(),DownloadError::ExistingDestination);
        server.join().unwrap();
        assert_eq!(fs::read(&target.dest).unwrap(),b"new unrelated file");
        assert_eq!(fs::read_dir(t.path()).unwrap().count(),1);
    }
    #[cfg(target_os="linux")]
    #[test]
    #[ignore="requires local openssl and Python test tools, no external traffic"]
    fn rejects_untrusted_tls_certificate(){
        use std::{io::{BufRead,BufReader},process::{Command,Stdio}};
        let t=tempfile::tempdir().unwrap();
        let key=t.path().join("key.pem");let cert=t.path().join("cert.pem");
        let output=Command::new("openssl").args(["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=127.0.0.1","-addext","subjectAltName=IP:127.0.0.1","-keyout"]).arg(&key).arg("-out").arg(&cert).output().unwrap();
        assert!(output.status.success());
        let script=r#"import sys,socket,ssl
context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(sys.argv[1],sys.argv[2])
server=socket.socket()
server.bind(("127.0.0.1",0));server.listen(1);server.settimeout(10)
print(server.getsockname()[1],flush=True)
sock,addr=server.accept()
sock.settimeout(8)
try:
    with context.wrap_socket(sock,server_side=True) as conn:
        conn.recv(4096)
        conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc")
        sys.exit(2)
except ssl.SSLError:
    sys.exit(0)
"#;
        let mut server=Command::new("python3").args(["-u","-c",script]).arg(&cert).arg(&key).stdout(Stdio::piped()).spawn().unwrap();
        let mut port=String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut port).unwrap();
        let port:u16=port.trim().parse().unwrap();
        let target=TestTarget::new(t.path(),"must-not-exist");
        let result=download(Source::loopback(&format!("https://127.0.0.1:{port}/fixture")).unwrap(),&target,&C::normal());
        let status=server.wait().unwrap();
        assert_eq!(result.unwrap_err(),DownloadError::Network);
        assert!(status.success(),"TLS was accepted instead of rejecting an untrusted cert");
        assert!(!target.dest.exists());
    }
    #[test]fn https_never_downgrades_to_plaintext(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
        let server=thread::spawn(move||{
            let(mut stream,_)=listener.accept().unwrap();stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut first=[0u8;1];stream.read_exact(&mut first).unwrap(); // retries Interrupted
            assert_eq!(first[0],0x16,"expected TLS ClientHello, not HTTP GET");
            let _=stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc");
        });
        let t=tempfile::tempdir().unwrap();let target=TestTarget::new(t.path(),"x");
        assert_eq!(download(Source::loopback(&format!("https://{address}/fixture")).unwrap(),&target,&C::normal()).unwrap_err(),DownloadError::Network);
        server.join().unwrap();untouched(t.path());
    }
}
