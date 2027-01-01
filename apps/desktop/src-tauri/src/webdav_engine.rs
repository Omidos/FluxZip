use crate::{download_engine::{self as download,Control,DownloadError},jobs::{self,Access,JobRegistry,Resource}};
use reqwest::{Url,blocking::Client,header::{ACCEPT_ENCODING,CONTENT_ENCODING,ETAG,IF_MATCH,CONTENT_TYPE},redirect::Policy};
use percent_encoding::percent_decode_str;
use roxmltree::{Document,ParsingOptions,Node};
use std::{io::Read,collections::{HashSet,BTreeMap},sync::Arc,time::{Duration,Instant},path::Path,net::{IpAddr,SocketAddr}};
use serde::Serialize;
const MAX_XML:usize=2*1024*1024;
const MAX_ENTRIES:usize=4096;
const DAV:&str="DAV:";
const BODY:&str=r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/><D:getcontentlength/><D:getetag/></D:prop></D:propfind>"#;
#[derive(Debug,PartialEq,Eq)] pub(crate) enum Error{Endpoint,Network,Response,Xml,UnsafeHref,Limit,Changed,NotFile,Conflict,Transfer(DownloadError)}
type Result<T>=std::result::Result<T,Error>;
#[derive(Clone)] pub(crate) struct Endpoint{url:Url,segments:Vec<String>,client:Client,address:SocketAddr}
#[derive(Clone)] pub(crate) struct Entry{url:Url,collection:bool,length:Option<u64>,etag:Option<String>,name:String}
impl Entry {pub(crate) fn name(&self)->&str{&self.name} pub(crate) fn collection(&self)->bool{self.collection} pub(crate) fn length(&self)->Option<u64>{self.length}}
fn unreserved(b:u8)->bool{b.is_ascii_alphanumeric()||matches!(b,b'-'|b'.'|b'_'|b'~')}
fn pchar(b:u8)->bool{unreserved(b)||b"!$&'()*+,;=:@".contains(&b)}
// Compare encoded segment identities. Decode only unreserved bytes for URI
// equality (RFC 3986 §2.2–2.4); reserved percent octets must never turn into
// literal delimiters. Decode the full value separately for display/safety.
fn segments(raw:&str)->Result<Vec<String>>{
 if !raw.starts_with('/')||raw.len()>2048||!raw.is_ascii()||raw.contains('\\')||raw.contains('?')||raw.contains('#')||raw.chars().any(|c|c.is_control()||c.is_whitespace()){return Err(Error::UnsafeHref)}
 let middle=raw.trim_start_matches('/').strip_suffix('/').unwrap_or(raw.trim_start_matches('/'));
 if raw.starts_with("//")||middle.contains("//"){return Err(Error::UnsafeHref)}
 if middle.is_empty(){return Ok(vec![])}
 middle.split('/').map(|s|{
  let b=s.as_bytes();let mut i=0;let mut encoded=String::with_capacity(s.len());
  while i<b.len(){
   if b[i]==b'%' {
    if i+2>=b.len()||!b[i+1].is_ascii_hexdigit()||!b[i+2].is_ascii_hexdigit(){return Err(Error::UnsafeHref)}
    let v=u8::from_str_radix(&s[i+1..i+3],16).map_err(|_|Error::UnsafeHref)?;
    if unreserved(v){encoded.push(v as char)}else{encoded.push('%');encoded.push(b[i+1].to_ascii_uppercase() as char);encoded.push(b[i+2].to_ascii_uppercase() as char)}
    i+=3;
   }else{if !pchar(b[i]){return Err(Error::UnsafeHref)}encoded.push(b[i] as char);i+=1;}
  }
  let x=percent_decode_str(s).decode_utf8().map_err(|_|Error::UnsafeHref)?;
  if x.is_empty()||x=="."||x==".."||x.contains(['/','\\','%'])||x.chars().any(|c|c.is_control()||matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')){return Err(Error::UnsafeHref)} Ok(encoded)
 }).collect()
}
fn rebuild(origin:&Url,p:&[String],trailing_slash:bool)->Result<Url>{
 let mut path=format!("/{}",p.join("/"));if trailing_slash&&!p.is_empty(){path.push('/')}
 // set_path preserves existing percent triplets. Do not feed encoded strings
 // through path_segments_mut().push(), which would escape '%' again.
 let mut u=origin.clone();u.set_path(&path);if u.path()!=path{return Err(Error::UnsafeHref)}Ok(u)
}
fn raw_path(raw:&str)->Result<&str>{
 if raw.len()>4096||!raw.is_ascii()||raw.contains('\\')||raw.chars().any(|c|c.is_control()||c.is_whitespace()){return Err(Error::UnsafeHref)}
 let (_,tail)=raw.split_once("://").ok_or(Error::UnsafeHref)?;tail.find('/').map(|i|&tail[i..]).ok_or(Error::UnsafeHref)
}
/// Native-only pre-confirmation state, constructed from exact user text.
/// No DNS or socket access. An explicit private numeric pin is required for
/// hostname URLs; TLS validation still uses the original hostname.
pub(crate) struct EndpointDraft{url:Url,segments:Vec<String>,address:SocketAddr}
fn private_nas(ip:IpAddr)->bool{match ip{IpAddr::V4(v)=>v.is_private(),IpAddr::V6(v)=>v.segments()[0]&0xfe00==0xfc00}}
fn host_ip(host:&str)->Option<IpAddr>{host.trim_start_matches('[').trim_end_matches(']').parse().ok()}
fn valid_hostname(host:&str)->bool{!host.is_empty()&&host.len()<=253&&host.is_ascii()&&!host.eq_ignore_ascii_case("localhost")&&host.split('.').all(|label|!label.is_empty()&&label.len()<=63&&!label.starts_with('-')&&!label.ends_with('-')&&label.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'))}
fn client_builder()->reqwest::blocking::ClientBuilder{
 // Reuse desktop download-review reqwest rustls provider; no second
 // CryptoProvider or certificate bypass is installed by WebDAV.
 Client::builder().no_proxy().redirect(Policy::none()).referer(false).retry(reqwest::retry::never()).no_gzip().no_brotli().no_deflate().no_zstd().connect_timeout(Duration::from_secs(3)).timeout(Duration::from_secs(12))
}
impl EndpointDraft{
 pub(crate) fn parse_https(raw:&str,address:&str)->Result<Self>{Self::parse_inner(raw,address,false)}
 fn parse_inner(raw:&str,address:&str,test_loopback:bool)->Result<Self>{
  if address.len()>64{return Err(Error::Endpoint)}
  let path=raw_path(raw)?;let parts=segments(path)?;let url=Url::parse(raw).map_err(|_|Error::Endpoint)?;
  if !raw.starts_with("https://")||raw.len()>1024||!path.ends_with('/')||url.scheme()!="https"||!url.username().is_empty()||url.password().is_some()||url.query().is_some()||url.fragment().is_some()||segments(url.path())?!=parts||!url.path().ends_with('/') {return Err(Error::Endpoint)}
  let authority=raw.strip_prefix("https://").ok_or(Error::Endpoint)?.split('/').next().ok_or(Error::Endpoint)?;if authority.contains('@'){return Err(Error::Endpoint)}
  let host=url.host_str().ok_or(Error::Endpoint)?;let literal=host_ip(host);
  let ip=if address.is_empty(){literal.ok_or(Error::Endpoint)?}else{address.parse::<IpAddr>().map_err(|_|Error::Endpoint)?};
  if literal.is_some_and(|lit|lit!=ip)||literal.is_none()&&!valid_hostname(host)||!(private_nas(ip)||test_loopback&&ip==IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)){return Err(Error::Endpoint)}
  let port=url.port_or_known_default().ok_or(Error::Endpoint)?;if port==0{return Err(Error::Endpoint)}
  let canonical=rebuild(&url,&parts,true)?;if canonical.as_str().len()>1024{return Err(Error::Endpoint)}
  Ok(Self{url:canonical,segments:parts,address:SocketAddr::new(ip,port)})
 }
 /// Display only in trusted native dialog. No auth material; exact normalized
 /// HTTPS URL and explicit numeric destination before any network call.
 pub(crate) fn confirmation(&self)->String{format!("Read-only WebDAV at:\n{}\n\nConnect only to: {}\n\nUse system-trusted TLS certificate and the original hostname. No login, stored credentials, DNS discovery, redirects, or remote writes. Continue?",self.url,self.address)}
 /// The native worker must call only after the actual affirmative dialog.
 /// This constructs a client; it performs no HTTP request. No custom root
 /// certificate or insecure verification option is available in production.
 pub(crate) fn authorize_after_native_confirmation(self)->Result<Endpoint>{self.authorize(client_builder())}
 fn authorize(self,mut builder:reqwest::blocking::ClientBuilder)->Result<Endpoint>{
  let host=self.url.host_str().ok_or(Error::Endpoint)?;if host_ip(host).is_none(){builder=builder.resolve_to_addrs(host,&[self.address]);}
  let client=builder.build().map_err(|_|Error::Network)?;
  Ok(Endpoint{url:self.url,segments:self.segments,client,address:self.address})
 }
 #[cfg(test)]fn authorize_fixture_ca(self,pem:&[u8])->Result<Endpoint>{let ca=reqwest::Certificate::from_pem(pem).map_err(|_|Error::Endpoint)?;self.authorize(client_builder().add_root_certificate(ca))}
}
impl Endpoint {
 // Only test-created synthetic loopback HTTP endpoints; no production API.
 #[cfg(test)] fn confirm_loopback(raw:&str)->Result<Self>{let p=segments(raw_path(raw)?)?;let url=Url::parse(raw).map_err(|_|Error::Endpoint)?;
 if url.scheme()!="http"||url.host_str()!=Some("127.0.0.1")||!url.username().is_empty()||url.password().is_some()||url.query().is_some()||url.fragment().is_some()||url.port().is_none()||!raw.ends_with('/') {return Err(Error::Endpoint)}
 let canonical=rebuild(&url,&p,true)?;let client=client_builder().build().map_err(|_|Error::Network)?;let address=SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),canonical.port().ok_or(Error::Endpoint)?);Ok(Self{url:canonical,segments:p,client,address}) }
 fn client(&self)->Result<Client>{
  let transport_ok=self.url.scheme()=="https";
  #[cfg(test)] let transport_ok=transport_ok||self.url.scheme()=="http"&&self.url.host_str()==Some("127.0.0.1");
  if !transport_ok||!self.url.username().is_empty()||self.url.password().is_some()||self.url.query().is_some()||self.url.fragment().is_some()||!self.url.path().ends_with('/')||rebuild(&self.url,&self.segments,true)?!=self.url{return Err(Error::Endpoint)}
  Ok(self.client.clone())
 }
 fn href(&self,raw:&str,collection:bool)->Result<Option<(Url,String)>>{
  let path=if raw.starts_with('/') {raw} else {let p=raw_path(raw)?;let u=Url::parse(raw).map_err(|_|Error::UnsafeHref)?; if u.origin()!=self.url.origin()||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some()||segments(u.path())?!=segments(p)?||u.path().ends_with('/')!=p.ends_with('/'){return Err(Error::UnsafeHref)} p};
  let parts=segments(path)?;if parts==self.segments&&collection&&path.ends_with('/'){return Ok(None)}
  if parts.len()!=self.segments.len()+1||!parts.starts_with(&self.segments)||(!collection&&path.ends_with('/')){return Err(Error::UnsafeHref)}
  let name=percent_decode_str(parts.last().ok_or(Error::UnsafeHref)?).decode_utf8().map_err(|_|Error::UnsafeHref)?.into_owned(); Ok(Some((rebuild(&self.url,&parts,path.ends_with('/'))?,name)))
 }
 pub(crate) fn list(&self)->Result<Vec<Entry>>{
  let mut r=self.client()?.request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(),self.url.clone()).header("Depth","1").header(ACCEPT_ENCODING,"identity").header(CONTENT_TYPE,"application/xml; charset=utf-8").body(BODY).send().map_err(|_|Error::Network)?;
  if r.status().as_u16()!=207||r.url()!=&self.url||r.headers().get_all(CONTENT_ENCODING).iter().any(|v|v.as_bytes()!=b"identity"){return Err(Error::Response)}
  let mime=r.headers().get(CONTENT_TYPE).and_then(|v|v.to_str().ok()).unwrap_or_default().split(';').next().unwrap_or_default().trim();if !matches!(mime,"application/xml"|"text/xml"){return Err(Error::Response)}
  if r.content_length().is_some_and(|n|n>MAX_XML as u64){return Err(Error::Limit)}
  let mut body=Vec::new();r.by_ref().take(MAX_XML as u64+1).read_to_end(&mut body).map_err(|_|Error::Network)?;if body.len()>MAX_XML{return Err(Error::Limit)}
  self.parse(&body)
 }
 fn parse(&self,bytes:&[u8])->Result<Vec<Entry>>{
  if bytes.len()>MAX_XML{return Err(Error::Limit)}let text=std::str::from_utf8(bytes).map_err(|_|Error::Xml)?;
  if text.contains("<!DOCTYPE"){return Err(Error::Xml)}
  let document=Document::parse_with_options(text,ParsingOptions{allow_dtd:false,nodes_limit:40000,entity_resolver:None}).map_err(|_|Error::Xml)?;
  let root=document.root_element();if !is(root,"multistatus"){return Err(Error::Xml)}
  let mut entries=vec![];let mut names=HashSet::new();let mut self_seen=false; let mut count=0;
  for response in root.children().filter(|n|is(*n,"response")){
   count+=1;if count>MAX_ENTRIES+1{return Err(Error::Limit)}
   let href=one(response,"href")?.ok_or(Error::Xml)?;let href=flat(href)?;
   if one(response,"status")?.is_some(){return Err(Error::Response)}
   let(mut kind,mut length,mut etag)=(None,None,None);
   for ps in response.children().filter(|n|is(*n,"propstat")){
    let status=flat(one(ps,"status")?.ok_or(Error::Xml)?)?; if status_code(status)?!=200{continue}
    let prop=one(ps,"prop")?.ok_or(Error::Xml)?;
    if let Some(rt)=one(prop,"resourcetype")?{if kind.is_some(){return Err(Error::Xml)};if rt.children().any(|n|n.is_text()&&!n.text().unwrap_or_default().trim().is_empty()){return Err(Error::Xml)}let mut c=rt.children().filter(|n|n.is_element());kind=Some(match c.next(){None=>false,Some(x) if is(x,"collection")&&c.next().is_none()&&!x.children().any(|n|n.is_element()||n.is_text()&&!n.text().unwrap_or_default().trim().is_empty())=>true,_=>return Err(Error::Xml)});}
    if let Some(v)=one(prop,"getcontentlength")?{if length.is_some(){return Err(Error::Xml)} let digits=flat(v)?;if digits.is_empty()||digits.len()>20||!digits.bytes().all(|b|b.is_ascii_digit()){return Err(Error::Xml)}length=Some(digits.parse::<u64>().map_err(|_|Error::Xml)?);}
    if let Some(v)=one(prop,"getetag")?{if etag.is_some(){return Err(Error::Xml)} etag=Some(flat(v)?.to_owned());}
   }
   let collection=kind.ok_or(Error::Xml)?;
   if let Some((url,name))=self.href(href,collection)?{
    if !names.insert(name.clone()) {return Err(Error::Xml)} entries.push(Entry{url,name,collection,length,etag});
   }else{if self_seen{return Err(Error::Xml)} self_seen=true;}
  }
  if !self_seen{return Err(Error::Xml)} Ok(entries)
 }
 /// Caller must explicitly select an opaque listing entry. Only the matching
 /// origin and immediate child are accepted, with strong ETag and size.
 fn open_selected(&self,entry:&Entry)->Result<reqwest::blocking::Response>{
  if entry.collection{return Err(Error::NotFile)} let length=entry.length.ok_or(Error::Changed)?;if length>64*1024*1024*1024{return Err(Error::Limit)}
  let tag=entry.etag.as_ref().filter(|s|strong_etag(s)).ok_or(Error::Changed)?;
  let (canonical,name)=self.href(entry.url.as_str(),false)?.ok_or(Error::UnsafeHref)?; if canonical!=entry.url||entry.name!=name{return Err(Error::UnsafeHref)}
  let response=self.client()?.get(entry.url.clone()).header(ACCEPT_ENCODING,"identity").header(IF_MATCH,tag).send().map_err(|_|Error::Network)?;
  if response.status()!=reqwest::StatusCode::OK||response.url()!=&entry.url||response.headers().get_all(ETAG).iter().count()!=1||response.headers().get(ETAG).and_then(|v|v.to_str().ok())!=Some(tag){return Err(Error::Changed)}
  Ok(response)
 }
 #[cfg(all(test,target_os="linux"))]pub(crate) fn save_selected(&self,entry:&Entry,selected_path:&Path,registry:&Arc<JobRegistry>)->Result<download::Receipt>{ self.save_with_registered(entry,selected_path,registry,|_|{}) }
 #[cfg(all(test,target_os="linux"))]fn save_with_registered(&self,entry:&Entry,selected_path:&Path,registry:&Arc<JobRegistry>,registered:impl FnOnce(&str))->Result<download::Receipt>{
   // Only private synthetic fixtures call this method. Native UI must bind
   // endpoint, entry and picker path via explicit one-shot owner capability.
   let target=download::linux_target::LinuxTarget::from_native_selection(selected_path).map_err(Error::Transfer)?;
   let resource=Resource::local(selected_path,Access::Write).map_err(|_|Error::Conflict)?;
   let job=registry.register(vec![resource],entry.length).map_err(|_|Error::Conflict)?;
   let lease=match registry.try_start(&job.id){Ok(v)=>v,Err(_)=>{let _=registry.cancel(&job.id);let _=registry.forget_terminal(&job.id);return Err(Error::Conflict)}};
   registered(&job.id);
   struct Job<'a>(&'a jobs::JobLease);
   impl Control for Job<'_>{fn cancelled(&self)->bool{self.0.token().is_cancelled()}fn progress(&self,p:download::Progress)->std::result::Result<(),DownloadError>{self.0.checkpoint(p.bytes).map_err(|_|DownloadError::Cancelled)?;if p.stage==download::Stage::Verifying{self.0.begin_verification().map_err(|_|DownloadError::Cancelled)?;}Ok(())}fn begin_commit(&self)->std::result::Result<(),DownloadError>{self.0.begin_commit().map(|_|()).map_err(|_|DownloadError::CommitDenied)}}
   let result=(||{if lease.token().is_cancelled(){return Err(Error::Transfer(DownloadError::Cancelled))}let response=self.open_selected(entry)?;download::receive_response(response,&entry.url,entry.length,&target,&Job(&lease)).map_err(Error::Transfer)})();
   if result.is_ok(){let _=lease.finish_success();}else if lease.token().is_cancelled(){let _=lease.finish_cancelled();}else{let _=lease.finish_failed();}let _=registry.forget_terminal(&job.id);result
 }
}
// One memory-only owner session, bounded by the existing XML entry cap.
// This is an isolated native adapter, not an IPC permission boundary. Actual
// Tauri native dialogs and the shared AppState registry are integration gates.
#[derive(Serialize)]#[serde(rename_all="camelCase")]
pub(crate) struct ListingRow{pub id:String,pub name:String,pub collection:bool,pub length:Option<u64>}
#[derive(Serialize)]#[serde(rename_all="camelCase")]
pub(crate) struct Listing{pub id:String,pub entries:Vec<ListingRow>}
struct ListingState{owner:String,id:String,endpoint:Endpoint,entries:BTreeMap<String,Entry>,created:Instant}
#[derive(Default)]pub(crate) struct ReviewSession{active:Option<ListingState>}
fn capability()->Result<String>{let mut b=[0u8;16];getrandom::fill(&mut b).map_err(|_|Error::Conflict)?;Ok(b.iter().map(|n|format!("{n:02x}")).collect())}
impl ReviewSession{
 // Only an already native-confirmed Endpoint can list. No ambient refresh.
 pub(crate) fn list_confirmed(&mut self,owner:&str,endpoint:Endpoint)->Result<Listing>{
  if owner!="main"{return Err(Error::Conflict)}self.active=None;
  let entries=endpoint.list()?;let id=capability()?;let mut private=BTreeMap::new();let mut public=Vec::new();
  for entry in entries{let cap=capability()?;if private.contains_key(&cap){return Err(Error::Conflict)}public.push(ListingRow{id:cap.clone(),name:entry.name.clone(),collection:entry.collection,length:entry.length.filter(|n|*n<=64*1024*1024*1024)});private.insert(cap,entry);}
  self.active=Some(ListingState{owner:owner.to_owned(),id:id.clone(),endpoint,entries:private,created:Instant::now()});Ok(Listing{id,entries:public})
 }
 pub(crate) fn close(&mut self,owner:&str,id:&str)->Result<()>{
  if self.active.as_ref().is_some_and(|s|s.owner==owner&&s.id==id){self.active=None;Ok(())}else{Err(Error::Conflict)}
 }
 /// Consume exactly one opaque listing entry. No raw pathname is accepted.
 /// Native save picker and explicit second source+target confirmation follow.
 pub(crate) fn select(&mut self,owner:&str,session:&str,id:&str)->Result<SelectedFile>{
  let s=self.active.as_mut().filter(|s|s.owner==owner&&s.id==session&&s.created.elapsed()<=Duration::from_secs(300)).ok_or(Error::Conflict)?;
  let entry=s.entries.get(id).ok_or(Error::Conflict)?;
  if entry.collection{return Err(Error::NotFile)}
  if entry.length.is_none()||entry.etag.as_ref().is_none_or(|tag|!strong_etag(tag)){return Err(Error::Changed)}
  if entry.length.is_some_and(|n|n>64*1024*1024*1024){return Err(Error::Limit)}
  let entry=s.entries.remove(id).ok_or(Error::Conflict)?;Ok(SelectedFile{endpoint:s.endpoint.clone(),entry,created:s.created})
 }
}
/// Noncloneable selected file; no request is dispatched during selection.
pub(crate) struct SelectedFile{endpoint:Endpoint,entry:Entry,created:Instant}
impl SelectedFile{
 pub(crate) fn confirmation_source(&self)->&str{self.entry.url.as_str()}
 pub(crate) fn confirmation_address(&self)->SocketAddr{self.endpoint.address}
 pub(crate) fn size(&self)->Option<u64>{self.entry.length}
 /// Consumed only inside the confirmed shared native download job worker.
 /// No raw destination or new registry allocation here. The exact sealed
 /// target and lease/control are inherited from the ordinary download queue.
 pub(crate) fn transfer(self,target:&download::linux_target::LinuxTarget,c:&impl Control)->std::result::Result<download::Receipt,DownloadError>{
  use download::AuthorizedTarget;
  if c.cancelled(){return Err(DownloadError::Cancelled)}
  if self.created.elapsed()>Duration::from_secs(300){return Err(DownloadError::InvalidUrl)}
  target.ensure_current()?;
  let response=self.endpoint.open_selected(&self.entry).map_err(|e|if c.cancelled(){DownloadError::Cancelled}else{match e{Error::Network=>DownloadError::Network,Error::Limit=>DownloadError::TooLarge,Error::Transfer(error)=>error,_=>DownloadError::UnsupportedResponse}})?;
  download::receive_response(response,&self.entry.url,self.entry.length,target,c)
 }
 /// Called exclusively by native blocking worker following destination picker
 /// and affirmative exact source+target confirmation. The caller must pass
 /// the application's actual shared registry, not a fresh private one.
 #[cfg(all(test,target_os="linux"))]pub(crate) fn save_after_native_confirmation(self,target:&Path,registry:&Arc<JobRegistry>)->Result<download::Receipt>{if self.created.elapsed()>Duration::from_secs(300){return Err(Error::Conflict)}self.endpoint.save_with_registered(&self.entry,target,registry,|_|{})}
}
fn status_code(s:&str)->Result<u16>{
 let rest=s.strip_prefix("HTTP/1.1 ").or_else(||s.strip_prefix("HTTP/1.0 ")).ok_or(Error::Xml)?;
 let (code,reason)=rest.split_once(' ').unwrap_or((rest,""));
 if code.len()!=3||!code.bytes().all(|b|b.is_ascii_digit())||reason.chars().any(|c|c.is_control()){return Err(Error::Xml)}
 let code=code.parse::<u16>().map_err(|_|Error::Xml)?;if !(200..=599).contains(&code){return Err(Error::Xml)}Ok(code)
}
fn strong_etag(s:&str)->bool{s.len()>=2&&s.len()<=256&&s.starts_with('"')&&s.ends_with('"')&&s[1..s.len()-1].bytes().all(|b|b==0x21||(0x23..=0x7e).contains(&b))}
fn is(n:Node<'_, '_>,name:&str)->bool{n.is_element()&&n.tag_name().namespace()==Some(DAV)&&n.tag_name().name()==name}
fn one<'a,'b>(n:Node<'a,'b>,name:&str)->Result<Option<Node<'a,'b>>>{let mut iter=n.children().filter(|x|is(*x,name));let v=iter.next();if iter.next().is_some(){Err(Error::Xml)}else{Ok(v)}}
fn flat<'a,'b>(n:Node<'a,'b>)->Result<&'a str>{let mut children=n.children();let first=children.next().ok_or(Error::Xml)?;if !first.is_text()||children.next().is_some(){return Err(Error::Xml)} Ok(first.text().ok_or(Error::Xml)?.trim())}
#[cfg(test)]mod tests{
 use super::*;use std::{net::{TcpListener,TcpStream},io::Write,thread,fs};
 fn endpoint(port:u16)->Endpoint{Endpoint::confirm_loopback(&format!("http://127.0.0.1:{port}/dav/")).unwrap()}
 fn xml(href:&str)->String{format!(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/dav/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:response><d:href>{href}</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>5</d:getcontentlength><d:getetag>"v1"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#)}
 fn request(mut s:&TcpStream)->String{let mut b=vec![];let mut c=[0;1024];loop{let n=s.read(&mut c).unwrap();if n==0{break}b.extend_from_slice(&c[..n]);if let Some(i)=b.windows(4).position(|x|x==b"\r\n\r\n"){let h=String::from_utf8_lossy(&b[..i]);let len=h.lines().filter_map(|l|l.split_once(':')).find(|(k,_)|k.eq_ignore_ascii_case("content-length")).map(|(_,v)|v.trim().parse::<usize>().unwrap()).unwrap_or(0);if b.len()>=i+4+len{break}}}String::from_utf8(b).unwrap()}
 fn respond(mut stream:TcpStream,status:&str,headers:&str,body:&[u8]){write!(stream,"HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n",body.len()).unwrap();stream.write_all(body).unwrap();}
 #[test]fn real_propfind_and_selected_get(){let listener=TcpListener::bind("127.0.0.1:0").unwrap();let e=endpoint(listener.local_addr().unwrap().port());let handle=thread::spawn(move||{let (s,_)=listener.accept().unwrap();let r=request(&s);assert!(r.starts_with("PROPFIND /dav/ HTTP/1.1"));assert!(r.to_ascii_lowercase().contains("depth: 1"));assert!(!r.to_ascii_lowercase().contains("authorization:"));respond(s,"207 Multi-Status","Content-Type: application/xml\r\n",xml("/dav/a%20b.txt").as_bytes());let (s,_)=listener.accept().unwrap();let r=request(&s);assert!(r.starts_with("GET /dav/a%20b.txt HTTP/1.1"));assert!(r.to_ascii_lowercase().contains("if-match: \"v1\""));respond(s,"200 OK","ETag: \"v1\"\r\n",b"hello");});let entries=e.list().unwrap();assert_eq!(entries[0].name(),"a b.txt");assert_eq!(entries[0].length(),Some(5));let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("approved.txt");let registry=Arc::new(JobRegistry::default());let receipt=e.save_selected(&entries[0],&path,&registry).unwrap();assert_eq!(receipt.bytes,5);assert_eq!(fs::read(path).unwrap(),b"hello");handle.join().unwrap();}
 #[test]fn rejects_xml_and_href_escape(){let e=endpoint(12345);for href in ["/dav/%2e%2e/x","/dav/%2Fetc","/dav/a%5cb","/dav/a%252fb","/dav/a/b","/other/x","//evil/x","http://example.test/dav/x","/dav/a?x","/dav/%00x","/dav/a%z"] {assert!(e.parse(xml(href).as_bytes()).is_err(),"{href}");}let doc=xml("/dav/x").replace("<?xml version=\"1.0\"?>","<!DOCTYPE x [<!ENTITY x SYSTEM 'file:///etc/passwd'>]>");assert_eq!(e.parse(doc.as_bytes()).err(),Some(Error::Xml));assert!(e.parse(xml("/dav/x").replace("DAV:","urn:spoof").as_bytes()).is_err());assert!(Endpoint::confirm_loopback("http://example.com/dav/").is_err());assert!(Endpoint::confirm_loopback("http://127.0.0.1:1000/dav/../").is_err());assert!(e.parse(&vec![b'x';MAX_XML+1]).is_err());}
 #[test]fn rejects_duplicate_and_non200_props(){let e=endpoint(12345);let source=xml("/dav/x");let i=source.find("<d:response><d:href>/dav/x").unwrap();let suffix=&source[i..source.rfind("</d:multistatus>").unwrap()];let dup=source.replace("</d:multistatus>",&format!("{suffix}</d:multistatus>"));assert!(e.parse(dup.as_bytes()).is_err());let bad=source.replace("200 OK","404 Not Found");assert!(e.parse(bad.as_bytes()).is_err());}
 #[test]fn changed_etag_and_length_leave_no_file(){for (tag,data) in [("\"v2\"", &b"hello"[..]),("\"v1\"",&b"hell"[..])]{let listener=TcpListener::bind("127.0.0.1:0").unwrap();let e=endpoint(listener.local_addr().unwrap().port());let h=thread::spawn(move||{let(s,_)=listener.accept().unwrap();assert!(request(&s).starts_with("GET "));respond(s,"200 OK",&format!("ETag: {tag}\r\n"),data);});let item=e.parse(xml("/dav/x").as_bytes()).unwrap().remove(0);let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("approved.txt");assert!(e.save_selected(&item,&path,&Arc::new(JobRegistry::default())).is_err());assert!(!path.exists());h.join().unwrap();}}
 #[test]fn real_cancelled_transfer_keeps_original_namespace_clean(){let listener=TcpListener::bind("127.0.0.1:0").unwrap();let e=endpoint(listener.local_addr().unwrap().port());let registry=Arc::new(JobRegistry::default());let reg=registry.clone();let (id_tx,id_rx)=std::sync::mpsc::channel::<String>();let (started_tx,started_rx)=std::sync::mpsc::channel();let (resume_tx,resume_rx)=std::sync::mpsc::channel();let server=thread::spawn(move||{let (mut s,_)=listener.accept().unwrap();assert!(request(&s).starts_with("GET "));s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nETag: \"v1\"\r\nConnection: close\r\n\r\nhe").unwrap();s.flush().unwrap();started_tx.send(()).unwrap();resume_rx.recv_timeout(Duration::from_secs(3)).unwrap();let _=s.write_all(b"llo");});let item=e.parse(xml("/dav/x").as_bytes()).unwrap().remove(0);let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("approved.txt");let p=path.clone();let worker=thread::spawn(move||e.save_with_registered(&item,&p,&reg,|id|id_tx.send(id.to_owned()).unwrap()));let id=id_rx.recv_timeout(Duration::from_secs(3)).unwrap();started_rx.recv_timeout(Duration::from_secs(3)).unwrap();registry.cancel(&id).unwrap();resume_tx.send(()).unwrap();assert!(worker.join().unwrap().is_err());server.join().unwrap();assert!(!path.exists());assert_eq!(fs::read_dir(dir.path()).unwrap().count(),0);}
 #[test]fn shared_registry_conflict_blocks_network(){let e=endpoint(1);let item=e.parse(xml("/dav/x").as_bytes()).unwrap().remove(0);let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("approved.txt");let registry=Arc::new(JobRegistry::default());let job=registry.register(vec![Resource::local(&path,Access::Write).unwrap()],None).unwrap();let lease=registry.try_start(&job.id).unwrap();assert_eq!(e.save_selected(&item,&path,&registry).err(),Some(Error::Conflict));assert!(!path.exists());lease.finish_failed().unwrap();}
 #[test]fn propfind_redirect_is_not_followed(){let l=TcpListener::bind("127.0.0.1:0").unwrap();let trapped=TcpListener::bind("127.0.0.1:0").unwrap();trapped.set_nonblocking(true).unwrap();let e=endpoint(l.local_addr().unwrap().port());let redirect=trapped.local_addr().unwrap();let h=thread::spawn(move||{let(s,_)=l.accept().unwrap();assert!(request(&s).starts_with("PROPFIND "));respond(s,"302 Found",&format!("Location: http://{redirect}/other/\r\n"),b"");});assert_eq!(e.list().err(),Some(Error::Response));h.join().unwrap();assert_eq!(trapped.accept().err().unwrap().kind(),std::io::ErrorKind::WouldBlock);}
 #[test]fn propfind_size_limit_over_socket(){let l=TcpListener::bind("127.0.0.1:0").unwrap();let e=endpoint(l.local_addr().unwrap().port());let h=thread::spawn(move||{let(mut s,_)=l.accept().unwrap();let _=request(&s);write!(s,"HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",MAX_XML+1).unwrap();});assert_eq!(e.list().err(),Some(Error::Limit));h.join().unwrap();}
 #[test]fn occupied_destination_preserved_without_network(){let e=endpoint(1);let item=e.parse(xml("/dav/x").as_bytes()).unwrap().remove(0);let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("approved.txt");fs::write(&path,b"old").unwrap();assert_eq!(e.save_selected(&item,&path,&Arc::new(JobRegistry::default())).err(),Some(Error::Transfer(DownloadError::ExistingDestination)));assert_eq!(fs::read(path).unwrap(),b"old");}
 #[test]fn independent_reserved_percent_encoding_must_preserve_selected_resource(){
  let listener=TcpListener::bind("127.0.0.1:0").unwrap();let e=endpoint(listener.local_addr().unwrap().port());
  let (tx,rx)=std::sync::mpsc::channel();let server=thread::spawn(move||{let(s,_)=listener.accept().unwrap();let line=request(&s).lines().next().unwrap().to_owned();let data=if line=="GET /dav/a%3Bb HTTP/1.1"{&b"right"[..]}else{&b"wrong"[..]};tx.send(line).unwrap();respond(s,"200 OK","ETag: \"v1\"\r\n",data)});
  let item=e.parse(xml("/dav/a%3Bb").as_bytes()).unwrap().remove(0);let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("approved.txt");
  let result=e.save_selected(&item,&path,&Arc::new(JobRegistry::default()));server.join().unwrap();let line=rx.recv().unwrap();
  assert_eq!(line,"GET /dav/a%3Bb HTTP/1.1","selected encoded reserved URI rewritten; saved {:?}, status {:?}",fs::read(&path),result);
  assert_eq!(fs::read(path).unwrap(),b"right");
 }
 #[test]fn independent_malformed_status_and_length_not_success(){
  let e=endpoint(12345);let source=xml("/dav/a");
  for invalid in ["INVALID 200 OK","HTTP/1.1 20 OK","HTTP/1.1 2000 OK","HTTP/1.1  200 OK","HTTP/1.1 100 Continue","HTTP/1.1 200 O\nK"] {assert!(e.parse(source.replace("HTTP/1.1 200 OK",invalid).as_bytes()).is_err(),"invalid status line treated as success: {invalid}");}
  for invalid in ["+5","-1","18446744073709551616","5.0"] {assert!(e.parse(source.replace("<d:getcontentlength>5</d:getcontentlength>",&format!("<d:getcontentlength>{invalid}</d:getcontentlength>")).as_bytes()).is_err());}
 }
 #[test]fn independent_weak_missing_and_duplicate_etags_never_publish(){
  let e=endpoint(1);let source=xml("/dav/a");let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("approved.txt");let registry=Arc::new(JobRegistry::default());
  for body in [source.replace("\"v1\"","W/\"v1\""),source.replace("<d:getetag>\"v1\"</d:getetag>",""),source.replace("<d:getcontentlength>5</d:getcontentlength>","")]{let item=e.parse(body.as_bytes()).unwrap().remove(0);assert_eq!(e.save_selected(&item,&path,&registry).err(),Some(Error::Changed));assert!(!path.exists());}
  let listener=TcpListener::bind("127.0.0.1:0").unwrap();let e=endpoint(listener.local_addr().unwrap().port());let handle=thread::spawn(move||{let(s,_)=listener.accept().unwrap();assert!(request(&s).starts_with("GET "));respond(s,"200 OK","ETag: \"v1\"\r\nETag: \"v1\"\r\n",b"hello");});
  let item=e.parse(source.as_bytes()).unwrap().remove(0);assert_eq!(e.save_selected(&item,&path,&registry).err(),Some(Error::Changed));assert!(!path.exists());handle.join().unwrap();
 }

 #[test]fn independent_uri_scope_and_reserved_aliases(){
  let e=endpoint(12345);
  for (raw,want,display) in [("/dav/a%3bb","/dav/a%3Bb","a;b"),("/dav/a;b","/dav/a;b","a;b"),("/dav/%61%20b","/dav/a%20b","a b"),("/dav/%C3%85","/dav/%C3%85","Å"),("/dav/a%3fb","/dav/a%3Fb","a?b"),("/dav/a%23b","/dav/a%23b","a#b"),("/dav/a%2bb","/dav/a%2Bb","a+b"),("/dav/a+b","/dav/a+b","a+b"),("/dav/a%3Ab","/dav/a%3Ab","a:b")]{
   let (url,name)=e.href(raw,false).unwrap().unwrap();assert_eq!(url.path(),want);assert_eq!(name,display);
   let absolute=format!("http://127.0.0.1:12345{raw}");assert_eq!(e.href(&absolute,false).unwrap().unwrap().0,url);
  }
  let scoped=Endpoint::confirm_loopback("http://127.0.0.1:12345/dav%3b/").unwrap();assert_eq!(scoped.url.path(),"/dav%3B/");
  assert!(scoped.href("/dav;/file",false).is_err());assert!(scoped.href("/dav%3B/file",false).is_ok());
  assert!(e.href("http://127.0.0.1:12345\\bad/dav/file",false).is_err());
  for raw in ["/dav/%2e%2e","/dav/%2fxxx","/dav/a%5Cb","/dav/a%252fb","/dav/%00x","/dav/%FF","/dav/raw å","/dav/raw|pipe"]{assert!(e.href(raw,false).is_err(),"{raw}")}
  let source=xml("/dav/a%3Bb");let i=source.find("<d:response><d:href>/dav/a%3Bb").unwrap();let suffix=source[i..source.rfind("</d:multistatus>").unwrap()].replace("a%3Bb","a;b");
  assert!(e.parse(source.replace("</d:multistatus>",&format!("{suffix}</d:multistatus>")).as_bytes()).is_err(),"display alias must not become ambiguous UI selection");
 }

 #[test]fn private_https_draft_requires_exact_manual_pin_and_no_credentials(){
  let input=EndpointDraft::parse_https("https://nas.example.test:8443/dav%3b/","192.168.9.4").unwrap();
  assert!(input.confirmation().contains("https://nas.example.test:8443/dav%3B/"));assert!(input.confirmation().contains("192.168.9.4:8443"));
  assert!(EndpointDraft::parse_https("https://10.2.3.4/dav/","").is_ok());assert!(EndpointDraft::parse_https("https://[fd00::1]/dav/","").is_ok());
  for (url,ip) in [("http://nas.example.test/dav/","192.168.1.1"),("https://nas.example.test/dav/",""),("https://nas.example.test/dav/","8.8.8.8"),("https://127.0.0.1/dav/",""),("https://169.254.169.254/dav/",""),("https://[::1]/dav/",""),("https://192.168.1.2/dav/","192.168.1.3"),("https://user:secret@nas.example.test/dav/","192.168.1.2"),("https://@nas.example.test/dav/","192.168.1.2"),("https://nas.example.test/dav/?token=x","192.168.1.2"),("https://nas.example.test/dav/../","192.168.1.2")]{assert!(EndpointDraft::parse_https(url,ip).is_err(),"{url}");}
 }
 #[test]fn draft_and_confirmed_client_do_not_connect_until_explicit_list(){let l=TcpListener::bind("127.0.0.1:0").unwrap();l.set_nonblocking(true).unwrap();let url=format!("https://nas.fixture.invalid:{}/dav/",l.local_addr().unwrap().port());let draft=EndpointDraft::parse_inner(&url,"127.0.0.1",true).unwrap();assert_eq!(l.accept().err().unwrap().kind(),std::io::ErrorKind::WouldBlock);let _e=draft.authorize_after_native_confirmation().unwrap();assert_eq!(l.accept().err().unwrap().kind(),std::io::ErrorKind::WouldBlock);}
 /// Real local test CA / server certificate; never available to production API.
 fn certificate_fixture()->(tempfile::TempDir,std::path::PathBuf,std::path::PathBuf,std::path::PathBuf){
  use std::process::Command;let dir=tempfile::tempdir().unwrap();let root=dir.path().join("root.pem");let root_key=dir.path().join("root.key");let key=dir.path().join("server.key");let csr=dir.path().join("server.csr");let crt=dir.path().join("server.pem");let ext=dir.path().join("ext.cnf");
  let run=|args:&[&str]|{let result=Command::new("openssl").args(args).output().unwrap();assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));};let text=|p:&std::path::PathBuf|p.to_str().unwrap().to_owned();
  run(&["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=WebDAV fixture CA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",&text(&root_key),"-out",&text(&root)]);
  run(&["req","-newkey","rsa:2048","-nodes","-subj","/CN=nas.fixture.invalid","-keyout",&text(&key),"-out",&text(&csr)]);
  fs::write(&ext,b"basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:nas.fixture.invalid\n").unwrap();
  run(&["x509","-req","-in",&text(&csr),"-CA",&text(&root),"-CAkey",&text(&root_key),"-CAcreateserial","-days","1","-extfile",&text(&ext),"-out",&text(&crt)]);(dir,root,crt,key)
 }
 fn tls_server(cert:&Path,key:&Path,mode:&str)->(std::process::Child,u16){
  use std::{process::{Command,Stdio},io::{BufRead,BufReader}};
  let script=r#"import ssl,socket,sys
ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(sys.argv[1],sys.argv[2])
s=socket.socket();s.bind(('127.0.0.1',0));s.listen(4);s.settimeout(8);print(s.getsockname()[1],flush=True)
mode=sys.argv[3]
def request(conn):
 b=b''
 while b'\r\n\r\n' not in b:
  x=conn.recv(1024)
  if not x: raise RuntimeError('missing request')
  b+=x
  if len(b)>8192: raise RuntimeError('large headers')
 header,body=b.split(b'\r\n\r\n',1)
 lines=header.split(b'\r\n');headers=dict((x.split(b':',1)[0].lower(),x.split(b':',1)[1].strip()) for x in lines[1:]);n=int(headers.get(b'content-length',b'0'))
 while len(body)<n: body+=conn.recv(1024)
 assert b'authorization' not in headers and b'cookie' not in headers
 assert headers[b'host'].startswith(b'nas.fixture.invalid:')
 return lines[0],headers
def response(c,status,headers,body):
 c.sendall(b'HTTP/1.1 '+status+b'\r\nContent-Length: '+str(len(body)).encode()+b'\r\nConnection: close\r\n'+headers+b'\r\n'+body)
if mode!='good':
 conn,_=s.accept();conn.settimeout(5)
 try:
  with ctx.wrap_socket(conn,server_side=True) as tls:
   assert not tls.recv(1024), 'unexpected authenticated HTTP'
 except ssl.SSLError: pass
 else: raise RuntimeError('unexpected TLS acceptance')
else:
 for i in range(2):
  conn,_=s.accept();conn.settimeout(5)
  with ctx.wrap_socket(conn,server_side=True) as tls:
   line,headers=request(tls)
   if i==0:
    assert line==b'PROPFIND /dav/ HTTP/1.1' and headers[b'depth']==b'1'
    body=b'<d:multistatus xmlns:d="DAV:"><d:response><d:href>/dav/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:response><d:href>/dav/a%3Bb</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>5</d:getcontentlength><d:getetag>"v1"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>'
    response(tls,b'207 Multi-Status',b'Content-Type: application/xml\r\n',body)
   else:
    assert line==b'GET /dav/a%3Bb HTTP/1.1' and headers[b'if-match']==b'"v1"'
    response(tls,b'200 OK',b'ETag: "v1"\r\n',b'right')
"#;
  let mut child=Command::new("python3").args(["-u","-c",script]).arg(cert).arg(key).arg(mode).stdout(Stdio::piped()).spawn().unwrap();let mut port=String::new();BufReader::new(child.stdout.take().unwrap()).read_line(&mut port).unwrap();let port=port.trim().parse().unwrap();(child,port)
 }
 #[test]fn actual_https_pinned_hostname_listing_owner_selected_file_shared_gate(){
  let (_fixture,root,crt,key)=certificate_fixture();let(mut server,port)=tls_server(&crt,&key,"good");let draft=EndpointDraft::parse_inner(&format!("https://nas.fixture.invalid:{port}/dav/"),"127.0.0.1",true).unwrap();
  let endpoint=draft.authorize_fixture_ca(&fs::read(root).unwrap()).unwrap();let mut session=ReviewSession::default();assert!(session.list_confirmed("other",endpoint.clone()).is_err());let listed=session.list_confirmed("main",endpoint).unwrap();assert_eq!(listed.entries.len(),1);assert_eq!(listed.entries[0].name,"a;b");assert_eq!(listed.id.len(),32);assert_eq!(listed.entries[0].id.len(),32);let id=&listed.entries[0].id;
  assert!(session.select("other",&listed.id,id).is_err());assert!(session.select("main","old",id).is_err());assert!(session.select("main",&listed.id,"fake").is_err());let selected=session.select("main",&listed.id,id).unwrap();assert!(selected.confirmation_source().ends_with("/dav/a%3Bb"));assert_eq!(selected.size(),Some(5));assert_eq!(selected.confirmation_address().port(),port);assert!(session.select("main",&listed.id,id).is_err());
  let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("native-chosen.txt");let registry=Arc::new(JobRegistry::default());let receipt=selected.save_after_native_confirmation(&path,&registry).unwrap();assert_eq!(receipt.bytes,5);assert_eq!(fs::read(path).unwrap(),b"right");assert!(server.wait().unwrap().success());session.close("main",&listed.id).unwrap();
 }
 #[test]fn actual_https_untrusted_ca_and_wrong_hostname_never_list(){
  let (_fixture,root,crt,key)=certificate_fixture();let pem=fs::read(root).unwrap();
  let(mut server,port)=tls_server(&crt,&key,"reject");let endpoint=EndpointDraft::parse_inner(&format!("https://nas.fixture.invalid:{port}/dav/"),"127.0.0.1",true).unwrap().authorize_after_native_confirmation().unwrap();assert_eq!(endpoint.list().err(),Some(Error::Network));assert!(server.wait().unwrap().success());
  let(mut server,port)=tls_server(&crt,&key,"reject");let endpoint=EndpointDraft::parse_inner(&format!("https://wrong.fixture.invalid:{port}/dav/"),"127.0.0.1",true).unwrap().authorize_fixture_ca(&pem).unwrap();assert_eq!(endpoint.list().err(),Some(Error::Network));assert!(server.wait().unwrap().success());
 }

 #[test]fn actual_https_shared_dispatcher_queue_requires_start_and_legacy_gate(){
  let (_fixture,root,crt,key)=certificate_fixture();let(mut server,port)=tls_server(&crt,&key,"good");let endpoint=EndpointDraft::parse_inner(&format!("https://nas.fixture.invalid:{port}/dav/"),"127.0.0.1",true).unwrap().authorize_fixture_ca(&fs::read(root).unwrap()).unwrap();
  let mut session=ReviewSession::default();let listed=session.list_confirmed("main",endpoint).unwrap();let selected=session.select("main",&listed.id,&listed.entries[0].id).unwrap();let dir=tempfile::tempdir_in("/dev/shm").unwrap();let path=dir.path().join("approved.txt");let dispatch=crate::jobs_dispatch::JobDispatch::default();let selection=dispatch.begin_selection("main").unwrap();let target=download::linux_target::LinuxTarget::from_native_selection(&path).unwrap();let prepared=dispatch.prepare_selected_webdav(&selection,selected,target).unwrap();assert!(dispatch.list_downloads("main").unwrap().is_empty());let job=dispatch.confirm_selected_download(&selection,prepared).unwrap();drop(selection);assert_eq!(job.total,Some(5));assert!(!path.exists());assert!(dispatch.run_download("other",&job.id).is_err());let legacy=dispatch.reserve_legacy().unwrap();assert!(matches!(dispatch.run_download("main",&job.id),Err(crate::jobs_dispatch::DownloadDispatchError::Registry(jobs::JobError::Busy))));assert!(!path.exists());drop(legacy);let receipt=dispatch.run_download("main",&job.id).unwrap();assert_eq!(receipt.bytes,5);assert_eq!(fs::read(path).unwrap(),b"right");assert_eq!(dispatch.snapshot_download("main",&job.id).unwrap().phase,jobs::Phase::Done);assert!(dispatch.run_download("main",&job.id).is_err());dispatch.forget_download("main",&job.id).unwrap();assert!(dispatch.list_downloads("main").unwrap().is_empty());assert!(server.wait().unwrap().success());
 }

}
