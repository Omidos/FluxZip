//! Bounded, read-only duplicate finder and two-folder comparison.
//! Linux uses descriptor-relative, no-link/no-mount traversal. Other platforms
//! fail closed until an equivalent native reparse-safe implementation exists.
use serde::Serialize;

#[derive(Debug,Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct MatchPath { root:usize, relative_path:String }
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct DuplicateGroup { logical_bytes_each:String, files:Vec<MatchPath> }
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Comparison { relative_path:String, status:&'static str }
#[derive(Debug,Default,Serialize)]
#[serde(rename_all="camelCase")]
pub struct SkipCounts { protected:u32, links_or_mounts:u32, changed_or_unreadable:u32, other:u32 }
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct DuplicateReport {
    roots:Vec<String>, indexed:u32, bytes_read:String, examined:u32,
    groups:Vec<DuplicateGroup>, comparison:Vec<Comparison>, skipped:SkipCounts,
    partial:bool, cancelled:bool, reason:Option<&'static str>, deletion_supported:bool,
}

#[cfg(target_os="linux")]
mod linux {
    use super::*;
    use rustix::{fd::{OwnedFd, AsRawFd},fs::{self, Dir, FileType, Mode, OFlags, ResolveFlags, Stat},io::Errno,process::geteuid};
    use sha2::{Sha256,Digest};
    use std::{collections::{BTreeMap,HashSet},ffi::CString,fs::File,io::Read,path::{Path,PathBuf,Component},sync::atomic::{AtomicBool,Ordering},time::{Instant,Duration}};

    const MAX_ENTRIES:u32=10_000;
    const MAX_DEPTH:usize=24;
    const MAX_BYTES:u64=2*1024*1024*1024;
    const MAX_SECONDS:u64=12;
    const CHUNK:usize=128*1024;
    const MAX_COMPARISON:usize=4_000;
    const MAX_GROUPS:usize=2_000;

    pub(crate) fn resolve()->ResolveFlags {
        ResolveFlags::BENEATH|ResolveFlags::NO_SYMLINKS|ResolveFlags::NO_XDEV|ResolveFlags::NO_MAGICLINKS
    }

    fn local_fs(fd:&OwnedFd)->bool {
        // Linux UAPI linux/magic.h: ext4, xfs, btrfs, f2fs, tmpfs, overlayfs, ramfs.
        fs::fstatfs(fd).is_ok_and(|s|matches!(s.f_type as u64 & 0xffff_ffff,
            0xef53|0x58465342|0x9123683e|0xf2f52010|0x01021994|0x794c7630|0x858458f6))
    }

    pub(crate) fn protected(name:&str)->bool {
        let n=name.to_lowercase();
        [".ssh",".gnupg",".password-store",".mozilla",".git",".aws",".kube",".docker",
         "login data","cookies","keychain","credentials",".env"].contains(&n.as_str())
        || n.starts_with(".env.") || ["password","credential","private_key","secret","keyring","token"].iter().any(|needle|n.contains(needle))
        || [".pem",".key",".p12",".pfx"].iter().any(|suffix|n.ends_with(suffix))
    }

    pub(crate) fn owned(stat:&Stat,uid:u32)->bool { stat.st_uid==uid&&stat.st_mode&0o022==0 }

    #[derive(Debug,Clone,Copy,PartialEq,Eq)]
    struct Fingerprint {
        dev:u64, ino:u64, size:u64, uid:u32, mode:u32, links:u64,
        modified:(i64,i64), changed:(i64,i64),
    }
    impl Fingerprint {
        fn from(stat:&Stat,uid:u32)->Option<Self> {
            if !owned(stat,uid) || stat.st_nlink!=1 || FileType::from_raw_mode(stat.st_mode)!=FileType::RegularFile {return None}
            Some(Self{dev:stat.st_dev as u64,ino:stat.st_ino as u64,size:u64::try_from(stat.st_size).ok()?,uid:stat.st_uid,
                mode:stat.st_mode,links:stat.st_nlink as u64,modified:(stat.st_mtime as i64,stat.st_mtime_nsec as i64),
                changed:(stat.st_ctime as i64,stat.st_ctime_nsec as i64)})
        }
    }

    pub(crate) struct AuthorizedRoot { display:String, fd:OwnedFd }
    type Root=AuthorizedRoot;
    impl AuthorizedRoot {
        pub(crate) fn pick(path:&Path)->Result<Self,String>{let uid=geteuid().as_raw();if uid==0{return Err("Do not run comparison elevated.".into())} open_root(path,uid)}
        pub(crate) fn display(&self)->&str{&self.display}
        pub(crate) fn fd(&self)->&OwnedFd{&self.fd}
        pub(crate) fn revalidate(&self,uid:u32)->Result<(),String>{let current=open_root(Path::new(&self.display),uid)?;let a=fs::fstat(&self.fd).map_err(|_|"Selection changed.")?;let b=fs::fstat(&current.fd).map_err(|_|"Selection changed.")?;if a.st_ino!=b.st_ino||a.st_dev!=b.st_dev{return Err("Selection changed.".into())} Ok(())}
    }
    #[derive(Debug,Clone)]
    struct Entry { root:usize, relative:String, fp:Fingerprint }

    fn open_root(path:&Path,uid:u32)->Result<Root,String> {
        if !path.is_absolute() || ["/","/tmp","/var/tmp","/home","/root","/usr","/var","/etc"].iter().any(|p|path==Path::new(p))
            || std::env::var_os("HOME").is_some_and(|home|path==Path::new(&home))
            || path.components().any(|p|match p {
                Component::ParentDir=>true, Component::Normal(name)=>name.to_str().is_none_or(protected),_=>false,
            })
        {return Err("Choose a specific local user-owned folder, not a whole profile, shared Temp, or protected location.".into())}
        let flags=OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC;
        let mut fd=fs::open("/",flags,Mode::empty()).map_err(|_|"Cannot open the selected location.")?;
        if !local_fs(&fd) {return Err("This filesystem is not approved for comparison.".into())}
        // Explicit root may be an ordinary local mounted disk. Each ancestor
        // is opened no-follow; descendant mount crossings are never allowed.
        for part in path.components() {
            if let Component::Normal(name)=part {
                fd=fs::openat(&fd,name,flags,Mode::empty()).map_err(|_|"Folder unavailable or a symbolic link.")?;
                if !local_fs(&fd) {return Err("Comparison is restricted to approved local filesystems.".into())}
            }
        }
        let stat=fs::fstat(&fd).map_err(|_|"Cannot inspect selected folder.")?;
        if !owned(&stat,uid) {return Err("Choose a folder owned by the current user without shared write access.".into())}
        let display=path.to_str().ok_or("Selected path is not representable.")?.to_owned();
        Ok(Root{display,fd})
    }

    struct Scan<'a> {
        roots:Vec<Root>,proc_fd:OwnedFd,uid:u32,entries:Vec<Entry>,identities:HashSet<(u64,u64)>,
        cancel:&'a AtomicBool,started:Instant,bytes:u64,
        max_entries:u32,max_bytes:u64,report:DuplicateReport,
    }
    impl Scan<'_>{
        fn partial(&mut self,reason:&'static str) {
            self.report.partial=true;
            if self.report.reason.is_none(){self.report.reason=Some(reason)}
        }
        fn stopped(&mut self)->bool{
            if self.cancel.load(Ordering::Acquire) {
                self.report.cancelled=true;
                self.report.partial=true;
                self.report.reason=Some("cancelled");
            } else if self.started.elapsed()>=Duration::from_secs(MAX_SECONDS){
                self.report.partial=true;self.report.reason=Some("time-limit");
            }
            self.report.cancelled||self.report.reason.is_some_and(|r|matches!(r,"entry-limit"|"time-limit"|"byte-limit"|"kernel-no-safe-traversal"))
        }
        fn run_walk(&mut self,root_index:usize) {
            let fd=fs::openat(&self.roots[root_index].fd,".",OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty());
            match fd{Ok(fd)=>self.walk(root_index,&fd,"",0),Err(_)=>{self.report.skipped.changed_or_unreadable+=1;self.partial("some-unreadable");}}
        }
        fn walk(&mut self,root:usize,fd:&OwnedFd,prefix:&str,depth:usize){
            if self.stopped(){return}
            if depth>=MAX_DEPTH{self.partial("depth-limit");return}
            let Ok(entries)=Dir::read_from(fd) else{self.report.skipped.changed_or_unreadable+=1;self.partial("some-unreadable");return};
            let mut names=Vec::<CString>::new();
            for entry in entries {
                if self.stopped(){return}
                let Ok(entry)=entry else{self.report.skipped.changed_or_unreadable+=1;self.partial("some-unreadable");continue};
                let name=entry.file_name();
                if name.to_bytes()==b"."||name.to_bytes()==b".."{continue}
                if self.report.examined>=self.max_entries{self.report.partial=true;self.report.reason=Some("entry-limit");return}
                self.report.examined+=1;names.push(name.to_owned());
            }
            names.sort_unstable_by(|a,b|a.as_bytes().cmp(b.as_bytes()));
            for name in names{
                if self.stopped(){return}
                let Ok(label)=name.to_str() else {self.report.skipped.other+=1;self.partial("unrepresentable-path");continue};
                if protected(label){self.report.skipped.protected+=1;continue}
                let relative=if prefix.is_empty(){label.to_owned()}else{format!("{prefix}/{label}")};
                let item=match fs::openat2(fd,name.as_c_str(),OFlags::PATH|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty(),resolve()){
                    Ok(item)=>item,
                    Err(Errno::LOOP|Errno::XDEV)=>{self.report.skipped.links_or_mounts+=1;continue},
                    Err(Errno::NOSYS|Errno::INVAL)=>{self.report.partial=true;self.report.reason=Some("kernel-no-safe-traversal");return},
                    Err(_)=>{self.report.skipped.changed_or_unreadable+=1;self.partial("some-unreadable");continue},
                };
                let Ok(st)=fs::fstat(&item) else{self.report.skipped.changed_or_unreadable+=1;self.partial("some-unreadable");continue};
                let ty=FileType::from_raw_mode(st.st_mode);
                if ty==FileType::Symlink{self.report.skipped.links_or_mounts+=1;continue}
                if !owned(&st,self.uid){self.report.skipped.protected+=1;continue}
                match ty{
                    FileType::Directory=>match fs::openat(&item,".",OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()){
                        Ok(dir)=>self.walk(root,&dir,&relative,depth+1),
                        Err(_)=>{self.report.skipped.changed_or_unreadable+=1;self.partial("some-unreadable");}
                    },
                    FileType::RegularFile=>{
                        let Some(fp)=Fingerprint::from(&st,self.uid) else{self.report.skipped.links_or_mounts+=1;continue};
                        // Hardlinks and roots that expose the same physical file
                        // are not duplicate content occupying extra storage.
                        if !self.identities.insert((fp.dev,fp.ino)){
                            self.report.skipped.links_or_mounts+=1;continue;
                        }
                        self.entries.push(Entry{root,relative,fp});
                    },
                    _=>{self.report.skipped.other+=1}
                }
            }
        }
        fn path_handle(&self,e:&Entry)->Option<OwnedFd>{
            let handle=fs::openat2(&self.roots[e.root].fd,e.relative.as_str(),OFlags::PATH|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty(),resolve()).ok()?;
            (Fingerprint::from(&fs::fstat(&handle).ok()?,self.uid)==Some(e.fp)).then_some(handle)
        }
        fn reopen(&self,e:&Entry)->Option<File>{
            let path_handle=self.path_handle(e)?;
            // Reopen only this pinned, already verified regular-file inode.
            // /proc/self/fd is a verified procfs kernel descriptor directory,
            // not a user-provided symlink. Prevents opening a substituted FIFO,
            // device or socket between metadata check and content read.
            let descriptor=path_handle.as_raw_fd().to_string();
            let fd=fs::openat(&self.proc_fd,descriptor.as_str(),OFlags::RDONLY|OFlags::NONBLOCK|OFlags::CLOEXEC,Mode::empty()).ok()?;
            if Fingerprint::from(&fs::fstat(&fd).ok()?,self.uid)!=Some(e.fp){return None}
            Some(File::from(fd))
        }
        fn unchanged(&self,e:&Entry,file:&File)->bool{
            fs::fstat(file).ok().and_then(|st|Fingerprint::from(&st,self.uid))==Some(e.fp)
                && self.path_handle(e).is_some()
        }
        fn reserve(&mut self,bytes:u64)->bool{
            if self.stopped(){return false}
            if bytes>self.max_bytes.saturating_sub(self.bytes){
                self.report.partial=true;self.report.reason=Some("byte-limit");return false
            }
            // Conservative index cost: requested bytes, including incomplete reads.
            self.bytes+=bytes;true
        }
        fn changed(&mut self){self.report.skipped.changed_or_unreadable+=1;self.partial("changed-or-unreadable")}
        // The observer is a no-op in production; tests can make a deterministic
        // concurrent modification after the first chunk without sleeps/races.
        fn hash_with_observer(&mut self,e:&Entry,mut observer:impl FnMut(usize))->Option<[u8;32]>{
            let Some(mut file)=self.reopen(e) else{self.changed();return None};
            let mut hash=Sha256::new();let mut buf=vec![0u8;CHUNK];let mut left=e.fp.size;
            let mut chunks=0;
            while left>0{
                let n=left.min(CHUNK as u64) as usize;
                if !self.reserve(n as u64){return None}
                if file.read_exact(&mut buf[..n]).is_err(){self.changed();return None}
                hash.update(&buf[..n]);left-=n as u64;chunks+=1;observer(chunks);
            }
            if self.stopped(){return None}
            // Reading updates atime, which is deliberately not in Fingerprint.
            if !self.unchanged(e,&file){self.changed();return None}
            Some(hash.finalize().into())
        }
        fn byte_equal(&mut self,a:&Entry,b:&Entry)->Option<bool>{
            if a.fp.size!=b.fp.size{return Some(false)}
            let (Some(mut af),Some(mut bf))=(self.reopen(a),self.reopen(b)) else{self.changed();return None};
            let mut ab=vec![0u8;CHUNK];let mut bb=vec![0u8;CHUNK];let mut left=a.fp.size;
            let mut equal=true;
            while left>0{
                let n=left.min(CHUNK as u64) as usize;
                if !self.reserve(2*n as u64){return None}
                if af.read_exact(&mut ab[..n]).is_err()||bf.read_exact(&mut bb[..n]).is_err(){self.changed();return None}
                if ab[..n]!=bb[..n]{equal=false;break}
                left-=n as u64;
            }
            if self.stopped(){return None}
            if !self.unchanged(a,&af)||!self.unchanged(b,&bf){self.changed();return None}
            Some(equal)
        }
        fn finish(mut self)->DuplicateReport{
            self.entries.sort_unstable_by(|a,b|(a.root,&a.relative).cmp(&(b.root,&b.relative)));
            self.report.indexed=self.entries.len() as u32;
            let mut sizes=BTreeMap::<u64,Vec<usize>>::new();
            for (i,e) in self.entries.iter().enumerate(){sizes.entry(e.fp.size).or_default().push(i)}
            let mut hashes=vec![None;self.entries.len()];
            let mut hash_groups=BTreeMap::<(u64,[u8;32]),Vec<usize>>::new();
            for group in sizes.into_values().filter(|v|v.len()>1){
                for i in group{
                    if self.stopped(){break}
                    let entry=self.entries[i].clone();
                    if let Some(hash)=self.hash_with_observer(&entry, |_|{}){
                        hashes[i]=Some(hash);hash_groups.entry((entry.fp.size,hash)).or_default().push(i);
                    }
                }
                if self.stopped(){break}
            }
            let mut membership=vec![None;self.entries.len()];
            for ((bytes,_),indices) in hash_groups{
                if self.stopped(){break}
                if indices.len()<2{continue}
                if self.report.groups.len()>=MAX_GROUPS{self.partial("group-limit");break}
                let first=self.entries[indices[0]].clone();let mut verified=vec![indices[0]];
                for &i in &indices[1..]{
                    let other=self.entries[i].clone();
                    // SHA-256 is only a shortlist. Actual bytes must match.
                    if self.byte_equal(&first,&other)==Some(true){verified.push(i)}
                    if self.stopped(){break}
                }
                // Do not list a group after cancellation or an unverifiable
                // comparison. Recheck every pathname and fingerprint first.
                if self.stopped(){break}
                if verified.len()<2{continue}
                if verified.iter().any(|&i|self.path_handle(&self.entries[i]).is_none()){
                    self.changed();continue;
                }
                let group_id=self.report.groups.len();
                let files=verified.into_iter().map(|i|{
                    membership[i]=Some(group_id);
                    MatchPath{root:self.entries[i].root,relative_path:self.entries[i].relative.clone()}
                }).collect();
                self.report.groups.push(DuplicateGroup{logical_bytes_each:bytes.to_string(),files});
            }
            if self.roots.len()==2&&!self.report.cancelled{
                let mut relatives=BTreeMap::<String,[Option<usize>;2]>::new();
                for(i,e)in self.entries.iter().enumerate(){relatives.entry(e.relative.clone()).or_default()[e.root]=Some(i)}
                for(path,indices)in relatives{
                    if self.stopped(){break}
                    if self.report.comparison.len()>=MAX_COMPARISON{self.partial("comparison-limit");break}
                    let valid=indices.iter().flatten().all(|&i|self.path_handle(&self.entries[i]).is_some());
                    let status=if !valid{self.changed();"unverified"} else {
                        match indices {
                            [Some(a),Some(b)]=>{
                                if self.entries[a].fp.size!=self.entries[b].fp.size{"different"}
                                else if hashes[a].zip(hashes[b]).is_some_and(|(a,b)|a!=b){"different"}
                                else if membership[a].is_some()&&membership[a]==membership[b]{"identical"}
                                else{"unverified"}
                            },
                            // 'Indexed' is intentional: absent from the scan is
                            // not a guarantee of absence after permission skips.
                            [Some(_),None]=>"only-indexed-a",
                            [None,Some(_)]=>"only-indexed-b",
                            _=>continue,
                        }
                    };
                    self.report.comparison.push(Comparison{relative_path:path,status});
                }
            }
            // A cancellation before delivery removes all content conclusions;
            // users may choose to try again, never act on partial group state.
            if self.cancel.load(Ordering::Acquire){
                self.report.cancelled=true;self.report.partial=true;self.report.reason=Some("cancelled");
                self.report.groups.clear();self.report.comparison.clear();
            }
            self.report.groups.sort_unstable_by(|a,b|(a.files[0].root,&a.files[0].relative_path).cmp(&(b.files[0].root,&b.files[0].relative_path)));
            self.report.bytes_read=self.bytes.to_string();self.report
        }
    }

    pub(crate) fn analyze_authorized(roots:Vec<AuthorizedRoot>,cancel:&AtomicBool)->Result<DuplicateReport,String>{
        let mut scan=prepare_authorized(roots,cancel,MAX_ENTRIES,MAX_BYTES)?;
        for root in 0..scan.roots.len(){scan.run_walk(root)}
        Ok(scan.finish())
    }

    #[cfg(test)]
    fn prepare<'a>(paths:&[PathBuf],cancel:&'a AtomicBool,max_entries:u32,max_bytes:u64)->Result<Scan<'a>,String>{
        let roots=paths.iter().map(|p|AuthorizedRoot::pick(p)).collect::<Result<Vec<_>,_>>()?;
        prepare_authorized(roots,cancel,max_entries,max_bytes)
    }
    #[cfg(test)]
    fn analyze(paths:&[PathBuf],cancel:&AtomicBool)->Result<DuplicateReport,String>{
        analyze_authorized(paths.iter().map(|p|AuthorizedRoot::pick(p)).collect::<Result<Vec<_>,_>>()?,cancel)
    }
    fn prepare_authorized<'a>(roots:Vec<AuthorizedRoot>,cancel:&'a AtomicBool,max_entries:u32,max_bytes:u64)->Result<Scan<'a>,String>{
        if roots.is_empty()||roots.len()>2{return Err("Select one or two local folders.".into())}
        if roots.len()==2&&(Path::new(roots[0].display()).starts_with(roots[1].display())||Path::new(roots[1].display()).starts_with(roots[0].display())){return Err("Comparison folders must not overlap.".into())}
        let uid=geteuid().as_raw();if uid==0{return Err("Do not run comparison elevated.".into())}
        for root in &roots {root.revalidate(uid)?;}
        // Verified kernel descriptor table, required for race-safe file reopening.
        let proc_fd=fs::open("/proc/self/fd",OFlags::PATH|OFlags::DIRECTORY|OFlags::CLOEXEC,Mode::empty()).map_err(|_|"Safe file handles are not available.")?;
        if !fs::fstatfs(&proc_fd).is_ok_and(|s|s.f_type as u64==0x9fa0){return Err("Safe file handles are not available.".into())}
        if roots.len()==2{
            let a=fs::fstat(&roots[0].fd).map_err(|_|"Cannot verify selected locations.")?;
            let b=fs::fstat(&roots[1].fd).map_err(|_|"Cannot verify selected locations.")?;
            if a.st_dev==b.st_dev&&a.st_ino==b.st_ino{return Err("Both selections refer to the same folder.".into())}
        }
        let display=roots.iter().map(|r|r.display.clone()).collect();
        Ok(Scan{roots,proc_fd,uid,entries:vec![],identities:HashSet::new(),cancel,started:Instant::now(),bytes:0,max_entries,max_bytes,
            report:DuplicateReport{roots:display,indexed:0,bytes_read:"0".into(),examined:0,groups:vec![],comparison:vec![],skipped:SkipCounts::default(),partial:false,cancelled:false,reason:None,deletion_supported:false}})
    }

    #[cfg(test)]
    mod tests{
        use super::*;
        use std::{fs as stdfs,os::unix::fs::symlink};
        fn fixture()->tempfile::TempDir{tempfile::Builder::new().prefix("duplicates-test-").tempdir_in("/tmp").unwrap()}
        fn write(dir:&Path,name:&str,data:&[u8]){stdfs::write(dir.join(name),data).unwrap()}
        #[test]
        fn actual_hash_and_byte_identity_not_name_or_size() {
            let a=fixture();let b=fixture();
            write(a.path(),"same-name.txt",b"ABCD");write(b.path(),"same-name.txt",b"DCBA");
            write(a.path(),"Å-identical.txt",b"SAME");write(b.path(),"different-name.txt",b"SAME");
            write(a.path(),"same-relative.txt",b"1234");write(b.path(),"same-relative.txt",b"1234");
            write(a.path(),"different-size.txt",b"x");write(b.path(),"different-size.txt",b"xyz");
            let r=analyze(&[a.path().to_owned(),b.path().to_owned()],&AtomicBool::new(false)).unwrap();
            assert!(!r.partial);assert_eq!(r.groups.len(),2);assert!(!r.deletion_supported);
            assert!(r.groups.iter().all(|g|g.files.len()==2));
            assert!(r.groups.iter().flat_map(|g|&g.files).all(|p|p.relative_path!="same-name.txt"));
            let status=|n:&str| r.comparison.iter().find(|c|c.relative_path==n).unwrap().status;
            assert_eq!(status("same-name.txt"),"different");assert_eq!(status("same-relative.txt"),"identical");
            assert_eq!(status("different-size.txt"),"different");assert_eq!(status("Å-identical.txt"),"only-indexed-a");
            assert_eq!(status("different-name.txt"),"only-indexed-b");assert_eq!(stdfs::read(a.path().join("Å-identical.txt")).unwrap(),b"SAME");
        }
        #[test]
        fn symlink_hardlink_protected_and_overlap_rejected(){
            let a=fixture();let outside=fixture();
            write(outside.path(),"outside.txt",b"secret");
            symlink(outside.path(),a.path().join("linkdir")).unwrap();
            symlink(outside.path().join("outside.txt"),a.path().join("linked.txt")).unwrap();
            write(a.path(),"hard.txt",b"hard");stdfs::hard_link(a.path().join("hard.txt"),a.path().join("hard2.txt")).unwrap();
            write(a.path(),"credentials.txt",b"private");
            let r=analyze(&[a.path().to_owned()],&AtomicBool::new(false)).unwrap();
            assert!(r.groups.is_empty());assert_eq!(r.skipped.links_or_mounts,4);assert_eq!(r.skipped.protected,1);assert_eq!(r.bytes_read,"0");
            assert!(analyze(&[a.path().to_owned(),a.path().to_owned()],&AtomicBool::new(false)).is_err());
            assert!(analyze(&[a.path().join("linkdir")],&AtomicBool::new(false)).is_err());
        }
        #[test]
        fn actual_modification_during_hash_is_excluded(){
            let a=fixture();let path=a.path().join("changing.txt");
            write(a.path(),"changing.txt",&vec![b'a';CHUNK*3]);
            let cancel=AtomicBool::new(false);
            let mut scan=prepare(&[a.path().to_owned()],&cancel,MAX_ENTRIES,MAX_BYTES).unwrap();scan.run_walk(0);
            let e=scan.entries[0].clone();
            let hash=scan.hash_with_observer(&e,|chunk|if chunk==1{stdfs::write(&path,b"replaced while hashing").unwrap()});
            assert!(hash.is_none());assert_eq!(scan.report.skipped.changed_or_unreadable,1);assert!(scan.report.partial);
            assert_eq!(stdfs::read(path).unwrap(),b"replaced while hashing");
        }
        #[test]
        fn cancellation_and_byte_budget_cannot_emit_unverified_group(){
            let a=fixture();write(a.path(),"x",&vec![1;CHUNK*2]);write(a.path(),"y",&vec![1;CHUNK*2]);
            let cancel=AtomicBool::new(false);
            let mut scan=prepare(&[a.path().to_owned()],&cancel,MAX_ENTRIES,MAX_BYTES).unwrap();scan.run_walk(0);
            let e=scan.entries[0].clone();
            assert!(scan.hash_with_observer(&e,|chunk|if chunk==1{cancel.store(true,Ordering::Release)}).is_none());
            let r=scan.finish();assert!(r.cancelled&&r.groups.is_empty());
            let fresh=AtomicBool::new(false);
            let mut limited=prepare(&[a.path().to_owned()],&fresh,MAX_ENTRIES,CHUNK as u64).unwrap();limited.run_walk(0);
            let r=limited.finish();assert!(r.partial&&r.groups.is_empty());assert_eq!(r.reason,Some("byte-limit"));
        }
        #[test]
        fn consumed_consent_can_analyze_only_once(){
            let a=fixture();write(a.path(),"one.bin",b"same");write(a.path(),"two.bin",b"same");
            let mut session=crate::duplicate_consent::Selection::<AuthorizedRoot>::default();
            let t=session.begin("main").unwrap();let id=session.start("main",&t,0).unwrap();
            session.finish("main",&t,0,id,Some(AuthorizedRoot::pick(a.path()).unwrap())).unwrap();
            let result=analyze_authorized(session.consume("main",&t).unwrap(),&AtomicBool::new(false)).unwrap();
            assert_eq!(result.groups.len(),1);assert!(!result.deletion_supported);
            assert!(session.consume("main",&t).is_err());assert_eq!(stdfs::read(a.path().join("one.bin")).unwrap(),b"same");
        }
        #[test]
        fn changed_native_selection_is_rejected(){let a=fixture();let selected=a.path().join("selected");stdfs::create_dir(&selected).unwrap();let root=AuthorizedRoot::pick(&selected).unwrap();stdfs::rename(&selected,a.path().join("old")).unwrap();stdfs::create_dir(&selected).unwrap();assert!(analyze_authorized(vec![root],&AtomicBool::new(false)).is_err());}
        #[test]
        fn byte_verifier_rejects_different_same_size_contents(){
            let a=fixture();write(a.path(),"a",b"AB");write(a.path(),"b",b"BA");
            let cancel=AtomicBool::new(false);let mut scan=prepare(&[a.path().to_owned()],&cancel,MAX_ENTRIES,MAX_BYTES).unwrap();scan.run_walk(0);
            let x=scan.entries[0].clone();let y=scan.entries[1].clone();assert_eq!(scan.byte_equal(&x,&y),Some(false));
        }
    }
}

#[cfg(target_os="linux")]
pub(crate) use linux::{analyze_authorized, AuthorizedRoot, resolve, protected, owned};
