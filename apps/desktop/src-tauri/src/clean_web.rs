//! Clean Web installation hints only. No browser profiles, data directories,
//! cookies, databases, process launches, URLs, network, or deletion APIs.
use serde::Serialize;

#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize)]
#[serde(rename_all="snake_case")]
pub(crate) enum BrowserId { Chrome, Edge, Firefox, Brave, Safari }
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize)]
#[serde(rename_all="snake_case")]
pub(crate) enum Detection { RegistrationFound, CandidateFileFound, NotFoundAtKnownLocations, Unverified, Unsupported }
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct BrowserHint { pub id:BrowserId, pub detection:Detection }
const BROWSERS:[BrowserId;5]=[BrowserId::Chrome,BrowserId::Edge,BrowserId::Firefox,BrowserId::Brave,BrowserId::Safari];
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Probe{Present,Missing,Unverified}

// A missing candidate never proves that an app is not installed.
fn classify(probes:impl IntoIterator<Item=Probe>,found:Detection)->Detection{
    let mut unknown=false;
    for probe in probes{
        match probe{Probe::Present=>return found,Probe::Missing=>{},Probe::Unverified=>unknown=true}
    }
    if unknown {Detection::Unverified} else {Detection::NotFoundAtKnownLocations}
}

#[cfg(target_os="linux")]
mod linux{
    use super::*;
    use rustix::{fd::OwnedFd,fs::{self,FileType,Mode,OFlags,ResolveFlags},io::Errno};
    use std::path::{Component,Path};

    // Fixed conventional system installation candidates (not user data).
    // No directory enumeration or PATH/home/profile search. Symlinked
    // wrappers, Snap/Flatpak, remote/mounted installs intentionally unverified.
    pub(super) fn candidates(id:BrowserId)->&'static [&'static str]{
        match id{
            BrowserId::Chrome=>&["opt/google/chrome/chrome","usr/bin/google-chrome-stable","usr/bin/google-chrome"],
            BrowserId::Edge=>&["opt/microsoft/msedge/msedge","usr/bin/microsoft-edge-stable","usr/bin/microsoft-edge"],
            BrowserId::Firefox=>&["usr/lib/firefox/firefox","usr/lib64/firefox/firefox","usr/lib/firefox-esr/firefox-esr","usr/bin/firefox","usr/bin/firefox-esr"],
            BrowserId::Brave=>&["opt/brave.com/brave/brave","usr/bin/brave-browser","usr/bin/brave-browser-stable"],
            BrowserId::Safari=>&[],
        }
    }
    fn local(root:&OwnedFd)->bool{
        // Conservative local filesystem allowlist used by the existing
        // read-only analyzers. Do not query a network root.
        fs::fstatfs(root).is_ok_and(|s|matches!(s.f_type as u64&0xffff_ffff,
            0xef53|0x58465342|0x9123683e|0xf2f52010|0x01021994|0x794c7630|0x858458f6))
    }
    pub(super) fn probe(root:&OwnedFd,relative:&str)->Probe{
        let path=Path::new(relative);
        if path.as_os_str().is_empty()||path.is_absolute()||path.components().any(|c|!matches!(c,Component::Normal(_))){return Probe::Unverified}
        let resolve=ResolveFlags::BENEATH|ResolveFlags::NO_SYMLINKS|ResolveFlags::NO_MAGICLINKS|ResolveFlags::NO_XDEV;
        // O_PATH only: never open executable content or follow a replaced link.
        let fd=match fs::openat2(root,path,OFlags::PATH|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty(),resolve){
            Ok(fd)=>fd,
            Err(Errno::NOENT)=>return Probe::Missing,
            Err(_)=>return Probe::Unverified,
        };
        match fs::fstat(&fd){
            Ok(st) if FileType::from_raw_mode(st.st_mode)==FileType::RegularFile&&st.st_mode&0o111!=0=>Probe::Present,
            _=>Probe::Unverified,
        }
    }
    pub(super) fn hints()->Vec<BrowserHint>{
        let root=fs::open("/",OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()).ok().filter(local);
        BROWSERS.into_iter().map(|id|{
            let detection=if id==BrowserId::Safari{Detection::Unsupported}
            else if let Some(ref root)=root{classify(candidates(id).iter().map(|path|probe(root,path)),Detection::CandidateFileFound)}
            else{Detection::Unverified};
            BrowserHint{id,detection}
        }).collect()
    }
}

#[cfg(windows)]
mod windows{
    use super::*;
    use windows_sys::Win32::{
        Foundation::{ERROR_SUCCESS,ERROR_FILE_NOT_FOUND,ERROR_PATH_NOT_FOUND},
        System::Registry::{HKEY,HKEY_CURRENT_USER,HKEY_LOCAL_MACHINE,RegOpenKeyExW,RegCloseKey,REG_OPTION_OPEN_LINK,KEY_QUERY_VALUE,KEY_WOW64_32KEY,KEY_WOW64_64KEY},
    };
    // Only the existence of exact App Paths registration keys is queried.
    // No registry values are read, no filename/command is exported, no
    // HKEY_USERS enumeration, no configuration changes or application launch.
    fn app_key(id:BrowserId)->Option<&'static str>{
        match id{BrowserId::Chrome=>Some("chrome.exe"),BrowserId::Edge=>Some("msedge.exe"),BrowserId::Firefox=>Some("firefox.exe"),BrowserId::Brave=>Some("brave.exe"),BrowserId::Safari=>None}
    }
    struct Key(HKEY);
    impl Drop for Key{fn drop(&mut self){unsafe{RegCloseKey(self.0);}}}
    fn probe(root:HKEY,view:u32,name:&str)->Probe{
        let mut current:Option<Key>=None;
        // Open each fixed component without following a registry-link
        // destination. No values are read from any component.
        for part in ["Software","Microsoft","Windows","CurrentVersion","App Paths",name]{
            let wide:Vec<u16>=part.encode_utf16().chain(std::iter::once(0)).collect();
            let base=current.as_ref().map_or(root,|key|key.0);
            let mut handle=std::ptr::null_mut();
            let status=unsafe{RegOpenKeyExW(base,wide.as_ptr(),REG_OPTION_OPEN_LINK,KEY_QUERY_VALUE|view,&mut handle)};
            if status==ERROR_FILE_NOT_FOUND||status==ERROR_PATH_NOT_FOUND{return Probe::Missing}
            if status!=ERROR_SUCCESS||handle.is_null(){return Probe::Unverified}
            current=Some(Key(handle));
        }
        Probe::Present
    }
    pub(super) fn hints()->Vec<BrowserHint>{
        BROWSERS.into_iter().map(|id|{
            let detection=if let Some(name)=app_key(id){
                // Local current-user registration and machine installation
                // registration available to this user; never another user's hive.
                let probes=[HKEY_CURRENT_USER,HKEY_LOCAL_MACHINE].into_iter().flat_map(|root|
                    [0,KEY_WOW64_32KEY,KEY_WOW64_64KEY].into_iter().map(move|view|probe(root,view,name)));
                classify(probes,Detection::RegistrationFound)
            }else{Detection::Unsupported};
            BrowserHint{id,detection}
        }).collect()
    }
}

pub(crate) fn detect()->Vec<BrowserHint>{
    #[cfg(target_os="linux")] {linux::hints()}
    #[cfg(windows)] {windows::hints()}
    #[cfg(not(any(target_os="linux",windows)))]
    {BROWSERS.into_iter().map(|id|BrowserHint{id,detection:Detection::Unsupported}).collect()}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn detection_is_only_a_hint(){
        assert_eq!(classify([Probe::Missing,Probe::Missing],Detection::CandidateFileFound),Detection::NotFoundAtKnownLocations);
        assert_eq!(classify([Probe::Missing,Probe::Unverified],Detection::CandidateFileFound),Detection::Unverified);
        assert_eq!(classify([Probe::Unverified,Probe::Present],Detection::RegistrationFound),Detection::RegistrationFound);
        assert_eq!(BROWSERS.len(),5);
        let hint=BrowserHint{id:BrowserId::Firefox,detection:Detection::CandidateFileFound};
        assert_eq!(serde_json::to_value(hint).unwrap(),serde_json::json!({"id":"firefox","detection":"candidate_file_found"}));
    }
    #[cfg(target_os="linux")]
    #[test]fn actual_descriptor_probe_only_checks_fixed_fixture_metadata(){
        use rustix::fs::{self,Mode,OFlags};
        use std::{fs as stdfs,os::unix::fs::{PermissionsExt,symlink}};
        let tmp=tempfile::tempdir().unwrap();
        let root_path=tmp.path();
        let root=fs::open(root_path,OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()).unwrap();
        let names=linux::candidates(BrowserId::Firefox);
        let real=root_path.join(names[0]);
        stdfs::create_dir_all(real.parent().unwrap()).unwrap();
        let secret=b"synthetic executable bytes (not ever read by detection)";
        stdfs::write(&real,secret).unwrap();
        stdfs::set_permissions(&real,stdfs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(linux::probe(&root,names[0]),Probe::Present);
        assert_eq!(stdfs::read(&real).unwrap(),secret);
        assert_eq!(linux::probe(&root,names[1]),Probe::Missing);
        let alias=root_path.join(names[2]);stdfs::create_dir_all(alias.parent().unwrap()).unwrap();
        symlink(&real,&alias).unwrap();assert_eq!(linux::probe(&root,names[2]),Probe::Unverified);
        let linkdir=root_path.join("opt");symlink(real.parent().unwrap(),&linkdir).unwrap();
        assert_eq!(linux::probe(&root,"opt/firefox"),Probe::Unverified);
        // Existing directory or non-executable regular file are not positive.
        assert_eq!(linux::probe(&root,"usr/lib/firefox"),Probe::Unverified);
        stdfs::set_permissions(&real,stdfs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(linux::probe(&root,names[0]),Probe::Unverified);
        assert_eq!(linux::probe(&root,"/etc/passwd"),Probe::Unverified);
        assert_eq!(linux::probe(&root,"../other"),Probe::Unverified);
        // Private-looking fixture stays untouched and is not enumerated.
        let fake_profile=root_path.join("user-data/History");
        stdfs::create_dir_all(fake_profile.parent().unwrap()).unwrap();stdfs::write(&fake_profile,b"private synthetic profile").unwrap();
        assert!(!linux::candidates(BrowserId::Firefox).iter().any(|p|p.contains("user-data")||p.contains("History")));
        assert_eq!(stdfs::read(fake_profile).unwrap(),b"private synthetic profile");
    }
}
