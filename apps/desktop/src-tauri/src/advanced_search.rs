//! Bounded offline metadata search, Linux descriptor traversal only.
//! No file content opens, indexing database, network, mutation, or upload.
use serde::{Deserialize,Serialize};

#[derive(Debug,Clone,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub(crate) struct SearchFilters {
    query:String, mode:String, min_bytes:Option<String>, max_bytes:Option<String>,
    modified_after:Option<i64>, modified_before:Option<i64>, limit:u32,
}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct SearchHit{
    relative_path:String,logical_bytes:String,modified_seconds:i64,
}
#[derive(Debug,Default,Serialize)]
#[serde(rename_all="camelCase")]
struct Skipped{protected:u32,links_or_mounts:u32,changed_or_unreadable:u32,other:u32}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct SearchReport{
    folder:String,hits:Vec<SearchHit>,examined:u32,skipped:Skipped,
    partial:bool,cancelled:bool,reason:Option<&'static str>,limit:u32,
}
struct ValidFilters {
    query:Vec<char>,glob:bool,min:Option<u64>,max:Option<u64>,
    after:Option<i64>,before:Option<i64>,limit:usize,
}
fn parse_bytes(value:Option<String>)->Result<Option<u64>,String>{
    value.map(|s|{
        if s.is_empty()||s.len()>20||!s.bytes().all(|c|c.is_ascii_digit()){return Err("Size must be whole bytes.".into())}
        s.parse::<u64>().map_err(|_|"Size exceeds supported range.".into())
    }).transpose()
}
impl SearchFilters {
    pub(crate) fn confirmation(&self)->Result<String,String>{
        self.clone().validate()?;
        Ok(format!("Name mode: {}\nName: {:?}\nMinimum bytes: {:?}\nMaximum bytes: {:?}\nModified after/before (UTC epoch seconds): {:?} / {:?}\nResult limit: {}",self.mode,self.query,self.min_bytes,self.max_bytes,self.modified_after,self.modified_before,self.limit))
    }
    fn validate(self)->Result<ValidFilters,String>{
        if self.query.chars().count()>128||self.query.chars().any(|c|c.is_control()||c=='/'||c=='\\'){
            return Err("Search accepts a basename of at most 128 characters, not a path.".into())
        }
        let glob=match self.mode.as_str(){"text"=>false,"glob"=>true,_=>return Err("Unknown search mode.".into())};
        let min=parse_bytes(self.min_bytes)?;let max=parse_bytes(self.max_bytes)?;
        if min.zip(max).is_some_and(|(a,b)|a>b)||self.modified_after.zip(self.modified_before).is_some_and(|(a,b)|a>b){
            return Err("Minimum filter must not exceed maximum.".into())
        }
        if !(1..=1000).contains(&self.limit){return Err("Result limit must be between 1 and 1000.".into())}
        // Never allow an inadvertent list-all query; an explicit "*" glob is
        // meaningful, as is size/date-only filtering.
        if self.query.is_empty()&&min.is_none()&&max.is_none()&&self.modified_after.is_none()&&self.modified_before.is_none(){
            return Err("Enter a name, glob, size, or date filter.".into())
        }
        Ok(ValidFilters{query:self.query.to_lowercase().chars().collect(),glob,min,max,after:self.modified_after,before:self.modified_before,limit:self.limit as usize})
    }
}
/// Greedy wildcard matcher, bounded by basename and pattern length. Only '*'
/// and '?' are operators, all other Unicode characters are literal.
fn glob_matches(pattern:&[char],name:&[char])->bool{
    let (mut p,mut n,mut star,mut resume)=(0,0,None,0);
    while n<name.len(){
        if p<pattern.len()&&(pattern[p]=='?'||pattern[p]==name[n])&&pattern[p]!='*'{p+=1;n+=1;}
        else if p<pattern.len()&&pattern[p]=='*'{star=Some(p);p+=1;resume=n;}
        else if let Some(at)=star{resume+=1;n=resume;p=at+1;}
        else{return false}
    }
    while p<pattern.len()&&pattern[p]=='*'{p+=1}
    p==pattern.len()
}
impl ValidFilters {
    fn matches(&self,name:&str,size:u64,modified:i64)->bool{
        if self.min.is_some_and(|min|size<min)||self.max.is_some_and(|max|size>max)
            ||self.after.is_some_and(|after|modified<after)||self.before.is_some_and(|before|modified>before){return false}
        let chars=name.to_lowercase().chars().collect::<Vec<_>>();
        self.query.is_empty()||if self.glob{glob_matches(&self.query,&chars)}else{chars.windows(self.query.len()).any(|window|window==self.query)}
    }
}

#[cfg(target_os="linux")]
mod linux{
    use super::*;
    use crate::duplicate_scan::{AuthorizedRoot,resolve,protected,owned};
    use rustix::{fd::OwnedFd,fs::{self,Dir,FileType,OFlags,Mode},io::Errno,process::geteuid};
    use std::{ffi::CString,sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};
    const MAX_ENTRIES:u32=10_000;
    const MAX_DEPTH:usize=24;
    const MAX_SECONDS:u64=10;
    const MAX_RELATIVE_BYTES:usize=4096;

    struct Search<'a>{
        root:AuthorizedRoot,filters:ValidFilters,uid:u32,cancel:&'a AtomicBool,observer:&'a mut dyn FnMut(u32),
        started:Instant,max_entries:u32,max_depth:usize,report:SearchReport,
    }
    impl Search<'_>{
        fn partial(&mut self,reason:&'static str){self.report.partial=true;if self.report.reason.is_none(){self.report.reason=Some(reason)}}
        fn halt(&mut self,reason:&'static str){self.report.partial=true;self.report.reason=Some(reason)}
        fn stopped(&mut self)->bool{
            if self.cancel.load(Ordering::Acquire){self.report.cancelled=true;self.halt("cancelled")}
            else if self.started.elapsed()>=Duration::from_secs(MAX_SECONDS){self.halt("time-limit")}
            self.report.reason.is_some_and(|r|matches!(r,"cancelled"|"time-limit"|"entry-limit"|"result-limit"|"kernel-no-safe-traversal"))
        }
        fn unreadable(&mut self){self.report.skipped.changed_or_unreadable+=1;self.partial("some-unreadable")}
        // Every recursive walk is reopened from the same authorized pinned
        // root, not a renderer path. Verify original inode before enumeration.
        fn directory(&mut self,fd:&OwnedFd,prefix:&str,depth:usize){
            if self.stopped(){return}
            if depth>=self.max_depth{self.partial("depth-limit");return}
            let verified=if prefix.is_empty(){
                fs::openat(self.root.fd(),".",OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty())
            }else{
                fs::openat2(self.root.fd(),prefix,OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty(),resolve())
            };
            let Ok(verified)=verified else{self.unreadable();return};
            let Ok(a)=fs::fstat(fd) else{self.unreadable();return};
            let Ok(b)=fs::fstat(&verified) else{self.unreadable();return};
            if a.st_dev!=b.st_dev||a.st_ino!=b.st_ino||!owned(&b,self.uid){self.unreadable();return}
            let Ok(readable)=fs::openat(&verified,".",OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()) else{self.unreadable();return};
            let Ok(entries)=Dir::read_from(&readable) else{self.unreadable();return};
            let mut names=Vec::<CString>::new();
            for entry in entries{
                if self.stopped(){return}
                let Ok(entry)=entry else{self.unreadable();continue};
                let name=entry.file_name();if matches!(name.to_bytes(),b"."|b".."){continue}
                if self.report.examined>=self.max_entries{self.halt("entry-limit");return}
                self.report.examined+=1;(self.observer)(self.report.examined);names.push(name.to_owned());
            }
            names.sort_unstable_by(|a,b|a.as_bytes().cmp(b.as_bytes()));
            for name in names{
                if self.stopped(){return}
                let Ok(label)=name.to_str() else{self.report.skipped.other+=1;self.partial("unrepresentable-path");continue};
                if protected(label){self.report.skipped.protected+=1;continue}
                let relative=if prefix.is_empty(){label.to_owned()}else{format!("{prefix}/{label}")};
                if relative.len()>MAX_RELATIVE_BYTES{self.report.skipped.other+=1;self.partial("path-limit");continue}
                // Resolve each item from the pinned root again, rejecting all
                // mount crossings, symbolic links, magic links and traversal.
                let item=match fs::openat2(self.root.fd(),relative.as_str(),OFlags::PATH|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty(),resolve()){
                    Ok(item)=>item,
                    Err(Errno::LOOP|Errno::XDEV)=>{self.report.skipped.links_or_mounts+=1;continue},
                    Err(Errno::NOSYS|Errno::INVAL)=>{self.halt("kernel-no-safe-traversal");return},
                    Err(_)=>{self.unreadable();continue},
                };
                let Ok(st)=fs::fstat(&item) else{self.unreadable();continue};
                let ty=FileType::from_raw_mode(st.st_mode);
                if ty==FileType::Symlink{self.report.skipped.links_or_mounts+=1;continue}
                if !owned(&st,self.uid){self.report.skipped.protected+=1;continue}
                match ty{
                    FileType::Directory=>self.directory(&item,&relative,depth+1),
                    FileType::RegularFile=>{
                        if st.st_nlink!=1{self.report.skipped.links_or_mounts+=1;continue}
                        let Ok(size)=u64::try_from(st.st_size) else{self.unreadable();continue};
                        let modified=st.st_mtime as i64;
                        if self.filters.matches(label,size,modified){
                            self.report.hits.push(SearchHit{relative_path:relative,logical_bytes:size.to_string(),modified_seconds:modified});
                            if self.report.hits.len()>=self.filters.limit{self.halt("result-limit");return}
                        }
                    },
                    _=>{self.report.skipped.other+=1}
                }
            }
        }
    }

    pub(crate) fn search(root:AuthorizedRoot,filters:SearchFilters,cancel:&AtomicBool)->Result<SearchReport,String>{
        run(root,filters,cancel,MAX_ENTRIES,MAX_DEPTH)
    }
    fn run(root:AuthorizedRoot,filters:SearchFilters,cancel:&AtomicBool,max_entries:u32,max_depth:usize)->Result<SearchReport,String>{
        run_observed(root,filters,cancel,max_entries,max_depth,&mut |_|{})
    }
    fn run_observed(root:AuthorizedRoot,filters:SearchFilters,cancel:&AtomicBool,max_entries:u32,max_depth:usize,observer:&mut dyn FnMut(u32))->Result<SearchReport,String>{
        let filters=filters.validate()?;
        let uid=geteuid().as_raw();if uid==0{return Err("Do not run search elevated.".into())}
        root.revalidate(uid)?;
        let folder=root.display().to_owned();
        let limit=filters.limit as u32;
        let fd=fs::openat(root.fd(),".",OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()).map_err(|_|"Selected folder unavailable.")?;
        let mut walk=Search{root,filters,uid,cancel,observer,started:Instant::now(),max_entries,max_depth,report:SearchReport{folder,hits:vec![],examined:0,skipped:Skipped::default(),partial:false,cancelled:false,reason:None,limit}};
        walk.directory(&fd,"",0);
        walk.stopped();
        if walk.report.cancelled {walk.report.hits.clear()}
        walk.report.hits.sort_unstable_by(|a,b|a.relative_path.cmp(&b.relative_path));
        Ok(walk.report)
    }
    #[cfg(test)]
    mod tests{
        use super::*;
        use std::{fs::{self as stdfs,File,FileTimes},os::unix::fs::{symlink,PermissionsExt},time::{SystemTime,UNIX_EPOCH}};
        fn fixture()->tempfile::TempDir{tempfile::Builder::new().prefix("search-test-").tempdir_in("/tmp").unwrap()}
        fn filter(query:&str,mode:&str)->SearchFilters{SearchFilters{query:query.into(),mode:mode.into(),min_bytes:None,max_bytes:None,modified_after:None,modified_before:None,limit:100}}
        fn analyze(dir:&std::path::Path,filters:SearchFilters)->SearchReport{search(AuthorizedRoot::pick(dir).unwrap(),filters,&AtomicBool::new(false)).unwrap()}
        #[test]
        fn actual_basename_text_glob_and_no_content(){
            let d=fixture();let p=d.path().join("ÅrsRapport.PDF");stdfs::write(&p,b"payload").unwrap();
            stdfs::write(d.path().join("Other.txt"),"ÅrsRapport.PDF".as_bytes()).unwrap();
            let sub=d.path().join("Archive");stdfs::create_dir(&sub).unwrap();stdfs::write(sub.join("report-1.PDF"),b"hello").unwrap();
            let a=analyze(d.path(),filter("årsrapport","text"));assert_eq!(a.hits.len(),1);assert_eq!(a.hits[0].relative_path,"ÅrsRapport.PDF");
            let b=analyze(d.path(),filter("*.pdf","glob"));assert_eq!(b.hits.len(),2);assert_eq!(b.hits[0].relative_path,"Archive/report-1.PDF");
            let c=analyze(d.path(),filter("report-?.pdf","glob"));assert_eq!(c.hits.len(),1);
            // Content-only matches never count.
            assert!(analyze(d.path(),filter("payload","text")).hits.is_empty());
            assert_eq!(stdfs::read(p).unwrap(),b"payload");
        }
        #[test]
        fn size_date_filters_are_inclusive(){
            let d=fixture();let p=d.path().join("a.bin");stdfs::write(&p,b"1234").unwrap();stdfs::write(d.path().join("b.bin"),b"12345").unwrap();
            let old=UNIX_EPOCH+Duration::from_secs(1_600_000_000);
            File::options().write(true).open(&p).unwrap().set_times(FileTimes::new().set_modified(old)).unwrap();
            let mut f=filter("","text");f.min_bytes=Some("4".into());f.max_bytes=Some("4".into());f.modified_after=Some(1_600_000_000);f.modified_before=Some(1_600_000_000);
            let r=analyze(d.path(),f);assert_eq!(r.hits.len(),1);assert_eq!(r.hits[0].logical_bytes,"4");assert_eq!(r.hits[0].modified_seconds,1_600_000_000);
            assert!(SystemTime::now()>old);
        }
        #[test]
        fn excludes_links_protected_shared_and_private_descendants(){
            let d=fixture();let external=fixture();stdfs::write(external.path().join("outside.txt"),b"private").unwrap();
            symlink(external.path(),d.path().join("linkdir")).unwrap();
            symlink(external.path().join("outside.txt"),d.path().join("link.txt")).unwrap();
            stdfs::hard_link(external.path().join("outside.txt"),d.path().join("hard.txt")).unwrap();
            stdfs::create_dir(d.path().join(".ssh")).unwrap();stdfs::write(d.path().join(".ssh/private.txt"),b"x").unwrap();
            stdfs::write(d.path().join("shared.txt"),b"x").unwrap();stdfs::set_permissions(d.path().join("shared.txt"),stdfs::Permissions::from_mode(0o666)).unwrap();
            stdfs::write(d.path().join("ok.txt"),b"x").unwrap();
            let r=analyze(d.path(),filter("*.txt","glob"));assert_eq!(r.hits.len(),1);assert_eq!(r.hits[0].relative_path,"ok.txt");assert!(r.skipped.links_or_mounts>=3&&r.skipped.protected>=2);
        }
        #[test]
        fn result_entry_depth_and_cancel_bounds(){
            let d=fixture();for n in 0..5{stdfs::write(d.path().join(format!("{n}.txt")),b"x").unwrap()}
            let mut f=filter("*","glob");f.limit=2;
            let r=analyze(d.path(),f);assert_eq!(r.hits.len(),2);assert_eq!(r.reason,Some("result-limit"));assert!(r.partial);
            let root=||AuthorizedRoot::pick(d.path()).unwrap();
            let a=run(root(),filter("*","glob"),&AtomicBool::new(false),2,24).unwrap();assert_eq!(a.reason,Some("entry-limit"));assert_eq!(a.examined,2);
            let b=run(root(),filter("*","glob"),&AtomicBool::new(false),10,0).unwrap();assert_eq!(b.reason,Some("depth-limit"));
            let c=search(root(),filter("*","glob"),&AtomicBool::new(true)).unwrap();assert!(c.cancelled&&c.hits.is_empty());
        }
        #[test]
        fn cooperative_mid_walk_cancel_returns_no_stale_hits(){
            let d=fixture();for n in 0..15{stdfs::write(d.path().join(format!("{n}.txt")),b"x").unwrap()}
            let cancel=AtomicBool::new(false);let mut observer=|n|if n==3{cancel.store(true,Ordering::Release)};
            let r=run_observed(AuthorizedRoot::pick(d.path()).unwrap(),filter("*","glob"),&cancel,MAX_ENTRIES,MAX_DEPTH,&mut observer).unwrap();
            assert!(r.cancelled&&r.partial&&r.hits.is_empty());assert_eq!(r.examined,3);assert_eq!(r.reason,Some("cancelled"));
        }
        #[test]
        fn rejects_malformed_filters_and_replaced_root(){
            for name in ["../secret","foo/bar","x\\y","a\n"]{assert!(filter(name,"glob").validate().is_err())}
            assert!(filter("","text").validate().is_err());assert!(filter("a","regex").validate().is_err());
            let mut f=filter("a","text");f.min_bytes=Some("18446744073709551616".into());assert!(f.validate().is_err());
            let d=fixture();let p=d.path().join("selected");stdfs::create_dir(&p).unwrap();let root=AuthorizedRoot::pick(&p).unwrap();
            stdfs::rename(&p,d.path().join("old")).unwrap();stdfs::create_dir(&p).unwrap();
            assert!(search(root,filter("a","text"),&AtomicBool::new(false)).is_err());
        }
        #[test]
        fn native_consent_is_pinned_and_one_shot(){
            use crate::duplicate_consent::{Picker,Selection};use std::sync::{Arc,Mutex};
            let d=fixture();stdfs::write(d.path().join("found.txt"),b"x").unwrap();
            let state=Arc::new(Mutex::new(Selection::<AuthorizedRoot>::default()));let token=state.lock().unwrap().begin("main").unwrap();
            Picker::start(state.clone(),"main",&token,0).unwrap().finish(Some(AuthorizedRoot::pick(d.path()).unwrap())).unwrap();
            let root=state.lock().unwrap().consume("main",&token).unwrap().pop().unwrap();
            assert_eq!(search(root,filter("found","text"),&AtomicBool::new(false)).unwrap().hits.len(),1);
            assert!(state.lock().unwrap().consume("main",&token).is_err());
        }
    }
}
#[cfg(target_os="linux")]
pub(crate) use linux::search;
