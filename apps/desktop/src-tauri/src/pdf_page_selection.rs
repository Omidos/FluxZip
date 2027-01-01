//! Reuse FluxProtect's descriptor-pinned local source/output primitives and
//! shared job lease. User paths originate only from native picker.
use crate::fluxprotect::{PinnedFile,Output,Control};
use fluxzip_core::{ArchiveError,CancelToken,Result};
use std::path::{Path,PathBuf};
#[path="../../pdf-worker/src/protocol.rs"]
mod protocol;
#[allow(unexpected_cfgs)]
#[path="../../pdf-worker/src/supervisor.rs"]
mod supervisor;
use supervisor::{TrustedWorker,Cancellation};
impl Cancellation for CancelToken{fn cancelled(&self)->bool{self.is_cancelled()}}
const IMAGE:&[u8]=include_bytes!("../binaries/fluxpdf-worker-embedded-x86_64-unknown-linux-gnu");
const DIGEST:&str=include_str!("../binaries/fluxpdf-worker-embedded-x86_64-unknown-linux-gnu.sha256");
fn unsupported()->ArchiveError{ArchiveError::InvalidInput("PDF input or worker is unsupported by this limited Linux preview".into())}
fn check(token:&CancelToken)->Result<()>{if token.is_cancelled(){Err(ArchiveError::Cancelled)}else{Ok(())}}
fn is_pdf(path:&Path)->bool{path.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("pdf"))}
pub(super) fn worker_available()->bool{TrustedWorker::from_embedded(IMAGE,DIGEST.trim()).is_ok()}
fn number(s:&str)->Result<u32>{
 let s=s.trim();if s.is_empty()||s.len()>3||!s.bytes().all(|b|b.is_ascii_digit()){return Err(unsupported())}
 let n=s.parse::<u32>().map_err(|_|unsupported())?;if !(1..=protocol::MAX_PAGES as u32).contains(&n){return Err(unsupported())}Ok(n)
}
// Explicit ranges are expanded in the entered order; repeated pages allowed.
// Empty means all pages, exactly as the bounded worker protocol.
pub(super) fn ranges(specs:&[String])->Result<Vec<Vec<u32>>>{
 if specs.is_empty()||specs.len()>protocol::MAX_DOCS{return Err(unsupported())}
 let mut all=Vec::new();let mut total=0usize;
 for spec in specs{
  if spec.len()>1024{return Err(unsupported())}
  let mut pages=Vec::new();
  if !spec.trim().is_empty(){for part in spec.split(','){
   let (first,last)=if let Some((a,b))=part.split_once('-'){(number(a)?,number(b)?)}else{let n=number(part)?;(n,n)};
   if last<first{return Err(unsupported())}
   for n in first..=last{total+=1;if total>protocol::MAX_PAGES{return Err(unsupported())}pages.push(n)}
  }}
  all.push(pages);
 }
 Ok(all)
}
pub(super) struct Selection{sources:Vec<(PathBuf,PinnedFile,Vec<u32>)>,total:u64}
impl Selection{
 pub(super) fn new()->Self{Self{sources:Vec::new(),total:0}}
 pub(super) fn push(&mut self,path:PathBuf,pages:Vec<u32>,token:&CancelToken)->Result<()>{
  check(token)?;if self.sources.len()>=protocol::MAX_DOCS||!is_pdf(&path){return Err(unsupported())}
  let file=PinnedFile::pick(&path,protocol::MAX_INPUT as u64)?;
  let total=self.total.checked_add(file.size()).ok_or_else(unsupported)?;
  if total>protocol::MAX_INPUT as u64||file.size()==0{return Err(unsupported())}
  self.total=total;self.sources.push((path,file,pages));Ok(())
 }
 pub(super) fn prepare(self,destination:&Path)->Result<Prepared>{
  if self.sources.is_empty()||!is_pdf(destination){return Err(unsupported())}
  let target=Output::pick(destination)?;
  Ok(Prepared{selection:self,target,destination:destination.to_owned()})
 }
}
pub(super) struct Prepared{selection:Selection,target:Output,destination:PathBuf}
impl Prepared{
 pub(super) fn confirmation(&self,swedish:bool)->Result<String>{
  let mut text=String::new();
  for (i,(path,_,pages)) in self.selection.sources.iter().enumerate(){
   let pages=if pages.is_empty(){if swedish{"alla".into()}else{"all".into()}}else{pages.iter().map(u32::to_string).collect::<Vec<_>>().join(",")};
   text.push_str(&format!("{} {}: {:?}\n{}: {}\n\n",if swedish{"Fil"}else{"File"},i+1,path,if swedish{"Sidor"}else{"Pages"},pages));
  }
  text.push_str(&format!("{}: {:?}\n\n",if swedish{"Ny PDF"}else{"New PDF"},self.destination));
  text.push_str(if swedish{"En ny PDF i visad ordning. Original skrivs inte över. Pilot: max 8 MiB totalt/256 sidor, endast okrypterade förenklade PDF-filer. Formulär, länkar, anteckningar och metadata kan utelämnas; inte maskering. Bekräfta?"}else{"One new PDF in the displayed order. Originals are not overwritten. Pilot: max 8 MiB total/256 pages, only limited unencrypted PDF files. Forms, links, annotations and metadata may be omitted; not redaction. Confirm?"});
  if text.chars().count()>4096{return Err(unsupported())}Ok(text)
 }
 pub(super) fn execute(self,control:&impl Control)->Result<bool>{
  let token=control.token();check(token)?;
  let worker=TrustedWorker::from_embedded(IMAGE,DIGEST.trim()).map_err(|_|unsupported())?;
  let mut docs=Vec::new();
  for (_,file,pages) in self.selection.sources{check(token)?;let bytes=file.read(token)?;docs.push((bytes,pages));}
  check(token)?;
  let result=supervisor::supervise(&worker,&docs,token).map_err(|_|if token.is_cancelled(){ArchiveError::Cancelled}else{unsupported()})?;
  check(token)?;
  // FluxProtect's verified local target: descriptor identity/path unchanged,
  // anonymous staged file, verified readback, shared commit, no overwrite.
  self.target.publish(result.as_bytes(),None,control)
 }
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn ranges_are_bounded_and_preserve_order(){
  assert_eq!(ranges(&["3,1-2,3".into(),"".into()]).unwrap(),vec![vec![3,1,2,3],vec![]]);
  for invalid in ["0","257","3-1","1,,2","1-3-4","a","+1","1-256,1"]{assert!(ranges(&[invalid.into()]).is_err(),"{invalid}")}
  assert!(ranges(&["1-256".into(),"1".into()]).is_err());assert!(ranges(&vec!["".into();9]).is_err());
 }
 #[test]fn selection_never_reads_alias_and_rejects_existing_output(){
  let d=tempfile::tempdir().unwrap();let src=d.path().join("input.pdf");std::fs::write(&src,b"synthetic fixture only").unwrap();
  let alias=d.path().join("alias.pdf");std::os::unix::fs::symlink(&src,&alias).unwrap();
  let token=CancelToken::new();let mut select=Selection::new();assert!(select.push(alias,vec![],&token).is_err());select.push(src.clone(),vec![1],&token).unwrap();
  assert!(select.prepare(&src).is_err());assert_eq!(std::fs::read(src).unwrap(),b"synthetic fixture only");
 }
 struct SharedGate<'a>(&'a crate::jobs_dispatch::LegacyReservation);
 impl Control for SharedGate<'_>{
  fn token(&self)->&CancelToken{self.0.token()}
  fn begin_commit(&self)->Result<()>{self.0.begin_verified_commit().map_err(|e|if e==crate::jobs::JobError::Cancelled{ArchiveError::Cancelled}else{unsupported()})}
 }
 const FIXTURE_A:&[u8]=include_bytes!("../../pdf-worker/tests/fixtures/a.pdf");
 const FIXTURE_B:&[u8]=include_bytes!("../../pdf-worker/tests/fixtures/b.pdf");
 #[test]fn actual_production_embedded_worker_and_shared_commit(){
  assert!(worker_available());
  let dir=tempfile::tempdir().unwrap();let a=dir.path().join("a.pdf");let b=dir.path().join("b.pdf");
  std::fs::write(&a,FIXTURE_A).unwrap();std::fs::write(&b,FIXTURE_B).unwrap();let output=dir.path().join("result.pdf");
  let jobs=crate::jobs_dispatch::JobDispatch::default();let _selection=jobs.begin_selection("main").unwrap();let mut lease=jobs.reserve_legacy().unwrap();assert!(jobs.reserve_legacy().is_err());
  let mut selected=Selection::new();selected.push(a.clone(),vec![3,1],lease.token()).unwrap();selected.push(b.clone(),vec![2],lease.token()).unwrap();
  let prepared=selected.prepare(&output).unwrap();let confirm=prepared.confirmation(false).unwrap();
  assert!(confirm.contains("Pages: 3,1"));assert!(confirm.contains("Pages: 2"));assert!(confirm.contains("New PDF:"));
  prepared.execute(&SharedGate(&lease)).unwrap();assert_eq!(lease.cancellation().cancel(),Err(crate::jobs::JobError::TooLate));lease.finish_verified_success().unwrap();drop(lease);
  let result=std::fs::read(&output).unwrap();assert!(result.starts_with(b"%PDF-"));
  assert_eq!(std::fs::read(&a).unwrap(),FIXTURE_A);assert_eq!(std::fs::read(&b).unwrap(),FIXTURE_B);
  let lease=jobs.reserve_legacy().unwrap();let mut selected=Selection::new();selected.push(a,vec![1],lease.token()).unwrap();assert!(selected.prepare(&output).is_err());assert_eq!(std::fs::read(output).unwrap(),result);
 }
 #[test]fn actual_source_destination_swap_and_cancel_fail_closed(){
  let d=tempfile::tempdir().unwrap();let input=d.path().join("source.pdf");std::fs::write(&input,FIXTURE_A).unwrap();
  let jobs=crate::jobs_dispatch::JobDispatch::default();
  let lease=jobs.reserve_legacy().unwrap();let mut selected=Selection::new();selected.push(input.clone(),vec![1],lease.token()).unwrap();
  let output=d.path().join("swap.pdf");let prepared=selected.prepare(&output).unwrap();
  std::fs::rename(&input,d.path().join("old.pdf")).unwrap();std::fs::write(&input,FIXTURE_A).unwrap();
  assert!(prepared.execute(&SharedGate(&lease)).is_err());assert!(!output.exists());drop(lease);
  let chosen=d.path().join("chosen");std::fs::create_dir(&chosen).unwrap();let lease=jobs.reserve_legacy().unwrap();let mut selected=Selection::new();selected.push(input.clone(),vec![1],lease.token()).unwrap();
  let output=chosen.join("result.pdf");let prepared=selected.prepare(&output).unwrap();let old=d.path().join("moved");std::fs::rename(&chosen,&old).unwrap();std::fs::create_dir(&chosen).unwrap();
  assert!(prepared.execute(&SharedGate(&lease)).is_err());assert!(!output.exists());assert_eq!(std::fs::read_dir(old).unwrap().count(),0);drop(lease);
  let mut lease=jobs.reserve_legacy().unwrap();let mut selected=Selection::new();selected.push(input,vec![1],lease.token()).unwrap();let output=d.path().join("cancelled.pdf");let prepared=selected.prepare(&output).unwrap();
  lease.cancellation().cancel().unwrap();assert!(matches!(prepared.execute(&SharedGate(&lease)),Err(ArchiveError::Cancelled)));assert!(!output.exists());lease.finish_verified_cancelled().unwrap();
 }

}
