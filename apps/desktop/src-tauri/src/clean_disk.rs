//! CleanDisk preview, Linux only until the other platforms have equally safe
//! directory-handle traversal. No deletion, file content reads, uploads, or logs.
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    relative_path: String,
    category: &'static str,
    age_days: u64,
    logical_bytes: String,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    protected: u32,
    recent: u32,
    other_type: u32,
    links_or_mounts: u32,
    inaccessible_or_changed: u32,
    unknown: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    scope: String,
    candidates: Vec<Candidate>,
    logical_candidate_bytes: String,
    examined: u32,
    skipped: Skipped,
    partial: bool,
    cancelled: bool,
    limit_reason: Option<&'static str>,
    deletion_supported: bool,
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use rustix::{
        fd::OwnedFd,
        fs::{self, Dir, FileType, Mode, OFlags, ResolveFlags, Stat},
        io::Errno,
        process::geteuid,
    };
    use std::{
        ffi::CString,
        path::{Component, Path, PathBuf},
        sync::atomic::{AtomicBool, Ordering},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    const MAX_ENTRIES: u32 = 12_000;
    const MAX_CANDIDATES: usize = 2_000;
    const MAX_DEPTH: usize = 24;
    const MAX_SECONDS: u64 = 5;
    const MIN_AGE_DAYS: u64 = 30;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum ScopeKind { Temporary, AppCache, AppLogs }

    /// The caller supplies only approved OS paths; the selection cannot become
    /// its own allowlist or use lexical traversal. No system-wide root.
    fn scope_for<'a>(selected: &Path, roots: &'a [(PathBuf, ScopeKind)]) -> Option<(&'a Path,ScopeKind)> {
        if !selected.is_absolute() || selected==Path::new("/tmp") || selected==Path::new("/var/tmp") || selected.components().any(|part| matches!(part, Component::ParentDir)) {
            return None;
        }
        let root = roots.iter()
            .filter(|(root, _)| root.is_absolute() && root != Path::new("/") && selected.starts_with(root))
            .max_by_key(|(root, _)| root.components().count())?;
        // Never start within a protected folder, including below an approved root.
        if selected.components().any(|p| match p {
            Component::Normal(name) => name.to_str().is_none_or(protected_name),
            _ => false,
        }) { return None }
        Some((&root.0,root.1))
    }

    fn protected_name(name: &str) -> bool {
        let n = name.to_lowercase();
        let exact = [
            ".git", ".ssh", ".gnupg", ".mozilla", "chrome", "chromium", "firefox", "brave",
            "edge", "safari", "documents", "downloads", "desktop", "pictures", "music",
            "videos", "trash", ".trash", "history", "cookies", "login data", "local storage",
            "userdata", "user data",
        ];
        exact.contains(&n.as_str()) || [
            "backup", "recovery", "restore", "onedrive", "dropbox", "nextcloud", "icloud",
            "google drive", "googledrive", "sync", "credential", "password", "keychain",
            "secret", "token", "session",
        ].iter().any(|word| n.contains(word))
        || [".lock", ".lck", ".part", ".partial", ".crdownload", ".download", ".journal", "-wal", "-shm"]
            .iter().any(|suffix| n.ends_with(suffix))
        || n.starts_with(".fluxzip") || n.starts_with(".fluxfiles")
    }

    fn category(name: &str, kind: ScopeKind) -> Option<&'static str> {
        let n = name.to_lowercase();
        if n.ends_with(".tmp") || n.ends_with(".temp") { return Some("temporary") }
        if kind == ScopeKind::AppCache && n.ends_with(".cache") { return Some("cache") }
        if kind == ScopeKind::AppLogs && n.ends_with(".log") { return Some("log") }
        // Unrecognized files, archives, documents, backups and media are never
        // candidates even when they happen to be inside a temporary folder.
        None
    }

    fn owned_private(stat: &Stat, uid: u32) -> bool {
        stat.st_uid == uid && stat.st_mode & 0o022 == 0
    }

    fn local_fs(fd: &OwnedFd) -> bool {
        // Linux UAPI linux/magic.h: ext4, xfs, btrfs, f2fs, tmpfs, overlayfs, ramfs.
        // Fail closed on network filesystems and unrecognized/FUSE mounts.
        fs::fstatfs(fd).is_ok_and(|s| matches!(s.f_type as u64 & 0xffff_ffff,
            0xef53 | 0x58465342 | 0x9123683e | 0xf2f52010 | 0x01021994 | 0x794c7630 | 0x858458f6))
    }

    fn open_root(path: &Path, approved: &Path, uid: u32) -> Result<OwnedFd, String> {
        if !path.is_absolute() || path.components().any(|part| matches!(part, Component::ParentDir)) {
            return Err("Choose an absolute approved folder.".into());
        }
        // Walk from / one component at a time; even a symlink ancestor cannot
        // redirect the explicitly chosen directory. O_PATH opens no content.
        let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut fd = fs::open("/", flags, Mode::empty()).map_err(|_| "Cannot open the selected location.")?;
        if !local_fs(&fd) { return Err("This filesystem is not approved for analysis.".into()) }
        for part in approved.components() {
            if let Component::Normal(name) = part {
                fd = fs::openat(&fd, name, flags, Mode::empty())
                    .map_err(|_| "The folder is unavailable or contains a symbolic link.")?;
                if !local_fs(&fd) { return Err("This filesystem is not approved for analysis.".into()) }
            }
        }
        // The approved OS root may itself be a legitimate mount (e.g. /tmp).
        // Once inside, no mount crossing is allowed, including an otherwise
        // locally owned bind mount pointing outside the approved root.
        let relative=path.strip_prefix(approved).map_err(|_| "Folder is outside the approved root.")?;
        let resolve=ResolveFlags::BENEATH|ResolveFlags::NO_SYMLINKS|ResolveFlags::NO_XDEV|ResolveFlags::NO_MAGICLINKS;
        for part in relative.components() {
            if let Component::Normal(name)=part {
                fd=fs::openat2(&fd,name,flags,Mode::empty(),resolve)
                    .map_err(|_| "Cannot safely open this subfolder (link, mount or unsupported kernel).")?;
                if !local_fs(&fd) { return Err("This filesystem is not approved for analysis.".into()) }
            }
        }
        let st=fs::fstat(&fd).map_err(|_| "Cannot verify folder ownership.")?;
        if !owned_private(&st,uid) { return Err("Choose an owned, non-shared subfolder; entire shared Temp is excluded.".into()) }
        // Directory handles, not path lookups. O_PATH is converted only for the
        // exact directory already verified above.
        let fd=fs::openat(&fd, ".", OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC, Mode::empty())
            .map_err(|_| "The selected folder is not readable.")?;
        Ok(fd)
    }

    struct Scan<'a> {
        result: ScanReport,
        total: u128,
        uid: u32,
        now: i64,
        kind: ScopeKind,
        cancel: &'a AtomicBool,
        started: Instant,
        max_entries: u32,
    }
    impl Scan<'_> {
        fn stopped(&mut self) -> bool {
            if self.cancel.load(Ordering::Acquire) {
                self.result.cancelled=true;
                self.result.partial=true;
                self.result.limit_reason=Some("cancelled");
            } else if self.result.examined>=self.max_entries {
                self.result.partial=true;
                self.result.limit_reason=Some("entry-limit");
            } else if self.started.elapsed()>=Duration::from_secs(MAX_SECONDS) {
                self.result.partial=true;
                self.result.limit_reason=Some("time-limit");
            } else if self.result.candidates.len()>=MAX_CANDIDATES {
                self.result.partial=true;
                self.result.limit_reason=Some("candidate-limit");
            }
            self.result.partial && self.result.limit_reason.is_some_and(|r| r!="depth-limit")
        }

        fn directory(&mut self, fd: &OwnedFd, prefix: &str, depth: usize) {
            if self.stopped() { return }
            if depth>=MAX_DEPTH {
                self.result.partial=true;
                self.result.limit_reason=Some("depth-limit");
                return;
            }
            let Ok(entries)=Dir::read_from(fd) else { self.result.skipped.inaccessible_or_changed+=1;return };
            // Count entries while collecting, not after. A huge single folder
            // cannot consume unbounded memory. Sort for deterministic complete scans.
            let mut names=Vec::<CString>::new();
            for entry in entries {
                if self.stopped() { return }
                let Ok(entry)=entry else {self.result.skipped.inaccessible_or_changed+=1;continue};
                let name=entry.file_name();
                if name.to_bytes()==b"." || name.to_bytes()==b".." {continue}
                self.result.examined+=1;
                names.push(name.to_owned());
            }
            names.sort_unstable_by(|a,b| a.as_bytes().cmp(b.as_bytes()));
            for name in names {
                if self.stopped() { return }
                let Ok(label)=name.to_str() else {self.result.skipped.unknown+=1;continue};
                if protected_name(label) { self.result.skipped.protected+=1;continue }
                let relative=if prefix.is_empty(){label.to_owned()}else{format!("{prefix}/{label}")};
                // Kernel enforcement: no links, magic links, mount/bind crossings
                // or traversal out of the verified directory. O_PATH never reads content.
                let flags=ResolveFlags::BENEATH|ResolveFlags::NO_SYMLINKS|ResolveFlags::NO_XDEV|ResolveFlags::NO_MAGICLINKS;
                let item=match fs::openat2(fd,name.as_c_str(),OFlags::PATH|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty(),flags) {
                    Ok(item)=>item,
                    Err(Errno::LOOP|Errno::XDEV)=>{self.result.skipped.links_or_mounts+=1;continue},
                    Err(Errno::NOSYS|Errno::INVAL)=>{self.result.partial=true;self.result.limit_reason=Some("kernel-no-safe-traversal");return},
                    Err(_)=>{self.result.skipped.inaccessible_or_changed+=1;continue},
                };
                let Ok(st)=fs::fstat(&item) else {self.result.skipped.inaccessible_or_changed+=1;continue};
                if FileType::from_raw_mode(st.st_mode)==FileType::Symlink {self.result.skipped.links_or_mounts+=1;continue}
                if !owned_private(&st,self.uid) {self.result.skipped.protected+=1;continue}
                match FileType::from_raw_mode(st.st_mode) {
                    FileType::Directory=>{
                        let dir=fs::openat(&item,".",OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty());
                        match dir {Ok(dir)=>self.directory(&dir,&relative,depth+1),Err(_)=>self.result.skipped.inaccessible_or_changed+=1}
                    },
                    FileType::RegularFile=>{
                        if st.st_nlink!=1 {self.result.skipped.links_or_mounts+=1;continue}
                        let Some(category)=category(label,self.kind) else {self.result.skipped.unknown+=1;continue};
                        // Exclude files recently modified or read. Linux atime
                        // may be disabled; no claim that an old file is closed.
                        let age=self.now.saturating_sub((st.st_atime as i64).max(st.st_mtime as i64));
                        if age < (MIN_AGE_DAYS*86400) as i64 {self.result.skipped.recent+=1;continue}
                        let Ok(bytes)=u64::try_from(st.st_size) else {self.result.skipped.unknown+=1;continue};
                        // Sparse/compressed/shared storage means logical sizes are
                        // not actual freed bytes; UI explicitly labels this.
                        self.total+=u128::from(bytes);
                        self.result.candidates.push(Candidate{relative_path:relative,category,age_days:age as u64/86400,logical_bytes:bytes.to_string()});
                    },
                    _=>self.result.skipped.other_type+=1,
                }
            }
        }
    }

    pub(crate) struct AuthorizedCleanRoot { scope:String, kind:ScopeKind, approved:PathBuf, fd:OwnedFd }
    impl AuthorizedCleanRoot {
        pub(crate) fn pick(selected:&Path,roots:&[(PathBuf,ScopeKind)])->Result<Self,String>{
            let (approved,kind)=scope_for(selected,roots).ok_or("Select an approved current-user Temp, FluxFiles cache or FluxFiles log subfolder.")?;
            let scope=selected.to_str().ok_or("Folder path is not representable.")?.to_owned();
            let uid=geteuid().as_raw();if uid==0{return Err("Do not run CleanDisk elevated.".into())}
            let fd=open_root(selected,approved,uid)?;
            Ok(Self{scope,kind,approved:approved.to_owned(),fd})
        }
        pub(crate) fn display(&self)->&str{&self.scope}
    }
    pub(crate) fn analyze_authorized(root:AuthorizedCleanRoot,cancel:&AtomicBool)->Result<ScanReport,String>{
        let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"Invalid system time.")?.as_secs();
        run_authorized(root,cancel,now as i64,MAX_ENTRIES)
    }
    #[cfg(test)]
    fn analyze(selected:&Path, roots:&[(PathBuf,ScopeKind)],cancel:&AtomicBool)->Result<ScanReport,String>{analyze_authorized(AuthorizedCleanRoot::pick(selected,roots)?,cancel)}
    #[cfg(test)]
    fn run(selected:&Path,roots:&[(PathBuf,ScopeKind)],cancel:&AtomicBool,now:i64,max_entries:u32)->Result<ScanReport,String>{
        run_authorized(AuthorizedCleanRoot::pick(selected,roots)?,cancel,now,max_entries)
    }
    fn run_authorized(root:AuthorizedCleanRoot,cancel:&AtomicBool,now:i64,max_entries:u32)->Result<ScanReport,String>{
        let uid=geteuid().as_raw();if uid==0{return Err("Do not run CleanDisk elevated.".into())}
        let reopened=open_root(Path::new(&root.scope),&root.approved,uid)?;
        let a=fs::fstat(&root.fd).map_err(|_|"Selection changed.")?;let b=fs::fstat(&reopened).map_err(|_|"Selection changed.")?;
        if a.st_dev!=b.st_dev||a.st_ino!=b.st_ino{return Err("Selection changed.".into())}
        let AuthorizedCleanRoot{scope,kind,fd,..}=root;
        let mut scan=Scan{
            result:ScanReport{scope,candidates:vec![],logical_candidate_bytes:"0".into(),examined:0,skipped:Skipped::default(),partial:false,cancelled:false,limit_reason:None,deletion_supported:false},
            total:0,uid,now,kind,cancel,started:Instant::now(),max_entries,
        };
        if !scan.stopped() {
            scan.directory(&fd,"",0);
        }
        if scan.result.skipped.inaccessible_or_changed>0 && !scan.result.partial {
            scan.result.partial=true;
            scan.result.limit_reason=Some("some-unreadable");
        }
        scan.result.candidates.sort_unstable_by(|a,b|a.relative_path.cmp(&b.relative_path));
        scan.result.logical_candidate_bytes=scan.total.to_string();
        Ok(scan.result)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::{fs as stdfs,fs::{File,FileTimes},os::unix::fs::{symlink,PermissionsExt}};
        fn old_file(path:&Path,bytes:&[u8]) {
            stdfs::write(path,bytes).unwrap();
            let old=SystemTime::now()-Duration::from_secs(60*86400);
            File::options().write(true).open(path).unwrap().set_times(FileTimes::new().set_modified(old).set_accessed(old)).unwrap();
        }
        fn fixture() -> tempfile::TempDir {
            tempfile::Builder::new().prefix("cleanup-test-").tempdir_in("/tmp").unwrap()
        }
        fn run_fixture(dir:&Path,kind:ScopeKind,cancel:&AtomicBool,limit:u32)->ScanReport {
            let now=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
            run(dir,&[(dir.to_owned(),kind)],cancel,now,limit).unwrap()
        }
        #[test]
        fn deterministic_actual_totals_and_protected_entries() {
            let dir=fixture();let root=dir.path();
            old_file(&root.join("Å.tmp"),b"1234");
            old_file(&root.join("z.temp"),b"12345");
            stdfs::write(root.join("recent.tmp"),b"active").unwrap();
            old_file(&root.join("manual.pdf"),b"document");
            stdfs::create_dir(root.join("backup")).unwrap();
            old_file(&root.join("backup/older.tmp"),b"backup");
            old_file(&root.join("locked.lock"),b"lock");
            let outside=fixture();
            old_file(&outside.path().join("elsewhere.tmp"),b"secret");
            symlink(outside.path(),root.join("link")).unwrap();
            symlink(outside.path().join("elsewhere.tmp"),root.join("linked.tmp")).unwrap();
            old_file(&root.join("linked-hard.tmp"),b"hard");
            stdfs::hard_link(root.join("linked-hard.tmp"),root.join("hard-alias.tmp")).unwrap();
            let result=run_fixture(root,ScopeKind::Temporary,&AtomicBool::new(false),MAX_ENTRIES);
            assert!(!result.partial);
            assert_eq!(result.candidates.iter().map(|x|x.relative_path.as_str()).collect::<Vec<_>>(),["z.temp","Å.tmp"]);
            assert_eq!(result.logical_candidate_bytes,"9");
            assert_eq!(result.skipped.recent,1);
            assert_eq!(result.skipped.protected,2);
            assert_eq!(result.skipped.links_or_mounts,4);
            assert_eq!(result.skipped.unknown,1);
            assert!(!result.deletion_supported);
            assert_eq!(stdfs::read(outside.path().join("elsewhere.tmp")).unwrap(),b"secret");
            assert_eq!(stdfs::read(root.join("Å.tmp")).unwrap(),b"1234");
        }
        #[test]
        fn categories_are_narrow_and_cancellation_returns_no_candidates() {
            let dir=fixture();let root=dir.path();
            old_file(&root.join("old.log"),b"log");
            old_file(&root.join("old.cache"),b"cache");
            assert_eq!(run_fixture(root,ScopeKind::AppLogs,&AtomicBool::new(false),MAX_ENTRIES).logical_candidate_bytes,"3");
            assert_eq!(run_fixture(root,ScopeKind::AppCache,&AtomicBool::new(false),MAX_ENTRIES).logical_candidate_bytes,"5");
            let r=run_fixture(root,ScopeKind::Temporary,&AtomicBool::new(true),MAX_ENTRIES);
            assert!(r.cancelled&&r.partial&&r.candidates.is_empty());
        }
        #[test]
        fn bound_and_denied_paths_are_safe() {
            let dir=fixture();let root=dir.path();
            for i in 0..30 {old_file(&root.join(format!("{i}.tmp")),b"1")}
            let result=run_fixture(root,ScopeKind::Temporary,&AtomicBool::new(false),5);
            assert!(result.partial&&result.examined<=5);
            assert_eq!(result.limit_reason,Some("entry-limit"));
            let denied=root.join("denied");
            stdfs::create_dir(&denied).unwrap();
            old_file(&denied.join("x.tmp"),b"1");
            stdfs::set_permissions(&denied,stdfs::Permissions::from_mode(0)).unwrap();
            let r=run_fixture(root,ScopeKind::Temporary,&AtomicBool::new(false),MAX_ENTRIES);
            assert_eq!(stdfs::metadata(&denied).unwrap().permissions().mode()&0o777,0);
            stdfs::set_permissions(&denied,stdfs::Permissions::from_mode(0o700)).unwrap();
            assert!(r.skipped.inaccessible_or_changed>=1);
            assert!(r.candidates.iter().all(|c|!c.relative_path.starts_with("denied")));
            assert!(scope_for(&root.join("../outside"),&[(root.to_owned(),ScopeKind::Temporary)]).is_none());
        }
        #[test]
        fn changed_file_is_not_a_candidate_on_subsequent_preview() {
            let dir=fixture();let root=dir.path();let path=root.join("old.tmp");
            old_file(&path,b"old");
            assert_eq!(run_fixture(root,ScopeKind::Temporary,&AtomicBool::new(false),MAX_ENTRIES).logical_candidate_bytes,"3");
            stdfs::write(&path,b"changed afterwards").unwrap();
            let next=run_fixture(root,ScopeKind::Temporary,&AtomicBool::new(false),MAX_ENTRIES);
            assert!(next.candidates.is_empty());
            assert_eq!(next.skipped.recent,1);
            assert_eq!(stdfs::read(path).unwrap(),b"changed afterwards");
            assert!(!next.deletion_supported);
        }
        #[test]
        fn consumed_consent_runs_exact_pinned_folder_once(){
            let dir=fixture();let child=dir.path().join("chosen");stdfs::create_dir(&child).unwrap();
            let file=child.join("old.tmp");old_file(&file,b"test");
            let mut session=crate::duplicate_consent::Selection::<AuthorizedCleanRoot>::default();
            let t=session.begin("main").unwrap();let id=session.start("main",&t,0).unwrap();
            session.finish("main",&t,0,id,Some(AuthorizedCleanRoot::pick(&child,&[(dir.path().to_owned(),ScopeKind::Temporary)]).unwrap())).unwrap();
            let roots=session.consume("main",&t).unwrap();
            let result=analyze_authorized(roots.into_iter().next().unwrap(),&AtomicBool::new(false)).unwrap();
            assert_eq!(result.logical_candidate_bytes,"4");assert!(!result.deletion_supported);
            assert!(session.consume("main",&t).is_err());assert_eq!(stdfs::read(file).unwrap(),b"test");
        }
        #[test]
        fn replaced_native_selection_rejected(){let dir=fixture();let child=dir.path().join("chosen");stdfs::create_dir(&child).unwrap();let root=AuthorizedCleanRoot::pick(&child,&[(dir.path().to_owned(),ScopeKind::Temporary)]).unwrap();stdfs::rename(&child,dir.path().join("old")).unwrap();stdfs::create_dir(&child).unwrap();assert!(analyze_authorized(root,&AtomicBool::new(false)).is_err());}
        #[test]
        fn selected_root_symlink_or_shared_root_is_rejected() {
            let dir=fixture();let other=fixture();
            let link=dir.path().join("alias");
            symlink(other.path(),&link).unwrap();
            assert!(analyze(&link,&[(dir.path().to_owned(),ScopeKind::Temporary)],&AtomicBool::new(false)).is_err());
            assert!(scope_for(Path::new("/tmp"),&[(PathBuf::from("/tmp"),ScopeKind::Temporary)]).is_none());
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) use linux::{analyze_authorized, AuthorizedCleanRoot, ScopeKind};
