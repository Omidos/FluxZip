//! Direct filesystem operations. No archive member name is accepted as a local path.
use crate::archive_files::{leaf, metadata, ordinary, unique_name};
use fluxzip_core::{ArchiveError, CancelToken, Result};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};

fn invalid(message: &str) -> ArchiveError {
    ArchiveError::InvalidInput(message.into())
}

fn io_at(error: io::Error, path: &Path) -> ArchiveError {
    if error.kind() == io::ErrorKind::AlreadyExists {
        ArchiveError::AlreadyExists(path.display().to_string())
    } else {
        error.into()
    }
}

fn safe_absolute(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || path.components().any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(invalid("Choose an absolute local path"));
    }
    Ok(())
}

fn is_link(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions, mount points, symbolic links and other reparse points.
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

fn safe_ancestors(path: &Path) -> Result<()> {
    safe_absolute(path)?;
    let path: PathBuf = path.components().collect();
    for ancestor in path.ancestors().skip(1).filter(|p| p.is_absolute()) {
        let m = fs::symlink_metadata(ancestor)?;
        if is_link(&m) || !m.is_dir() {
            return Err(invalid("Links and non-directory path components are not supported"));
        }
    }
    Ok(())
}

pub(crate) fn checked(path: &Path) -> Result<fs::Metadata> {
    safe_ancestors(path)?;
    // A trailing separator or "/." can make lstat follow a terminal symlink.
    // Strip those syntactic components for the check; never resolve "..".
    let normalized: PathBuf = path.components().collect();
    let m = fs::symlink_metadata(normalized)?;
    if is_link(&m) || !(m.is_dir() || ordinary(&m)) {
        return Err(invalid("Links and special files are not supported"));
    }
    Ok(m)
}

fn valid_dir(path: &Path) -> Result<PathBuf> {
    if !checked(path)?.is_dir() {
        return Err(invalid("Choose a folder"));
    }
    let dir = path.canonicalize()?;
    checked(&dir)?;
    Ok(dir)
}

fn non_root(path: &Path) -> Result<()> {
    if path.file_name().is_none() {
        return Err(invalid("Cannot operate on a filesystem root"));
    }
    Ok(())
}

fn local_name(name: &str) -> Result<&str> {
    leaf(name)?;
    #[cfg(windows)]
    {
        let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
        if name.contains(['<', '>', '"', '|', '?', '*'])
            || name.chars().any(|c| c < ' ')
            || matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX")
            || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit())
        {
            return Err(invalid("Choose a valid Windows file name"));
        }
    }
    Ok(name)
}

// std::fs::rename overwrites existing entries on Unix and may overwrite on Windows.
// Never emulate no-clobber with an exists() check followed by plain rename.
#[cfg(target_os = "linux")]
fn rename_noclobber(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    unsafe extern "C" {
        fn renameat2(oldfd: i32, old: *const std::ffi::c_char, newfd: i32, new: *const std::ffi::c_char, flags: u32) -> i32;
    }
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    let result = unsafe { renameat2(-100, from.as_ptr(), -100, to.as_ptr(), 1) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(target_os = "android")]
fn rename_noclobber(from: &Path, to: &Path) -> io::Result<()> {
    // Android's public libc renameat2 symbol depends on API level; use the Linux
    // syscall for the Android architectures instead of forcing an API 30 link.
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    use std::ffi::c_long;
    unsafe extern "C" { fn syscall(number: c_long, ...) -> c_long; }
    #[cfg(target_arch="aarch64")] const RENAMEAT2: c_long = 276;
    #[cfg(target_arch="arm")] const RENAMEAT2: c_long = 382;
    #[cfg(target_arch="x86_64")] const RENAMEAT2: c_long = 316;
    #[cfg(target_arch="x86")] const RENAMEAT2: c_long = 353;
    #[cfg(target_arch="riscv64")] const RENAMEAT2: c_long = 276;
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    let result = unsafe { syscall(RENAMEAT2, -100i32, from.as_ptr(), -100i32, to.as_ptr(), 1u32) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(target_os = "macos")]
fn rename_noclobber(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    unsafe extern "C" {
        fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: u32) -> i32;
    }
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    let result = unsafe { renamex_np(from.as_ptr(), to.as_ptr(), 0x0000_0004) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(windows)]
fn rename_noclobber(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "Kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // MOVEFILE_WRITE_THROUGH only: no REPLACE_EXISTING and no COPY_ALLOWED.
    let result = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0x8) };
    if result != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(not(any(target_os="linux", target_os="android", target_os="macos", windows)))]
fn rename_noclobber(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "Atomic no-clobber rename is unavailable"))
}

fn cross_device(error: &io::Error) -> bool {
    #[cfg(windows)]
    { error.raw_os_error() == Some(17) } // ERROR_NOT_SAME_DEVICE
    #[cfg(not(windows))]
    { error.raw_os_error() == Some(18) } // EXDEV on Linux, Android and macOS
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Fingerprint {
    directory: bool,
    size: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(windows)]
    created: u64,
}

fn fingerprint(m: &fs::Metadata) -> Fingerprint {
    #[cfg(unix)] use std::os::unix::fs::MetadataExt;
    #[cfg(windows)] use std::os::windows::fs::MetadataExt;
    Fingerprint {
        directory: m.is_dir(),
        size: if m.is_dir() { 0 } else { m.len() },
        modified: m.modified().ok(),
        #[cfg(unix)] device: m.dev(),
        #[cfg(unix)] inode: m.ino(),
        #[cfg(windows)] created: m.creation_time(),
    }
}

fn same_file(before: &fs::Metadata, after: &fs::Metadata) -> bool {
    fingerprint(before) == fingerprint(after)
}

fn ensure_not_changed(path: &Path, before: &fs::Metadata) -> Result<()> {
    if !same_file(before, &checked(path)?) {
        return Err(invalid("Source changed during operation; try again"));
    }
    Ok(())
}

fn check_cancel(cancel: &CancelToken) -> Result<()> {
    if cancel.is_cancelled() { Err(ArchiveError::Cancelled) } else { Ok(()) }
}

pub type FileProgress<'a> = &'a (dyn Fn(u64, u64) + Send + Sync);

struct Progress<'a> {
    cancel: &'a CancelToken,
    callback: Option<FileProgress<'a>>,
    done: u64,
    total: u64,
}

impl Progress<'_> {
    fn check(&self) -> Result<()> { check_cancel(self.cancel) }
    fn advance(&mut self, n: u64) {
        self.done = self.done.saturating_add(n);
        if let Some(callback) = self.callback { callback(self.done, self.total); }
    }
    fn complete(&mut self) {
        self.done = self.total;
        if let Some(callback) = self.callback { callback(self.done, self.total); }
    }
}

pub fn create(parent: &Path, name: &str, directory: bool) -> Result<PathBuf> {
    let path = valid_dir(parent)?.join(local_name(name)?);
    let result = if directory { fs::create_dir(&path) } else { fs::File::create_new(&path).map(|_| ()) };
    result.map_err(|e| io_at(e, &path))?;
    Ok(path)
}

fn copy_to_file(src: &Path, target: &mut fs::File, progress: &mut Progress<'_>) -> Result<()> {
    progress.check()?;
    let before = checked(src)?;
    if !ordinary(&before) {
        return Err(invalid("Choose a regular file"));
    }
    let mut source = fs::File::open(src)?;
    let opened = source.metadata()?;
    if !ordinary(&opened) || !same_file(&before, &opened) {
        return Err(invalid("Source changed before copy; try again"));
    }
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        progress.check()?;
        let n = source.read(&mut buf)?;
        if n == 0 { break; }
        target.write_all(&buf[..n])?;
        total = total.saturating_add(n as u64);
        progress.advance(n as u64);
    }
    if total != before.len() || !same_file(&before, &source.metadata()?) {
        return Err(invalid("Source changed during copy; try again"));
    }
    ensure_not_changed(src, &before)?;
    // Preserve normal Unix permissions (but not potentially privileged set-ID
    // bits or ownership), and the last modification time of copied files.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        target.set_permissions(fs::Permissions::from_mode(before.permissions().mode() & 0o777))?;
    }
    if let Ok(modified) = before.modified() {
        target.set_times(fs::FileTimes::new().set_modified(modified))?;
    }
    target.sync_all()?;
    progress.check()?;
    Ok(())
}

fn stage_file(src: &Path, parent: &Path, progress: &mut Progress<'_>) -> Result<NamedTempFile> {
    let mut temp = NamedTempFile::new_in(parent)?;
    copy_to_file(src, temp.as_file_mut(), progress)?;
    Ok(temp)
}

fn publish_file(temp: NamedTempFile, dest: &Path, replace: bool) -> Result<()> {
    safe_ancestors(dest)?;
    if replace {
        if let Some(m) = metadata(dest)? {
            if !ordinary(&m) || is_link(&m) {
                return Err(invalid("Cannot replace a directory, link or special file"));
            }
            // Withdraw the explicitly selected existing file to a durable
            // private recovery slot. If publication fails or the name was
            // changed by another process, restore/retain the original safely.
            let before = checked(dest)?;
            let held = quarantine(dest, ".fluxzip-replace-")?;
            let payload = held.join("payload");
            if let Err(e) = ensure_not_changed(&payload, &before) {
                return Err(rollback(held, dest, e));
            }
            if let Err(e) = temp.persist_noclobber(dest) {
                return Err(rollback(held, dest, io_at(e.error, dest)));
            }
            if let Err(e) = ensure_not_changed(&payload, &before) {
                return Err(retain_quarantine(held, format!("Replacement published at {}; {e}", dest.display())));
            }
            return remove_quarantined(held, false);
        }
    }
    // Even an explicitly requested replace must not clobber a previously absent
    // entry created by a concurrent operation.
    temp.persist_noclobber(dest).map_err(|e| io_at(e.error, dest))?;
    Ok(())
}

type TreeSnapshot = BTreeMap<PathBuf, Fingerprint>;

fn snapshot(path: &Path, cancel: &CancelToken) -> Result<TreeSnapshot> {
    let root = checked(path)?;
    if !root.is_dir() { return Err(invalid("Choose a folder")); }
    let mut entries = BTreeMap::new();
    for item in walkdir::WalkDir::new(path).follow_links(false) {
        check_cancel(cancel)?;
        let item = item.map_err(|e| ArchiveError::Other(e.to_string()))?;
        let p = item.path();
        let m = checked(p)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if m.dev() != root.dev() {
                return Err(invalid("Nested mounted filesystems are not supported"));
            }
        }
        let rel = p.strip_prefix(path).map_err(|_| invalid("Invalid source entry"))?;
        entries.insert(rel.to_path_buf(), fingerprint(&m));
    }
    Ok(entries)
}

fn verify_snapshot(path: &Path, expected: &TreeSnapshot, cancel: &CancelToken) -> Result<()> {
    if snapshot(path, cancel)? != *expected {
        return Err(invalid("Source folder changed during operation; try again"));
    }
    Ok(())
}

#[cfg(unix)]
fn copy_directory_mode(src: &Path, target: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Keep source group/other access bits, but retain owner access so staging
    // can be interrupted and cleaned even when the source is read-only.
    let mode = checked(src)?.permissions().mode() & 0o777;
    fs::set_permissions(target, fs::Permissions::from_mode(mode | 0o700))?;
    Ok(())
}

fn stage_tree(src: &Path, parent: &Path, expected: &TreeSnapshot, progress: &mut Progress<'_>) -> Result<TempDir> {
    let staging = tempfile::Builder::new().prefix(".fluxzip-copy-").tempdir_in(parent)?;
    let payload = staging.path().join("payload");
    fs::create_dir(&payload)?;
    #[cfg(unix)]
    copy_directory_mode(src, &payload)?;
    // BTreeMap orders a parent path before its descendants.
    for (rel, stamp) in expected {
        progress.check()?;
        let source = src.join(rel);
        if fingerprint(&checked(&source)?) != *stamp {
            return Err(invalid("Source entry changed during copy; try again"));
        }
        if rel.as_os_str().is_empty() { continue; }
        let target = payload.join(rel);
        if stamp.directory {
            fs::create_dir(&target)?;
            #[cfg(unix)]
            copy_directory_mode(&source, &target)?;
        } else {
            let mut file = fs::File::create_new(&target)?;
            copy_to_file(&source, &mut file, progress)?;
        }
    }
    verify_snapshot(src, expected, progress.cancel)?;
    Ok(staging)
}

fn publish_tree(staging: &TempDir, dest: &Path) -> Result<()> {
    safe_ancestors(dest)?;
    rename_noclobber(&staging.path().join("payload"), dest).map_err(|e| io_at(e, dest))
}

/// Private sibling quarantine: a single atomic rename withdraws the source
/// without copying or erasing anything. If rollback fails, persist the folder
/// and report its exact path rather than silently deleting it.
fn quarantine(source: &Path, prefix: &str) -> Result<PathBuf> {
    let parent = source.parent().ok_or_else(|| invalid("Choose a file or folder"))?;
    valid_dir(parent)?;
    let quarantine = tempfile::Builder::new().prefix(prefix).tempdir_in(parent)?;
    // Disable the TempDir destructor before moving source data. A panic or
    // process interruption can leave a hidden recovery folder, but must never
    // erase the only source copy.
    let quarantine = quarantine.keep();
    if let Err(error) = rename_noclobber(source, &quarantine.join("payload")) {
        let _ = fs::remove_dir(&quarantine);
        return Err(io_at(error, source));
    }
    Ok(quarantine)
}

fn retain_quarantine(quarantine: PathBuf, message: impl std::fmt::Display) -> ArchiveError {
    let preserved = quarantine.join("payload");
    ArchiveError::Other(format!("{message}. Source data retained at {}", preserved.display()))
}

fn rollback(quarantine: PathBuf, source: &Path, error: ArchiveError) -> ArchiveError {
    let restored = safe_ancestors(source)
        .and_then(|_| rename_noclobber(&quarantine.join("payload"), source).map_err(|e| io_at(e, source)));
    match restored {
        Ok(()) => { let _ = fs::remove_dir(&quarantine); error },
        Err(rollback) => retain_quarantine(quarantine, format!("{error}; could not restore original name ({rollback})")),
    }
}

fn remove_quarantined(quarantine: PathBuf, directory: bool) -> Result<()> {
    let payload = quarantine.join("payload");
    let removed = if directory { fs::remove_dir_all(&payload) } else { fs::remove_file(&payload) };
    if let Err(e) = removed {
        // No destructor may retry irreversible cleanup implicitly.
        return Err(retain_quarantine(quarantine, e));
    }
    let _ = fs::remove_dir(&quarantine);
    Ok(())
}

fn move_tree_cross_device(source: &Path, target: &Path, expected: &TreeSnapshot, progress: &mut Progress<'_>) -> Result<()> {
    let parent = target.parent().ok_or_else(|| invalid("Choose a destination folder"))?;
    let staging = stage_tree(source, parent, expected, progress)?;
    progress.check()?;
    verify_snapshot(source, expected, progress.cancel)?;
    let held = quarantine(source, ".fluxzip-move-")?;
    let payload = held.join("payload");
    if let Err(e) = verify_snapshot(&payload, expected, progress.cancel).and_then(|_| progress.check()) {
        return Err(rollback(held, source, e));
    }
    if let Err(e) = publish_tree(&staging, target) {
        return Err(rollback(held, source, e));
    }
    // A concurrent writer may have retained a file handle after relocation.
    // In that case preserve the original tree instead of deleting it.
    if let Err(e) = verify_snapshot(&payload, expected, &CancelToken::new()) {
        return Err(retain_quarantine(held, format!("Destination published at {}; {e}", target.display())));
    }
    remove_quarantined(held, true)
}

fn move_file_staged(source: &Path, target: &Path, replace: bool, expected: &fs::Metadata, progress: &mut Progress<'_>) -> Result<()> {
    let parent = target.parent().ok_or_else(|| invalid("Choose a destination folder"))?;
    let staging = stage_file(source, parent, progress)?;
    ensure_not_changed(source, expected)?;
    progress.check()?;
    let held = quarantine(source, ".fluxzip-move-")?;
    let payload = held.join("payload");
    if let Err(e) = ensure_not_changed(&payload, expected).and_then(|_| progress.check()) {
        return Err(rollback(held, source, e));
    }
    if let Err(e) = publish_file(staging, target, replace) {
        return Err(rollback(held, source, e));
    }
    if let Err(e) = ensure_not_changed(&payload, expected) {
        return Err(retain_quarantine(held, format!("Destination published at {}; {e}", target.display())));
    }
    remove_quarantined(held, false)
}

pub fn transfer(src: &Path, parent: &Path, new_name: Option<&str>, moving: bool, policy: &str) -> Result<Option<PathBuf>> {
    transfer_with_progress(src, parent, new_name, moving, policy, &CancelToken::new(), None)
}

/// Copy or move with cooperative cancellation and byte progress. No cancellation
/// is observed once the final destination has been published: completion then
/// either succeeds or reports the preserved source path on cleanup failure.
pub fn transfer_with_progress(
    src: &Path,
    parent: &Path,
    new_name: Option<&str>,
    moving: bool,
    policy: &str,
    cancel: &CancelToken,
    callback: Option<FileProgress<'_>>,
) -> Result<Option<PathBuf>> {
    check_cancel(cancel)?;
    if !matches!(policy, "error" | "skip" | "keep_both" | "replace") {
        return Err(invalid("Unknown conflict policy"));
    }
    let m = checked(src)?;
    non_root(src)?;
    let source = src.canonicalize()?;
    let target_dir = valid_dir(parent)?;
    let raw = src.file_name().and_then(|v| v.to_str()).ok_or_else(|| invalid("Choose a non-root UTF-8 path"))?;
    let name = local_name(new_name.unwrap_or(raw))?;
    let mut target = target_dir.join(name);
    if m.is_dir() && target_dir.starts_with(&source) {
        return Err(invalid("Cannot copy or move a folder into itself"));
    }
    if target == source {
        if moving { return Ok(Some(source)); }
        if policy != "keep_both" { return Err(ArchiveError::AlreadyExists(target.display().to_string())); }
    }
    // Reject a destination alias of the source tree on case-insensitive
    // filesystems as well; do not normalize user filenames ourselves.
    if m.is_dir() && target.exists() && target.canonicalize().is_ok_and(|p| p == source) && moving {
        return Err(ArchiveError::AlreadyExists(target.display().to_string()));
    }
    let existing = metadata(&target)?;
    let replace = if existing.is_some() {
        match policy {
            "skip" => return Ok(None),
            "keep_both" => {
                let unique = unique_name(name, |n| Ok(metadata(&target_dir.join(n))?.is_some()))?;
                target = target_dir.join(local_name(&unique)?);
                false
            }
            "replace" if !m.is_dir() && existing.as_ref().is_some_and(|meta| ordinary(meta) && !is_link(meta)) => true,
            _ => return Err(ArchiveError::AlreadyExists(target.display().to_string())),
        }
    } else { false };

    // Preflight even same-filesystem directory moves to avoid moving symlink
    // or reparse-point trees. Atomic rename then preserves all data and metadata.
    let tree = if m.is_dir() { Some(snapshot(&source, cancel)?) } else { None };
    let total = tree.as_ref().map(|t| t.values().fold(0u64, |sum, s| sum.saturating_add(s.size))).unwrap_or(m.len());
    let mut progress = Progress { cancel, callback, done: 0, total };
    if let Some(cb) = callback { cb(0, total); }
    progress.check()?;

    if moving && !replace {
        ensure_not_changed(&source, &m)?;
        if let Some(expected) = &tree { verify_snapshot(&source, expected, cancel)?; }
        match rename_noclobber(&source, &target) {
            Ok(()) => { progress.complete(); return Ok(Some(target)); }
            Err(e) if cross_device(&e) => {}
            Err(e) => return Err(io_at(e, &target)),
        }
    }
    if let Some(expected) = tree {
        if moving {
            move_tree_cross_device(&source, &target, &expected, &mut progress)?;
        } else {
            let staging = stage_tree(&source, &target_dir, &expected, &mut progress)?;
            progress.check()?;
            publish_tree(&staging, &target)?;
        }
    } else if moving {
        move_file_staged(&source, &target, replace, &m, &mut progress)?;
    } else {
        let staging = stage_file(&source, &target_dir, &mut progress)?;
        progress.check()?;
        publish_file(staging, &target, replace)?;
    }
    progress.complete();
    Ok(Some(target))
}

/// Without affirmative recursive-delete confirmation, refuse nonempty folders.
pub fn delete_file(path: &Path) -> Result<()> {
    let m = checked(path)?;
    non_root(path)?;
    if m.is_dir() { fs::remove_dir(path)?; } else { fs::remove_file(path)?; }
    Ok(())
}

// Android shared storage is implemented through MediaProvider/FUSE. Moving a
// directory to a hidden quarantine path can alter the visible directory tree
// or its metadata even when the provider has not changed its contents. For
// confirmed deletions on that platform, keep the original paths and remove
// only entries in a fully validated snapshot, from leaves to root.
#[cfg(any(target_os = "android", test))]
fn same_directory_identity(m: &fs::Metadata, expected: &Fingerprint) -> bool {
    if !m.is_dir() || !expected.directory { return false; }
    let mut current = fingerprint(m);
    // Removing a child legitimately changes its parent's modification time.
    current.modified = expected.modified;
    current == *expected
}

#[cfg(any(target_os = "android", test))]
fn delete_snapshot_entries(path: &Path, expected: &TreeSnapshot) -> Result<()> {
    let mut removed = 0usize;
    for (rel, stamp) in expected.iter().rev() {
        let absolute = path.join(rel);
        let result = (|| -> Result<()> {
            // Validate every original parent, not merely the leaf. Never
            // traverse a replaced directory, symlink or unlisted mount.
            for ancestor in rel.ancestors().skip(1) {
                let parent = expected.get(ancestor).ok_or_else(|| invalid("Source folder changed during operation; try again"))?;
                if !same_directory_identity(&checked(&path.join(ancestor))?, parent) {
                    return Err(invalid("Source folder changed during operation; try again"));
                }
            }
            let current = checked(&absolute)?;
            if stamp.directory {
                if !same_directory_identity(&current, stamp) {
                    return Err(invalid("Source folder changed during operation; try again"));
                }
                // Not remove_dir_all: a newly created child is never swept
                // up. Non-empty directories are retained and reported.
                fs::remove_dir(&absolute)?;
            } else {
                if fingerprint(&current) != *stamp {
                    return Err(invalid("Source changed during operation; try again"));
                }
                fs::remove_file(&absolute)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            return Err(ArchiveError::Other(format!("Delete stopped after removing {removed} selected entries; some items may remain. {error}")));
        }
        removed += 1;
    }
    Ok(())
}

#[cfg(any(target_os = "android", test))]
fn delete_confirmed_in_place(path: &Path) -> Result<()> {
    let m = checked(path)?;
    non_root(path)?;
    if !m.is_dir() { return delete_file(path); }
    let original = path.canonicalize()?;
    let token = CancelToken::new();
    let expected = snapshot(&original, &token)?;
    // Full preflight before deleting any entry. A later conflict aborts rather
    // than deleting a changed or newly created file.
    verify_snapshot(&original, &expected, &token)?;
    delete_snapshot_entries(&original, &expected)
}

/// Call only after explicit user confirmation of the permanent deletion.
/// Refuses roots, links, special files, and nested mounts before mutation.
pub fn delete_confirmed(path: &Path) -> Result<()> {
    #[cfg(target_os = "android")]
    { return delete_confirmed_in_place(path); }
    #[cfg(not(target_os = "android"))]
    { delete_confirmed_quarantined(path) }
}

#[cfg(not(target_os = "android"))]
fn delete_confirmed_quarantined(path: &Path) -> Result<()> {
    let m = checked(path)?;
    non_root(path)?;
    if !m.is_dir() {
        return delete_file(path);
    }
    let path = path.canonicalize()?;
    let token = CancelToken::new();
    let expected = snapshot(&path, &token)?;
    let held = quarantine(&path, ".fluxzip-delete-")?;
    if let Err(e) = verify_snapshot(&held.join("payload"), &expected, &token) {
        return Err(rollback(held, &path, e));
    }
    remove_quarantined(held, true)
}

#[derive(Debug)]
struct RenamePlan {
    from: PathBuf,
    to: PathBuf,
    original: fs::Metadata,
    #[cfg(windows)]
    windows: WindowsRenameIdentity,
    state: RenameState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RenameState { Original, Held, Published }

// Windows creation timestamps are not object identity: filesystem tunneling
// may retain the prior target name's creation time after a rename. Capture
// the volume serial and 128-bit file ID from the real object handle instead.
#[cfg(windows)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
struct WindowsFileId {
    volume_serial: u64,
    file_id: [u8; 16],
}

#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct WindowsRenameIdentity {
    id: WindowsFileId,
    // Keep a metadata-only handle shared for read/write/delete alive across
    // the rename transaction or authorized resize session so the original
    // object's ID cannot be recycled.
    _handle: fs::File,
}

#[cfg(windows)]
impl WindowsRenameIdentity {
    /// Compare the volume serial and file ID, not path or creation timestamp.
    pub(crate) fn same_id(&self, other: &Self) -> bool { self.id == other.id }
}

#[cfg(windows)]
pub(crate) fn windows_identity(path: &Path, expected: &fs::Metadata) -> Result<(WindowsRenameIdentity, u32)> {
    use std::{ffi::c_void, os::windows::{fs::OpenOptionsExt, io::AsRawHandle}};
    #[repr(C)]
    struct FileStandardInfo {
        allocation_size: i64,
        end_of_file: i64,
        number_of_links: u32,
        delete_pending: u8,
        directory: u8,
    }
    #[link(name = "Kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: *mut c_void, class: i32, info: *mut c_void, bytes: u32,
        ) -> i32;
    }
    // OPEN_EXISTING; desired access zero (metadata query only), all three
    // share flags, BACKUP_SEMANTICS for directories, OPEN_REPARSE_POINT to
    // inspect/reject a replaced link instead of following it. No elevation.
    let handle = fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(0x0000_0007)
        .custom_flags(0x0200_0000 | 0x0020_0000)
        .open(path)?;
    let opened = handle.metadata()?;
    if is_link(&opened) || !same_file(expected, &opened) {
        return Err(invalid("File or directory changed while opening identity handle"));
    }
    let raw = handle.as_raw_handle();
    let mut id = WindowsFileId { volume_serial: 0, file_id: [0;16] };
    // FileIdInfo = 18, FILE_ID_INFO contains ULONGLONG + FILE_ID_128.
    let ok = unsafe {
        GetFileInformationByHandleEx(raw, 18, (&mut id as *mut WindowsFileId).cast(),
            std::mem::size_of::<WindowsFileId>() as u32)
    };
    if ok == 0 { return Err(io::Error::last_os_error().into()); }
    if id.file_id == [0;16] {
        return Err(invalid("Windows filesystem did not provide a stable file identity"));
    }
    let mut standard = FileStandardInfo { allocation_size: 0, end_of_file: 0,
        number_of_links: 0, delete_pending: 0, directory: 0 };
    // FileStandardInfo = 1; reject delete-pending and hardlink alias ambiguity.
    let ok = unsafe {
        GetFileInformationByHandleEx(raw, 1, (&mut standard as *mut FileStandardInfo).cast(),
            std::mem::size_of::<FileStandardInfo>() as u32)
    };
    if ok == 0 { return Err(io::Error::last_os_error().into()); }
    if standard.delete_pending != 0 || standard.number_of_links == 0 {
        return Err(invalid("Windows file identity is not stable"));
    }
    Ok((WindowsRenameIdentity { id, _handle: handle }, standard.number_of_links))
}

fn same_object(plan: &RenamePlan, path: &Path, after: &fs::Metadata) -> Result<bool> {
    let before = &plan.original;
    if before.is_dir() != after.is_dir() || is_link(after) { return Ok(false); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = path;
        Ok(before.dev() == after.dev() && before.ino() == after.ino())
    }
    #[cfg(windows)]
    {
        let (current, _) = windows_identity(path, after)?;
        Ok(plan.windows.same_id(&current))
    }
    #[cfg(not(any(unix, windows)))]
    { let _ = path; Ok(same_file(before, after)) }
}

fn batch_rollback(plans: &mut [RenamePlan], holding: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    // Pull all published entries back into their own slots before recovering
    // names so swaps and cycles are restored without replacing each other.
    for (i, plan) in plans.iter_mut().enumerate().rev() {
        if plan.state != RenameState::Published { continue; }
        let slot = holding.join(i.to_string());
        let res = checked(&plan.to).and_then(|current| {
            if !same_object(plan, &plan.to, &current)? {
                return Err(invalid("Published path has changed; refusing rollback of another file"));
            }
            rename_noclobber(&plan.to, &slot).map_err(|e| io_at(e, &slot))
        });
        match res {
            Ok(()) => plan.state = RenameState::Held,
            Err(e) => failures.push(format!("{}: {e}", plan.to.display())),
        }
    }
    for (i, plan) in plans.iter_mut().enumerate().rev() {
        if plan.state != RenameState::Held { continue; }
        let slot = holding.join(i.to_string());
        let res = checked(&slot).and_then(|current| {
            if !same_object(plan, &slot, &current)? {
                return Err(invalid("Holding entry has changed; refusing unsafe recovery"));
            }
            rename_noclobber(&slot, &plan.from).map_err(|e| io_at(e, &plan.from))
        });
        match res {
            Ok(()) => plan.state = RenameState::Original,
            Err(e) => failures.push(format!("{}: {e}", plan.from.display())),
        }
    }
    failures
}

fn fail_batch(mut plans: Vec<RenamePlan>, holding: PathBuf, error: ArchiveError) -> ArchiveError {
    let failures = batch_rollback(&mut plans, &holding);
    if failures.is_empty() {
        let _ = fs::remove_dir(&holding);
        error
    } else {
        // Holding directory does not have a destructor. All entries that
        // couldn't be rolled back remain at their slot or published location.
        let mut recovery = failures;
        for (i, plan) in plans.iter().enumerate() {
            if plan.state == RenameState::Held {
                recovery.push(format!("{} retained at {}", plan.from.display(), holding.join(i.to_string()).display()));
            } else if plan.state == RenameState::Published {
                recovery.push(format!("{} remains at {}", plan.from.display(), plan.to.display()));
            }
        }
        ArchiveError::Other(format!("{error}; rollback incomplete, recovery: {}", recovery.join("; ")))
    }
}

/// Transactional same-parent batch rename for direct local paths. Every source
/// and target is preflighted; an isolated sibling holding directory permits
/// swaps and cycles, even on case-sensitive volumes. On failure it rolls back
/// with no-clobber renames. Concurrent conflicting external changes are never
/// overwritten, and entries that cannot be restored remain at reported paths.
pub fn batch_rename(changes: &[(PathBuf, String)], cancel: &CancelToken) -> Result<Vec<PathBuf>> {
    use std::collections::BTreeSet;
    check_cancel(cancel)?;
    if changes.is_empty() { return Ok(Vec::new()); }
    let mut parent = None;
    let mut sources = BTreeSet::new();
    let mut targets = BTreeSet::new();
    let mut plans = Vec::with_capacity(changes.len());
    for (path, name) in changes {
        check_cancel(cancel)?;
        let m = checked(path)?;
        non_root(path)?;
        let from = path.canonicalize()?;
        let source_parent = from.parent().ok_or_else(|| invalid("Choose a local file or folder"))?;
        let directory = valid_dir(source_parent)?;
        if let Some(expected) = &parent {
            if expected != &directory { return Err(invalid("All batch rename entries must be in the same folder")); }
        } else {
            parent = Some(directory.clone());
        }
        let to = directory.join(local_name(name)?);
        if !sources.insert(from.clone()) || !targets.insert(to.clone()) {
            return Err(invalid("Batch rename source and destination names must be distinct"));
        }
        #[cfg(any(windows, target_os="macos"))]
        if targets.iter().filter(|candidate| candidate.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()).count() > 1 {
            return Err(invalid("Batch rename has conflicting destination names"));
        }
        if m.is_dir() { snapshot(&from, cancel)?; }
        #[cfg(windows)]
        let (windows, _) = windows_identity(&from, &m)?;
        plans.push(RenamePlan { from, to, original: m, #[cfg(windows)] windows, state: RenameState::Original });
    }
    let output: Vec<_> = plans.iter().map(|plan| plan.to.clone()).collect();
    for plan in &plans {
        // Names already belonging to the batch are allowed because each moving
        // source will be withdrawn before any publication.
        if metadata(&plan.to)?.is_some() && !sources.contains(&plan.to) {
            // A case-only rename can appear occupied on insensitive volumes.
            // If it is the very same object, withdrawing the source removes
            // that name too; otherwise refuse to replace an outside entry.
            let existing = checked(&plan.to)?;
            if !same_object(plan, &plan.to, &existing)? {
                return Err(ArchiveError::AlreadyExists(plan.to.display().to_string()));
            }
            // Hard links may have the same object but distinct names;
            // don't treat an existing external hard link as a safe alias.
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if !existing.is_dir() && existing.nlink() > 1 {
                    return Err(ArchiveError::AlreadyExists(plan.to.display().to_string()));
                }
            }
            #[cfg(windows)]
            {
                let (_, links) = windows_identity(&plan.to, &existing)?;
                if !existing.is_dir() && links > 1 {
                    return Err(ArchiveError::AlreadyExists(plan.to.display().to_string()));
                }
            }
        }
    }
    // Unchanged names remain in place and do not enter a recovery slot.
    plans.retain(|plan| plan.from != plan.to);
    if plans.is_empty() { return Ok(output); }
    let directory = parent.ok_or_else(|| invalid("Choose a folder"))?;
    let holding_tmp = tempfile::Builder::new().prefix(".fluxzip-batch-").tempdir_in(&directory)?;
    if plans.iter().any(|plan| plan.to == holding_tmp.path()) {
        return Err(invalid("Destination conflicts with the temporary holding folder"));
    }
    // No implicit cleanup of user data during panic or rollback.
    let holding = holding_tmp.keep();
    for i in 0..plans.len() {
        let result = check_cancel(cancel)
            .and_then(|_| ensure_not_changed(&plans[i].from, &plans[i].original))
            .and_then(|_| {
                let current = checked(&plans[i].from)?;
                if same_object(&plans[i], &plans[i].from, &current)? { Ok(()) }
                else { Err(invalid("Source identity changed before rename")) }
            })
            .and_then(|_| rename_noclobber(&plans[i].from, &holding.join(i.to_string())).map_err(|e| io_at(e, &plans[i].from)));
        if let Err(e) = result { return Err(fail_batch(plans, holding, e)); }
        plans[i].state = RenameState::Held;
    }
    for i in 0..plans.len() {
        let result = check_cancel(cancel)
            .and_then(|_| safe_ancestors(&plans[i].to))
            .and_then(|_| {
                let slot = holding.join(i.to_string());
                let current = checked(&slot)?;
                if same_object(&plans[i], &slot, &current)? { Ok(()) }
                else { Err(invalid("Holding identity changed before publication")) }
            })
            .and_then(|_| rename_noclobber(&holding.join(i.to_string()), &plans[i].to).map_err(|e| io_at(e, &plans[i].to)));
        if let Err(e) = result { return Err(fail_batch(plans, holding, e)); }
        plans[i].state = RenameState::Published;
    }
    let _ = fs::remove_dir(&holding);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        (temp, root)
    }
    #[test]
    fn no_overwrite_and_keep_both() {
        let (_t, t) = fixture();
        let a = create(&t, "a", true).unwrap();
        let b = create(&t, "b", true).unwrap();
        let x = create(&a, "räv.txt", false).unwrap();
        fs::write(&x, b"hello").unwrap();
        fs::write(b.join("räv.txt"), b"existing").unwrap();
        assert!(matches!(transfer(&x, &b, None, false, "error"), Err(ArchiveError::AlreadyExists(_))));
        let y = transfer(&x, &b, None, false, "keep_both").unwrap().unwrap();
        assert_eq!(fs::read(y).unwrap(), b"hello");
        assert_eq!(fs::read(b.join("räv.txt")).unwrap(), b"existing");
        assert!(transfer(&x, &b, None, false, "skip").unwrap().is_none());
        assert_eq!(fs::read(&x).unwrap(), b"hello");
    }
    #[test]
    fn prevents_nested_copy_and_nonempty_delete_without_confirmation() {
        let (_t, t) = fixture();
        let a = create(&t, "a", true).unwrap();
        let b = create(&a, "b", true).unwrap();
        assert!(transfer(&a, &b, None, false, "error").is_err());
        assert!(delete_file(&a).is_err());
        assert!(create(&t, "../x", false).is_err());
        delete_confirmed(&a).unwrap();
        assert!(!a.exists());
    }
    #[test]
    fn android_style_delete_removes_only_confirmed_tree() {
        let (_t, t) = fixture();
        let a = create(&t, "Download", true).unwrap();
        let b = create(&a, "Bilder", true).unwrap();
        fs::write(b.join("År.txt"), b"selected").unwrap();
        fs::write(t.join("outside.txt"), b"keep").unwrap();
        assert!(delete_file(&a).is_err());
        delete_confirmed_in_place(&a).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(t.join("outside.txt")).unwrap(), b"keep");
    }

    #[test]
    fn android_style_delete_does_not_remove_newly_added_entry() {
        let (_t, t) = fixture();
        let a = create(&t, "Download", true).unwrap();
        fs::write(a.join("old.txt"), b"selected").unwrap();
        let expected = snapshot(&a, &CancelToken::new()).unwrap();
        fs::write(a.join("new.txt"), b"new content").unwrap();
        assert!(verify_snapshot(&a, &expected, &CancelToken::new()).is_err());
        assert!(a.join("old.txt").exists());
        // Simulate a new file appearing after the full preflight.
        let error = delete_snapshot_entries(&a, &expected).unwrap_err();
        assert!(error.to_string().contains("Delete stopped after removing"));
        assert_eq!(fs::read(a.join("new.txt")).unwrap(), b"new content");
        assert!(a.exists());
    }

    #[test]
    fn android_style_delete_rejects_modified_entries_and_symlinks() {
        let (_t, t) = fixture();
        let a = create(&t, "Download", true).unwrap();
        fs::write(a.join("selected.txt"), b"initial").unwrap();
        let expected = snapshot(&a, &CancelToken::new()).unwrap();
        fs::write(a.join("selected.txt"), b"changed content").unwrap();
        assert!(delete_snapshot_entries(&a, &expected).is_err());
        assert_eq!(fs::read(a.join("selected.txt")).unwrap(), b"changed content");
        #[cfg(unix)]
        {
            fs::write(t.join("outside.txt"), b"keep").unwrap();
            std::os::unix::fs::symlink(t.join("outside.txt"), a.join("link")).unwrap();
            assert!(delete_confirmed_in_place(&a).is_err());
            assert_eq!(fs::read(t.join("outside.txt")).unwrap(), b"keep");
        }
    }

    #[test]
    fn directory_move_rename_and_collision() {
        let (_t, t) = fixture();
        let a = create(&t, "a", true).unwrap();
        let b = create(&t, "b", true).unwrap();
        let nested = create(&a, "nested", true).unwrap();
        fs::write(nested.join("å.pdf"), b"hello").unwrap();
        create(&b, "a", true).unwrap();
        assert!(matches!(transfer(&a, &b, None, true, "error"), Err(ArchiveError::AlreadyExists(_))));
        assert!(a.exists());
        let target = transfer(&a, &b, None, true, "keep_both").unwrap().unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(target.join("nested/å.pdf")).unwrap(), b"hello");
        // Rename in the same folder, preserving the original other entry.
        let renamed = transfer(&target, &b, Some("semester"), true, "error").unwrap().unwrap();
        assert_eq!(renamed, b.join("semester"));
        assert!(!target.exists());
        assert!(b.join("a").is_dir());
        assert_eq!(fs::read(renamed.join("nested/å.pdf")).unwrap(), b"hello");
    }
    #[test]
    fn exact_unicode_rename_preserves_bytes() {
        let (_t, t) = fixture();
        let original = create(&t, "Årsarkiv.zip", false).unwrap();
        fs::write(&original, b"archive contents").unwrap();
        let renamed = transfer(&original, &t, Some("Omdöpt arkiv.zip"), true, "error").unwrap().unwrap();
        assert_eq!(renamed.file_name().unwrap(), "Omdöpt arkiv.zip");
        assert!(!original.exists());
        assert_eq!(fs::read(renamed).unwrap(), b"archive contents");
    }
    #[test]
    fn directory_copy_is_staged_and_empty_dirs_preserved() {
        let (_t, t) = fixture();
        let source = create(&t, "src", true).unwrap();
        create(&source, "empty", true).unwrap();
        fs::write(source.join("text"), b"hello").unwrap();
        let target = create(&t, "dest", true).unwrap();
        let copied = transfer(&source, &target, None, false, "error").unwrap().unwrap();
        assert_eq!(fs::read(copied.join("text")).unwrap(), b"hello");
        assert!(copied.join("empty").is_dir());
        assert!(source.exists());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    }
    #[test]
    fn staged_cross_device_paths_preserve_sources_on_conflict() {
        let (_t, t) = fixture();
        let source = create(&t, "src", true).unwrap();
        fs::write(source.join("x"), b"hello").unwrap();
        let dest = create(&t, "dest", true).unwrap().join("src");
        fs::create_dir(&dest).unwrap();
        let token = CancelToken::new();
        let expected = snapshot(&source, &token).unwrap();
        let mut progress = Progress { cancel: &token, total:5, done:0, callback: None };
        assert!(move_tree_cross_device(&source, &dest, &expected, &mut progress).is_err());
        assert_eq!(fs::read(source.join("x")).unwrap(), b"hello");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        fs::remove_dir(&dest).unwrap();
        let mut progress = Progress { cancel: &token, total:5, done:0, callback: None };
        move_tree_cross_device(&source, &dest, &expected, &mut progress).unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read(dest.join("x")).unwrap(), b"hello");
    }
    #[test]
    fn cancellation_keeps_source_and_no_partial_destination() {
        let (_t, t) = fixture();
        let source = create(&t, "src", true).unwrap();
        fs::write(source.join("x"), vec![1u8; 1024 * 1024]).unwrap();
        let dest = create(&t, "dest", true).unwrap();
        let token = CancelToken::new();
        let callback = |done, _total| { if done > 0 { token.cancel(); } };
        assert!(matches!(transfer_with_progress(&source, &dest, None, false, "error", &token, Some(&callback)), Err(ArchiveError::Cancelled)));
        assert!(source.join("x").exists());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }
    #[test]
    fn replace_regular_file_and_move() {
        let (_t, t) = fixture();
        let source = create(&t, "file.txt", false).unwrap();
        fs::write(&source, b"new").unwrap();
        let dest = create(&t, "dest", true).unwrap();
        fs::write(dest.join("file.txt"), b"old").unwrap();
        let target = transfer(&source, &dest, None, true, "replace").unwrap().unwrap();
        assert_eq!(fs::read(target).unwrap(), b"new");
        assert!(!source.exists());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
    }
    #[test]
    fn batch_rename_swaps_and_preflights_external_conflicts() {
        let (_t, t) = fixture();
        let a = create(&t, "a.txt", false).unwrap();
        let b = create(&t, "b.txt", false).unwrap();
        fs::write(&a, b"A").unwrap();
        fs::write(&b, b"B").unwrap();
        let token = CancelToken::new();
        batch_rename(&[(a.clone(), "b.txt".into()), (b.clone(), "a.txt".into())], &token).unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"B");
        assert_eq!(fs::read(&b).unwrap(), b"A");
        assert!(batch_rename(&[(a.clone(), "b.txt".into())], &token).is_err());
        assert!(batch_rename(&[(a.clone(), "same.txt".into()), (b.clone(), "same.txt".into())], &token).is_err());
        token.cancel();
        assert!(matches!(batch_rename(&[(a.clone(), "c.txt".into())], &token), Err(ArchiveError::Cancelled)));
        assert_eq!(fs::read(a).unwrap(), b"B");
        assert_eq!(fs::read(b).unwrap(), b"A");
        assert_eq!(fs::read_dir(t).unwrap().count(), 2);
    }
    #[test]
    fn batch_rollback_restores_cycles_without_overwrite() {
        let (_t, t) = fixture();
        let a = create(&t, "a", false).unwrap();
        let b = create(&t, "b", false).unwrap();
        fs::write(&a, b"A").unwrap();
        fs::write(&b, b"B").unwrap();
        let holding = tempfile::tempdir_in(&t).unwrap().keep();
        let mut plans = vec![
            RenamePlan { from:a.clone(), to:b.clone(), original:checked(&a).unwrap(), #[cfg(windows)] windows:windows_identity(&a,&checked(&a).unwrap()).unwrap().0, state:RenameState::Held },
            RenamePlan { from:b.clone(), to:a.clone(), original:checked(&b).unwrap(), #[cfg(windows)] windows:windows_identity(&b,&checked(&b).unwrap()).unwrap().0, state:RenameState::Held },
        ];
        rename_noclobber(&a, &holding.join("0")).unwrap();
        rename_noclobber(&b, &holding.join("1")).unwrap();
        rename_noclobber(&holding.join("0"), &b).unwrap();
        plans[0].state=RenameState::Published;
        let failures = batch_rollback(&mut plans, &holding);
        assert!(failures.is_empty(), "batch rollback failed: {failures:?}");
        assert_eq!(fs::read(a).unwrap(), b"A");
        assert_eq!(fs::read(b).unwrap(), b"B");
        assert_eq!(fs::read_dir(&holding).unwrap().count(), 0);
    }
    #[cfg(windows)]
    #[test]
    fn windows_rollback_identity_survives_rename_and_rejects_other_object() {
        let (_t, t) = fixture();
        let a = create(&t, "old", false).unwrap();
        let b = t.join("new");
        fs::write(&a, b"A").unwrap();
        let original = checked(&a).unwrap();
        let (windows, _) = windows_identity(&a, &original).unwrap();
        let plan = RenamePlan { from:a.clone(), to:b.clone(), original, windows, state:RenameState::Original };
        // Sharing FILE_SHARE_DELETE must permit normal no-clobber rename even
        // while the metadata-only identity handle remains live.
        rename_noclobber(&a, &b).unwrap();
        assert!(same_object(&plan, &b, &checked(&b).unwrap()).unwrap());
        fs::write(&a, b"A").unwrap();
        assert!(!same_object(&plan, &a, &checked(&a).unwrap()).unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn windows_batch_rename_never_treats_external_hardlink_as_case_alias() {
        let (_t, t) = fixture();
        let a = create(&t, "a.txt", false).unwrap();
        fs::write(&a, b"keep original").unwrap();
        let alias = t.join("alias.txt");
        fs::hard_link(&a, &alias).unwrap();
        assert!(matches!(batch_rename(&[(a.clone(),"alias.txt".into())],&CancelToken::new()),
            Err(ArchiveError::AlreadyExists(_))));
        assert_eq!(fs::read(a).unwrap(), b"keep original");
        assert_eq!(fs::read(alias).unwrap(), b"keep original");
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires FLUXZIP_TEST_CROSS_DEVICE_DIR on second filesystem"]
    fn real_cross_device_move() {
        use std::os::unix::fs::MetadataExt;
        let (_source_temp, source_root) = fixture();
        let other = std::env::var("FLUXZIP_TEST_CROSS_DEVICE_DIR").unwrap();
        let target_temp = tempfile::tempdir_in(other).unwrap();
        let target_root = target_temp.path().canonicalize().unwrap();
        assert_ne!(fs::metadata(&source_root).unwrap().dev(), fs::metadata(&target_root).unwrap().dev());
        let ordinary = create(&source_root, "file.txt", false).unwrap();
        fs::write(&ordinary, b"file data").unwrap();
        let moved = transfer(&ordinary, &target_root, None, true, "error").unwrap().unwrap();
        assert_eq!(fs::read(moved).unwrap(), b"file data");
        assert!(!ordinary.exists());
        let directory = create(&source_root, "dir", true).unwrap();
        let nested = create(&directory, "empty", true).unwrap();
        assert!(nested.is_dir());
        fs::write(directory.join("text"), b"tree data").unwrap();
        let moved = transfer(&directory, &target_root, None, true, "error").unwrap().unwrap();
        assert!(!directory.exists());
        assert_eq!(fs::read(moved.join("text")).unwrap(), b"tree data");
        assert!(moved.join("empty").is_dir());
        assert_eq!(fs::read_dir(source_root).unwrap().count(), 0);
        assert_eq!(fs::read_dir(target_root).unwrap().count(), 2);
    }
    #[cfg(unix)]
    #[test]
    fn reject_links_in_path_and_tree_before_mutating() {
        use std::os::unix::fs::symlink;
        let (_t, t) = fixture();
        let a = create(&t, "a", true).unwrap();
        let b = create(&t, "b", true).unwrap();
        fs::write(b.join("private"), b"untouched").unwrap();
        symlink(&b, a.join("link")).unwrap();
        assert!(create(&a.join("link"), "bad", false).is_err());
        assert!(create(&a.join("link/."), "bad", false).is_err());
        assert!(delete_confirmed(&a.join("link/")).is_err());
        assert!(transfer(&a, &b, None, true, "error").is_err());
        assert!(delete_confirmed(&a).is_err());
        assert!(a.is_dir());
        assert_eq!(fs::read(b.join("private")).unwrap(), b"untouched");
        assert!(!b.join("bad").exists());
    }
}
