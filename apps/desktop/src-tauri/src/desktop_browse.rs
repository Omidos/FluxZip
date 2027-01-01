//! Ordinary, OS-mounted folders only: no device enumeration, mount, content read,
//! or filesystem-specific parser. The existing OS picker supplies the location.
use std::{fs, io, path::{Component, Path, PathBuf}, time::SystemTime};

pub(crate) struct Entry {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub(crate) struct Listing {
    pub directory: PathBuf,
    pub entries: Vec<Entry>,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn ordinary_absolute(path: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) { return false; }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        // Reject Win32 device namespaces and arbitrary verbatim device names;
        // normal local, UNC and canonicalized drive paths remain browseable.
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(_,_) | Prefix::VerbatimUNC(_,_))) { return false; }
    }
    true
}

fn ordinary_metadata(meta: &fs::Metadata) -> bool {
    // Preserve the existing read-only visibility of ordinary OS-managed files
    // (including cloud placeholders). Mutations separately reject reparse points.
    !meta.file_type().is_symlink() && (meta.is_dir() || meta.is_file())
}

pub(crate) fn read_directory(path: &Path) -> io::Result<Listing> {
    if !ordinary_absolute(path) { return Err(invalid("Choose an absolute folder in the system picker")); }
    let directory=path.canonicalize()?;
    if !ordinary_absolute(&directory) || directory.to_str().is_none() {
        return Err(invalid("Choose a supported folder path"));
    }
    let first=fs::symlink_metadata(&directory)?;
    if !first.is_dir() || !ordinary_metadata(&first) { return Err(invalid("Choose an ordinary folder")); }
    let mut entries=Vec::new();
    for item in fs::read_dir(&directory)? {
        // A disappearing/disconnected drive is an error, not an empty or
        // silently partial successful listing. Retry after reconnecting.
        let entry=item?;
        let meta=entry.metadata()?;
        if !ordinary_metadata(&meta) { continue; }
        let name=entry.file_name().into_string().map_err(|_|invalid("A filename cannot be represented in this file browser"))?;
        let path=entry.path().into_os_string().into_string().map_err(|_|invalid("A path cannot be represented in this file browser"))?;
        entries.push(Entry {path,name,is_dir:meta.is_dir(),size:if meta.is_file(){meta.len()}else{0},modified:meta.modified().ok()});
    }
    let last=fs::symlink_metadata(&directory)?;
    if !last.is_dir() || !ordinary_metadata(&last) { return Err(invalid("Folder unavailable; choose it again")); }
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        if (first.dev(),first.ino())!=(last.dev(),last.ino()) { return Err(invalid("Folder changed; choose it again")); }
    }
    // This is a listing, not a held-volume authorization. Subsequent actions
    // must continue to apply their own existing validation/confirmation.
    entries.sort_by_cached_key(|e|(!e.is_dir,e.name.to_lowercase()));
    Ok(Listing{directory,entries})
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            for i in 0..100u32 {
                let root=std::env::temp_dir().join(format!("fluxfiles-device-fixture-{}-{}-{}",std::process::id(),SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos(),i));
                match fs::create_dir(&root) {Ok(())=>return Self(root),Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>continue,Err(e)=>panic!("fixture: {e}")}
            }
            panic!("could not create fixture")
        }
    }
    impl Drop for Fixture {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}

    #[test]
    fn selected_folder_unicode_nested_bytes_and_metadata_unchanged() {
        let f=Fixture::new();let disk=f.0.join("External Å");fs::create_dir(&disk).unwrap();
        let folder=disk.join("Bilder");fs::create_dir(&folder).unwrap();let nested=folder.join("nested.txt");fs::write(&nested,b"nested").unwrap();
        let file=disk.join("Övning.txt");fs::write(&file,b"fixture bytes").unwrap();
        let before=fs::metadata(&file).unwrap();let folder_before=fs::metadata(&folder).unwrap();
        let got=read_directory(&disk).unwrap();assert_eq!(got.directory,disk.canonicalize().unwrap());
        assert_eq!(got.entries.iter().map(|e|e.name.as_str()).collect::<Vec<_>>(),["Bilder","Övning.txt"]);
        assert!(got.entries[0].is_dir);assert_eq!(got.entries[0].size,0);assert!(!got.entries[1].is_dir);assert_eq!(got.entries[1].size,13);
        assert_eq!(got.entries[1].modified,before.modified().ok());assert_eq!(Path::new(&got.entries[1].path),disk.canonicalize().unwrap().join("Övning.txt"));
        assert_eq!(fs::read(&file).unwrap(),b"fixture bytes");assert_eq!(fs::read(&nested).unwrap(),b"nested");
        assert_eq!(before.modified().ok(),fs::metadata(&file).unwrap().modified().ok());assert_eq!(folder_before.modified().ok(),fs::metadata(&folder).unwrap().modified().ok());
    }
    #[test]
    fn gone_and_non_directory_are_errors_not_empty_success() {
        let f=Fixture::new();let disk=f.0.join("connected");fs::create_dir(&disk).unwrap();
        assert!(read_directory(&disk).unwrap().entries.is_empty());fs::rename(&disk,f.0.join("detached")).unwrap();
        assert!(read_directory(&disk).is_err());let file=f.0.join("regular");fs::write(&file,b"x").unwrap();assert!(read_directory(&file).is_err());
        assert!(read_directory(Path::new("relative")).is_err());assert!(read_directory(&f.0.join("detached").join("..")).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn symlink_and_unrepresentable_names_never_become_wrong_paths() {
        use std::os::unix::{fs::symlink,ffi::OsStringExt};
        let f=Fixture::new();let disk=f.0.join("disk");fs::create_dir(&disk).unwrap();let outside=f.0.join("outside");fs::write(&outside,b"do not follow").unwrap();
        symlink(&outside,disk.join("link")).unwrap();assert!(read_directory(&disk).unwrap().entries.is_empty());
        let unsupported=std::ffi::OsString::from_vec(vec![b'x',0xff]);fs::write(disk.join(unsupported),b"x").unwrap();assert!(read_directory(&disk).is_err());
        assert_eq!(fs::read(&outside).unwrap(),b"do not follow");
    }
    #[cfg(windows)]
    #[test]
    fn device_namespace_is_rejected_without_opening_it() {
        assert!(!ordinary_absolute(Path::new(r"\\.\PhysicalDrive99")));
        assert!(!ordinary_absolute(Path::new(r"\\?\GLOBALROOT\Device\Harddisk0")));
        assert!(ordinary_absolute(Path::new(r"C:\fixture")));
        assert!(ordinary_absolute(Path::new(r"\\?\C:\fixture")));
    }
}
