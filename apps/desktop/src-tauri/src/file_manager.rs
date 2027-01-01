//! Direct filesystem operations. No archive member name is accepted as a local path.
use crate::archive_files::{leaf, metadata, ordinary, unique_name};
use crate::jobs::{Access, JobError, JobLease, JobRegistry, JobSnapshot, Resource};
use std::sync::Arc;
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

// Win32 treats these basenames as device aliases even with an extension;
// ISO-8859-1 superscript 1, 2 and 3 are also reserved COM/LPT digits.
#[cfg(any(windows, test))]
fn windows_reserved_alias(name: &str) -> bool {
    // Match the portable UI alias guard: Unicode uppercase maps dotless i to I.
    let stem = name.split('.').next().unwrap_or("").trim().to_uppercase();
    matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(||stem.strip_prefix("LPT"))
            .is_some_and(|digit| matches!(digit, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}

fn local_name(name: &str) -> Result<&str> {
    leaf(name)?;
    #[cfg(windows)]
    {
        if name.contains(['<', '>', '"', '|', '?', '*'])
            || name.chars().any(|c| c < ' ')
            || windows_reserved_alias(name)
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
    job: Option<&'a JobLease>,
    done: u64,
    total: u64,
}

impl Progress<'_> {
    fn check(&self) -> Result<()> {
        if let Some(job) = self.job { job.checkpoint(self.done).map_err(job_archive_error)?; }
        check_cancel(self.cancel)
    }
    fn begin_verification(&self) -> Result<()> {
        self.check()?;
        if let Some(job) = self.job { job.begin_verification().map_err(job_archive_error)?; }
        Ok(())
    }
    fn begin_publish(&self) -> Result<()> {
        self.check()?;
        if let Some(job) = self.job { job.begin_commit().map_err(job_archive_error)?; }
        Ok(())
    }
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
    if let Err(error) = copy_to_file(src, temp.as_file_mut(), progress) {
        if progress.job.is_some() {
            return Err(cleanup_file(temp, error));
        }
        return Err(error);
    }
    Ok(temp)
}

fn publish_file(temp: NamedTempFile, dest: &Path, replace: bool) -> Result<()> {
    publish_file_bound(temp, dest, replace, None)
}

/// For job-aware replacements, bind the original agreed target fingerprint
/// across staging, the last preflight check, and the actual quarantine move.
fn publish_file_bound(temp: NamedTempFile, dest: &Path, replace: bool, expected: Option<&ReplacementExpectation>) -> Result<()> {
    safe_ancestors(dest)?;
    if let Some(expected) = expected { expected.check(dest)?; }
    if replace {
        if let Some(m) = metadata(dest)? {
            if !ordinary(&m) || is_link(&m) {
                return Err(invalid("Cannot replace a directory, link or special file"));
            }
            // Withdraw the explicitly selected existing file to a durable
            // private recovery slot. If publication fails or the name was
            // changed by another process, restore/retain the original safely.
            let before = checked(dest)?;
            if let Some(expected) = expected { expected.check_meta(Some(&before))?; }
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
        if let Some(expected) = expected { expected.check_meta(None)?; }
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
    let result = (|| -> Result<()> {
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
    Ok(())
    })();
    if let Err(error) = result {
        if progress.job.is_some() { return Err(cleanup_tree(staging, error)); }
        return Err(error);
    }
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
    transfer_inner(src, parent, new_name, moving, policy, cancel, callback, None, None)
}

fn transfer_inner(
    src: &Path,
    parent: &Path,
    new_name: Option<&str>,
    moving: bool,
    policy: &str,
    cancel: &CancelToken,
    callback: Option<FileProgress<'_>>,
    job: Option<&JobLease>,
    replacement: Option<&ReplacementExpectation>,
) -> Result<Option<PathBuf>> {
    if moving && job.is_some() { return Err(invalid("Job-aware move is not wired")); }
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
    if let Some(expected) = replacement { expected.check_meta(existing.as_ref())?; }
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
    let mut progress = Progress { cancel, callback, job, done: 0, total };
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
            if job.is_some() {
                let verify = (|| -> Result<()> {
                    progress.begin_verification()?;
                    for (rel, stamp) in &expected {
                        if !stamp.directory {
                            verify_staged_bytes(&source.join(rel), &staging.path().join("payload").join(rel), &progress)?;
                        }
                    }
                    verify_snapshot(&source, &expected, cancel)?;
                    progress.begin_publish()
                })();
                if let Err(error) = verify { return Err(cleanup_tree(staging, error)); }
            } else {
                progress.check()?;
            }
            publish_tree(&staging, &target)?;
        }
    } else if moving {
        move_file_staged(&source, &target, replace, &m, &mut progress)?;
    } else {
        let staging = stage_file(&source, &target_dir, &mut progress)?;
        if job.is_some() {
            let verify = (|| -> Result<()> {
                progress.begin_verification()?;
                verify_staged_bytes(&source, staging.path(), &progress)?;
                ensure_not_changed(&source, &m)?;
                if let Some(expected) = replacement { expected.check(&target)?; }
                progress.begin_publish()
            })();
            if let Err(error) = verify { return Err(cleanup_file(staging, error)); }
        } else {
            progress.check()?;
        }
        if job.is_some() {
            publish_file_bound(staging, &target, replace, replacement)?;
        } else {
            publish_file(staging, &target, replace)?;
        }
    }
    progress.complete();
    Ok(Some(target))
}


#[derive(Clone, Debug)]
enum ReplacementExpectation {
    Absent,
    Existing(Fingerprint),
}
impl ReplacementExpectation {
    fn capture(path: &Path) -> Result<Self> {
        Ok(match metadata(path)? {
            Some(m) => Self::Existing(fingerprint(&m)),
            None => Self::Absent,
        })
    }
    fn check(&self, path: &Path) -> Result<()> {
        self.check_meta(metadata(path)?.as_ref())
    }
    fn check_meta(&self, current: Option<&fs::Metadata>) -> Result<()> {
        let matches = match (self, current) {
            (Self::Absent, None) => true,
            (Self::Existing(expected), Some(m)) => ordinary(m) && !is_link(m) && &fingerprint(m) == expected,
            _ => false,
        };
        if !matches { return Err(invalid("Replacement target changed; reconfirm before retrying")); }
        Ok(())
    }
}

fn job_archive_error(error: JobError) -> ArchiveError {
    match error {
        JobError::Cancelled => ArchiveError::Cancelled,
        other => ArchiveError::Other(format!("File job: {other}")),
    }
}

fn cleanup_file(temp: NamedTempFile, error: ArchiveError) -> ArchiveError {
    let path = temp.path().to_path_buf();
    match temp.close() {
        Ok(()) => error,
        Err(cleanup) => ArchiveError::Other(format!("{error}; staging cleanup failed at {}: {cleanup}", path.display())),
    }
}

fn cleanup_tree(temp: TempDir, error: ArchiveError) -> ArchiveError {
    let path = temp.path().to_path_buf();
    match temp.close() {
        Ok(()) => error,
        Err(cleanup) => ArchiveError::Other(format!("{error}; staging cleanup failed at {}: {cleanup}", path.display())),
    }
}

/// Byte-by-byte verification uses bounded buffers and remains cancellable.
/// Existing size/metadata checks are independently retained.
fn verify_staged_bytes(source: &Path, staged: &Path, progress: &Progress<'_>) -> Result<()> {
    let before = checked(source)?;
    let staged_before = checked(staged)?;
    if !ordinary(&before) || !ordinary(&staged_before) || before.len() != staged_before.len() {
        return Err(invalid("Staged copy size mismatch"));
    }
    let mut a = fs::File::open(source)?;
    let mut b = fs::File::open(staged)?;
    if !same_file(&before, &a.metadata()?) || !same_file(&staged_before, &b.metadata()?) {
        return Err(invalid("Verification inputs changed before reading"));
    }
    let mut ab = vec![0u8; 256 * 1024];
    let mut bb = vec![0u8; 256 * 1024];
    loop {
        progress.check()?;
        let n = a.read(&mut ab)?;
        if n == 0 { break; }
        b.read_exact(&mut bb[..n])?;
        if ab[..n] != bb[..n] { return Err(invalid("Staged copy verification mismatch")); }
    }
    if b.read(&mut bb[..1])? != 0 { return Err(invalid("Staged copy has extra bytes")); }
    if !same_file(&before, &a.metadata()?) || !same_file(&staged_before, &b.metadata()?) {
        return Err(invalid("Verification inputs changed during reading"));
    }
    ensure_not_changed(source, &before)?;
    ensure_not_changed(staged, &staged_before)?;
    Ok(())
}

#[derive(Debug)]
pub(crate) enum CopyJobError {
    Job(JobError),
    File(ArchiveError),
}
impl From<JobError> for CopyJobError {
    fn from(error: JobError) -> Self { Self::Job(error) }
}
impl From<ArchiveError> for CopyJobError {
    fn from(error: ArchiveError) -> Self { Self::File(error) }
}

/// Immutable private request binds resource claims to the eventual worker.
/// Dispatcher owns this request, not the webview. Revalidate permission and
/// path authority before register and run in the actual native command adapter.
pub(crate) struct LocalCopyJob {
    registry: Arc<JobRegistry>,
    id: String,
    source: PathBuf,
    parent: PathBuf,
    new_name: Option<String>,
    policy: String,
    source_stamp: Fingerprint,
    #[cfg(windows)]
    windows_identities: std::sync::Mutex<Option<(WindowsRenameIdentity, WindowsRenameIdentity)>>,
    claims: Vec<Resource>,
    replacement: Option<ReplacementExpectation>,
}

impl LocalCopyJob {
    pub(crate) fn register(
        registry: Arc<JobRegistry>, source: PathBuf, parent: PathBuf,
        new_name: Option<String>, policy: String,
    ) -> std::result::Result<Self, CopyJobError> {
        let source_meta = checked(&source)?;
        let source_stamp = fingerprint(&source_meta);
        non_root(&source)?;
        let parent = valid_dir(&parent)?;
        // Windows global locking does not detect external path substitutions.
        // Keep stable native-selected source and destination object identities.
        #[cfg(windows)]
        let (windows_source, _) = windows_identity(&source, &source_meta)?;
        #[cfg(windows)]
        let (windows_parent, _) = windows_identity(&parent, &checked(&parent)?)?;
        let name = local_name(new_name.as_deref().or_else(|| source.file_name().and_then(|n| n.to_str()))
            .ok_or_else(|| invalid("Choose a non-root UTF-8 path"))?)?;
        let replacement = if policy == "replace" {
            Some(ReplacementExpectation::capture(&parent.join(name))?)
        } else { None };
        if !matches!(policy.as_str(), "error" | "skip" | "keep_both" | "replace") {
            return Err(invalid("Unknown conflict policy").into());
        }
        let claims = Self::claims(&source, &parent)?;
        // Until all directories have been preflighted and the outcome is known
        // (including skip), total is unknown; normal callbacks still receive
        // the computed total, and snapshots show monotonic logical bytes.
        let id = registry.register(claims.clone(), None)?.id;
        Ok(Self { registry, id, source, parent, new_name, policy, source_stamp,
            #[cfg(windows)] windows_identities: std::sync::Mutex::new(Some((windows_source, windows_parent))),
            claims, replacement })
    }

    fn claims(source: &Path, parent: &Path) -> Result<Vec<Resource>> {
        Ok(vec![Resource::local(source, Access::Read)?,
                Resource::local(parent, Access::Write)?])
    }

    pub(crate) fn snapshot(&self) -> std::result::Result<JobSnapshot, JobError> {
        self.registry.snapshot(&self.id)
    }

    pub(crate) fn id(&self) -> &str { &self.id }

    pub(crate) fn release_terminal_handles(&self) {
        #[cfg(windows)]
        if self.snapshot().is_ok_and(|s| matches!(s.phase, crate::jobs::Phase::Done | crate::jobs::Phase::Failed | crate::jobs::Phase::Cancelled)) {
            // Terminal is reached only after worker cleanup and commit. There
            // can be no future start, so retaining file handles serves no
            // purpose and would unnecessarily hold Windows resources.
            if let Ok(mut identities)=self.windows_identities.lock() { identities.take(); }
        }
    }

    /// Busy means still queued; retry later. The same request cannot execute
    /// twice. Worker acquires exclusively before touching data.
    pub(crate) fn run(&self, callback: Option<FileProgress<'_>>)
        -> std::result::Result<Option<PathBuf>, CopyJobError>
    {
        let lease = self.registry.try_start(&self.id)?;
        let result = (|| -> Result<Option<PathBuf>> {
            let current_source=checked(&self.source)?;
            if fingerprint(&current_source) != self.source_stamp ||
                Self::claims(&self.source, &self.parent)? != self.claims {
                return Err(invalid("Queued source or destination changed; create a new job"));
            }
            let parent=valid_dir(&self.parent)?;
            #[cfg(windows)]
            {
                let (source_identity, _) = windows_identity(&self.source, &current_source)?;
                let (parent_identity, _) = windows_identity(&parent, &checked(&parent)?)?;
                let identities=self.windows_identities.lock().map_err(|_|invalid("Native identity lock unavailable"))?;
                let (selected_source,selected_parent)=identities.as_ref().ok_or_else(||invalid("Native selection expired"))?;
                if source_identity.id!=selected_source.id || parent_identity.id!=selected_parent.id {
                    return Err(invalid("Selected source or destination identity changed; reconfirm"));
                }
            }
            #[cfg(not(windows))]
            let _=parent;
            let result = transfer_inner(&self.source, &self.parent, self.new_name.as_deref(), false,
                &self.policy, lease.token(), callback, Some(&lease), self.replacement.as_ref())?;
            if result.is_none() {
                // A policy=skip outcome publishes no data. Commit only the
                // no-op result (None distinguishes skip from copied output).
                lease.begin_verification().map_err(job_archive_error)?;
                lease.begin_commit().map_err(job_archive_error)?;
            }
            Ok(result)
        })();
        match result {
            Ok(path) => { lease.finish_success()?; Ok(path) }
            Err(ArchiveError::Cancelled) => {
                // Job-aware staging functions explicitly close on cancellation.
                lease.finish_cancelled()?;
                Err(ArchiveError::Cancelled.into())
            }
            Err(error) => {
                lease.finish_failed()?;
                Err(error.into())
            }
        }
    }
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
    #[test]
    fn windows_reserved_device_aliases_are_case_insensitive_and_extension_independent() {
        for alias in ["COM¹.txt","Com².zip","com³","LPT¹","lpt².tar.gz","lPt³.pdf","CONIN$.txt","conout$.zip","CON .txt","COM0.txt","conın$.txt","CONın$.zip"] {
            assert!(windows_reserved_alias(alias),"{alias}");
            #[cfg(windows)]
            assert!(local_name(alias).is_err(),"{alias}");
        }
        for ordinary in ["COM10.txt","LPT10.txt","COM⁴.txt","CONIN$-copy.txt","CONOUT$backup.txt","COM1-study.txt","conın$-copy.txt","CÖN.txt"] {
            assert!(!windows_reserved_alias(ordinary),"{ordinary}");
            #[cfg(windows)]
            assert!(local_name(ordinary).is_ok(),"{ordinary}");
        }
    }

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
        let mut progress = Progress { cancel: &token, total:5, done:0, callback: None, job: None };
        assert!(move_tree_cross_device(&source, &dest, &expected, &mut progress).is_err());
        assert_eq!(fs::read(source.join("x")).unwrap(), b"hello");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        fs::remove_dir(&dest).unwrap();
        let mut progress = Progress { cancel: &token, total:5, done:0, callback: None, job: None };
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

#[cfg(test)]
mod copy_job_tests {
    use super::*;
    use crate::jobs::Phase;
    use std::time::{Duration, Instant};

    fn new_job(reg: &Arc<JobRegistry>, src: &Path, dst: &Path, policy: &str) -> LocalCopyJob {
        LocalCopyJob::register(reg.clone(), src.to_path_buf(), dst.to_path_buf(), None, policy.into()).unwrap()
    }

    #[test]
    fn actual_copy_tree_and_skip_preserve_originals() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("source");
        let target = sandbox.path().join("target");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&target).unwrap();
        fs::create_dir(source.join("nested")).unwrap();
        fs::write(source.join("nested/é.txt"), b"verified bytes").unwrap();
        fs::write(source.join("empty"), b"").unwrap();
        let reg = Arc::new(JobRegistry::default());
        let job = new_job(&reg, &source, &target, "error");
        let dest = job.run(None).unwrap().unwrap();
        assert_eq!(job.snapshot().unwrap().phase, Phase::Done);
        assert_eq!(fs::read(dest.join("nested/é.txt")).unwrap(), b"verified bytes");
        assert_eq!(fs::read(source.join("nested/é.txt")).unwrap(), b"verified bytes");
        assert_eq!(fs::read(dest.join("empty")).unwrap(), b"");
        assert_eq!(job.snapshot().unwrap().bytes, 14);
        assert!(matches!(job.run(None), Err(CopyJobError::Job(JobError::InvalidPhase))));
        let skip = new_job(&reg, &source, &target, "skip");
        assert!(skip.run(None).unwrap().is_none());
        assert_eq!(skip.snapshot().unwrap().phase, Phase::Done);
    }

    #[test]
    fn stale_queued_source_rejected_and_destination_untouched() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("file");
        let target = sandbox.path().join("target");
        fs::write(&source, b"old").unwrap();
        fs::create_dir(&target).unwrap();
        let reg = Arc::new(JobRegistry::default());
        let job = new_job(&reg, &source, &target, "error");
        fs::write(&source, b"changed while queued").unwrap();
        assert!(matches!(job.run(None), Err(CopyJobError::File(_))));
        assert_eq!(job.snapshot().unwrap().phase, Phase::Failed);
        assert!(!target.join("file").exists());
    }


    #[test]
    fn queued_destination_directory_replacement_cannot_redirect_copy() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("file");
        let target = sandbox.path().join("target");
        let previous = sandbox.path().join("previous-destination");
        fs::write(&source,b"private fixture").unwrap();
        fs::create_dir(&target).unwrap();
        let reg=Arc::new(JobRegistry::default());
        let job=new_job(&reg,&source,&target,"error");
        fs::rename(&target,&previous).unwrap();
        fs::create_dir(&target).unwrap();
        assert!(job.run(None).is_err());
        assert_eq!(job.snapshot().unwrap().phase,Phase::Failed);
        assert!(fs::read_dir(&target).unwrap().next().is_none());
        assert!(fs::read_dir(&previous).unwrap().next().is_none());
        assert_eq!(fs::read(source).unwrap(),b"private fixture");
    }

    #[test]
    fn replacement_target_changed_during_staging_is_never_overwritten() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("file");
        let target = sandbox.path().join("target");
        fs::create_dir(&target).unwrap();
        let intended = target.join("file");
        let data = vec![0x33; 512 * 1024];
        fs::write(&source, &data).unwrap();
        fs::write(&intended, b"old explicitly selected file").unwrap();
        let reg = Arc::new(JobRegistry::default());
        let job = new_job(&reg, &source, &target, "replace");
        let changed = std::sync::atomic::AtomicBool::new(false);
        let cb = |done: u64, _: u64| {
            if done >= 256*1024 && !changed.swap(true, std::sync::atomic::Ordering::SeqCst) {
                // Simulate another process replacing the selected target after
                // preflight but before the copy's actual publication.
                fs::remove_file(&intended).unwrap();
                fs::write(&intended, b"new unconfirmed data").unwrap();
            }
        };
        assert!(matches!(job.run(Some(&cb)), Err(CopyJobError::File(ArchiveError::InvalidInput(_)))));
        assert_eq!(job.snapshot().unwrap().phase, Phase::Failed);
        assert_eq!(fs::read(&intended).unwrap(), b"new unconfirmed data");
        assert_eq!(fs::read(&source).unwrap(), data);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    }

    #[test]
    fn replacement_binding_survives_queue_and_unchanged_target_can_be_replaced() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("file");
        let target = sandbox.path().join("target");
        fs::create_dir(&target).unwrap();
        let intended = target.join("file");
        fs::write(&source, b"source").unwrap();
        let reg = Arc::new(JobRegistry::default());
        let queued = new_job(&reg, &source, &target, "replace");
        fs::write(&intended, b"created while queued").unwrap();
        assert!(matches!(queued.run(None), Err(CopyJobError::File(ArchiveError::InvalidInput(_)))));
        assert_eq!(fs::read(&intended).unwrap(), b"created while queued");
        let reconfirmed = new_job(&reg, &source, &target, "replace");
        assert_eq!(reconfirmed.run(None).unwrap(), Some(target.canonicalize().unwrap().join("file")));
        assert_eq!(fs::read(intended).unwrap(), b"source");
        assert_eq!(fs::read(source).unwrap(), b"source");
    }

    #[test]
    fn verification_rejects_same_length_wrong_bytes() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("source");
        let stage = sandbox.path().join("stage");
        fs::write(&source, b"source").unwrap();
        fs::write(&stage, b"staged").unwrap();
        let token = CancelToken::new();
        let progress = Progress { cancel: &token, callback: None, job: None, done: 6, total: 6 };
        assert!(matches!(verify_staged_bytes(&source, &stage, &progress), Err(ArchiveError::InvalidInput(_))));
    }

    #[cfg(unix)]
    #[test]
    fn actual_copy_pauses_conflicting_copy_waits_and_disjoint_copy_finishes() {
        use std::{sync::mpsc, thread};
        let sandbox = tempfile::tempdir().unwrap();
        let src_a = sandbox.path().join("source-a");
        let src_b = sandbox.path().join("source-b");
        let dst_a = sandbox.path().join("dest-a");
        let dst_b = sandbox.path().join("dest-b");
        fs::create_dir(&dst_a).unwrap();
        fs::create_dir(&dst_b).unwrap();
        // > one existing 256 KiB chunk; pause after first staging write.
        let original = vec![0xA5; 1024 * 1024];
        fs::write(&src_a, &original).unwrap();
        fs::write(&src_b, b"parallel copy").unwrap();
        let reg = Arc::new(JobRegistry::default());
        let a = new_job(&reg, &src_a, &dst_a, "error");
        let conflict = new_job(&reg, &src_b, &dst_a, "error");
        let b = new_job(&reg, &src_b, &dst_b, "error");
        let id = a.id().to_owned();
        let worker_id = id.clone();
        let worker_reg = reg.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let callback = |done: u64, _: u64| {
                if done == 256 * 1024 {
                    worker_reg.pause(&worker_id, true).unwrap();
                    ready_tx.send(()).unwrap();
                }
            };
            assert!(matches!(a.run(Some(&callback)), Err(CopyJobError::File(ArchiveError::Cancelled))));
            a.snapshot().unwrap()
        });
        ready_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let deadline = Instant::now()+Duration::from_secs(3);
        while reg.snapshot(&id).unwrap().phase != Phase::Paused {
            assert!(Instant::now()<deadline, "copy worker didn't acknowledge pause");
            thread::sleep(Duration::from_millis(1));
        }
        assert!(matches!(conflict.run(None), Err(CopyJobError::Job(JobError::Busy))));
        assert_eq!(conflict.snapshot().unwrap().phase, Phase::Queued);
        assert!(!dst_a.join("source-a").exists());
        let copied = b.run(None).unwrap().unwrap();
        assert_eq!(fs::read(copied).unwrap(), b"parallel copy");
        assert_eq!(b.snapshot().unwrap().phase, Phase::Done);
        reg.cancel(&id).unwrap();
        assert_eq!(handle.join().unwrap().phase, Phase::Cancelled);
        assert_eq!(fs::read(&src_a).unwrap(), original);
        assert!(!dst_a.join("source-a").exists());
        assert!(fs::read_dir(&dst_a).unwrap().next().is_none(), "temporary copy not removed");
        let later = conflict.run(None).unwrap().unwrap();
        assert_eq!(fs::read(later).unwrap(), b"parallel copy");
    }
}

// #42 Linux-only guarded local export; Windows path/handle publication remains a separate review.
// No renderer paths are accepted. Shared native-pickers bind actual selected resources.
#[cfg(target_os="linux")]
#[path="media_snapshot.rs"]
mod image_pdf_media_snapshot;

#[cfg(target_os="linux")]
fn pdf_local_filesystem(file:&fs::File)->bool{
    rustix::fs::fstatfs(file).is_ok_and(|s|matches!(s.f_type as u64&0xffff_ffff,0xef53|0x58465342|0x9123683e|0xf2f52010|0x01021994|0x794c7630|0x858458f6))
}
#[cfg(target_os="linux")]
fn pdf_guard_id(file:&fs::File)->Result<(u64,u64)>{
    use std::os::unix::fs::MetadataExt;
    let m=file.metadata()?;Ok((m.dev(),m.ino()))
}
#[cfg(target_os="linux")]
fn pdf_open_chain(parent:&Path)->Result<Vec<(PathBuf,fs::File,(u64,u64))>>{
    use rustix::fs::{open,openat,Mode,OFlags};
    use std::path::Component;
    safe_absolute(parent)?;
    let flags=OFlags::PATH|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC;
    let root=fs::File::from(open("/",flags,Mode::empty()).map_err(io::Error::from)?);
    if !pdf_local_filesystem(&root){return Err(invalid("Only verified local filesystem directories are supported"))}
    let mut current=PathBuf::from("/");
    let id=pdf_guard_id(&root)?;
    let mut entries=vec![(current.clone(),root,id)];
    for item in parent.components(){
        match item{
            Component::RootDir=>{},
            Component::Normal(name)=>{
                let parent_fd=&entries.last().ok_or_else(||invalid("Missing directory root"))?.1;
                let file=fs::File::from(openat(parent_fd,name,flags,Mode::empty()).map_err(io::Error::from)?);
                if !pdf_local_filesystem(&file){return Err(invalid("Only verified local filesystem directories are supported"))}
                current.push(name);
                let id=pdf_guard_id(&file)?;
                entries.push((current.clone(),file,id));
            }
            _=>return Err(invalid("Invalid local directory component")),
        }
    }
    Ok(entries)
}
#[cfg(target_os="linux")]
struct PdfDirectoryGuard{entries:Vec<(PathBuf,fs::File,(u64,u64))>}
#[cfg(target_os="linux")]
impl PdfDirectoryGuard{
    fn open(parent:&Path)->Result<Self>{let guard=Self{entries:pdf_open_chain(parent)?};guard.verify()?;Ok(guard)}
    fn verify(&self)->Result<()>{
        let parent=&self.entries.last().ok_or_else(||invalid("Missing selected directory"))?.0;
        let now=pdf_open_chain(parent)?;
        if self.entries.len()!=now.len()||self.entries.iter().zip(now.iter()).any(|(before,after)|before.0!=after.0||before.2!=after.2){
            return Err(invalid("Selected directory or its ancestor changed"));
        }Ok(())
    }
    fn last(&self)->Result<&fs::File>{self.entries.last().map(|x|&x.1).ok_or_else(||invalid("Missing selected directory"))}
}
#[cfg(target_os="linux")]
pub(crate) struct ImagePdfSource{path:PathBuf,len:u64,source:image_pdf_media_snapshot::PinnedFile}
#[cfg(target_os="linux")]
impl ImagePdfSource{
    pub(crate) fn path(&self)->&Path{&self.path}
    pub(crate) fn len(&self)->u64{self.len}
    fn verify(&self,cancel:&CancelToken)->Result<()>{
        self.source.verify(cancel)?;
        if self.source.link_count()!=1{return Err(invalid("Image link count changed or hardlink is ambiguous"))}
        Ok(())
    }
    pub(crate) fn snapshot(self,cancel:&CancelToken)->Result<Vec<u8>>{
        self.verify(cancel)?;
        let mut bytes=Vec::with_capacity(self.len as usize);
        let mut buf=[0u8;65536];let mut remaining=self.len;
        let shared=self.source.handle();let mut file=shared.lock().map_err(|_|invalid("Selected descriptor unavailable"))?;
        while remaining>0{
            check_cancel(cancel)?;
            let n=remaining.min(buf.len() as u64) as usize;
            file.read_exact(&mut buf[..n])?;bytes.extend_from_slice(&buf[..n]);remaining-=n as u64;
        }
        drop(file);self.verify(cancel)?;Ok(bytes)
    }
}
#[cfg(target_os="linux")]
pub(crate) fn prepare_image_pdf_source(path:&Path,remaining:u64,cancel:&CancelToken)->Result<ImagePdfSource>{
    check_cancel(cancel)?;
    let limit=crate::image_pdf::MAX_IMAGE_SOURCE_BYTES.min(remaining);
    if !path.extension().and_then(|x|x.to_str()).is_some_and(|x|["png","jpg","jpeg"].iter().any(|e|x.eq_ignore_ascii_case(e))){return Err(invalid("Choose local JPEG or PNG images"))}
    // Shared helper obtains O_PATH/no-follow chain and reopens solely through
    // verified procfs descriptor. Full stamp includes inode, owner, mode,
    // links, nanosecond mtime AND ctime; restored-mtime rewrites fail closed.
    let source=image_pdf_media_snapshot::PinnedFile::open(path,cancel)?;
    let len=source.handle().lock().map_err(|_|invalid("Selected descriptor unavailable"))?.metadata()?.len();
    if len==0||len>limit||source.link_count()!=1{return Err(invalid("Image source exceeds file/batch limit or is a hardlink"))}
    let bound=ImagePdfSource{path:path.to_owned(),len,source};
    bound.verify(cancel)?;Ok(bound)
}

#[cfg(target_os="linux")]
pub(crate) struct PreparedExport{destination:PathBuf,leaf:String,guard:PdfDirectoryGuard}
#[cfg(target_os="linux")]
fn prepare_new_export(path:&Path,extension:&str)->Result<PreparedExport>{
    use rustix::fs::{statat,AtFlags};
    safe_absolute(path)?;
    let parent:PathBuf=path.parent().ok_or_else(||invalid("Choose a destination directory"))?.components().collect();
    let leaf=local_name(path.file_name().and_then(|v|v.to_str()).ok_or_else(||invalid("Choose a valid filename"))?)?.to_owned();
    let destination=parent.join(&leaf);
    if !destination.extension().and_then(|v|v.to_str()).is_some_and(|e|e.eq_ignore_ascii_case(extension)){return Err(invalid("Choose the matching file extension"))}
    let guard=PdfDirectoryGuard::open(&parent)?;
    match statat(guard.last()?,leaf.as_str(),AtFlags::SYMLINK_NOFOLLOW){
        Ok(_)=>return Err(ArchiveError::AlreadyExists(destination.display().to_string())),
        Err(rustix::io::Errno::NOENT)=>{},
        Err(e)=>return Err(io::Error::from(e).into()),
    }
    Ok(PreparedExport{destination,leaf,guard})
}
#[cfg(target_os="linux")]
fn publish_new_export_checked(target:PreparedExport,bytes:&[u8],reservation:&mut crate::jobs_dispatch::LegacyReservation,
    before_gate:impl FnOnce()->Result<()>,after_gate:impl FnOnce()->Result<()>)->Result<PathBuf>{
    use rustix::fs::{open,openat,linkat,fstatfs,AtFlags,Mode,OFlags};
    use std::{io::{Seek,SeekFrom},os::fd::AsRawFd};
    let PreparedExport{destination,leaf,guard}=target;
    guard.verify()?;
    let dir=guard.last()?;
    // Same established FluxProtect technique: anonymous O_TMPFILE on the
    // selected filesystem gives no mutable staging filename for an attacker
    // to replace. Unsupported filesystems fail closed; no weaker fallback.
    let fd=openat(dir,".",OFlags::TMPFILE|OFlags::RDWR|OFlags::CLOEXEC,Mode::RUSR|Mode::WUSR)
        .map_err(|_|invalid("Destination does not support safe anonymous publication"))?;
    let mut file=fs::File::from(fd);
    for chunk in bytes.chunks(64*1024){check_cancel(reservation.token())?;file.write_all(chunk)?;}
    file.flush()?;file.seek(SeekFrom::Start(0))?;
    let mut buf=[0u8;65536];
    for expected in bytes.chunks(buf.len()){
        check_cancel(reservation.token())?;
        file.read_exact(&mut buf[..expected.len()])?;
        if expected!=&buf[..expected.len()]{return Err(ArchiveError::CorruptArchive("Staged output bytes failed verification".into()))}
    }
    if file.read(&mut buf[..1])?!=0{return Err(ArchiveError::CorruptArchive("Staged output has extra bytes".into()))}
    file.sync_all()?;
    // Open and verify actual procfs descriptor directory. Link directly from
    // the still-held anonymous file descriptor into the held target dir.
    let proc=open("/proc/self/fd",OFlags::PATH|OFlags::DIRECTORY|OFlags::CLOEXEC,Mode::empty()).map_err(io::Error::from)?;
    if !fstatfs(&proc).is_ok_and(|s|s.f_type==rustix::fs::PROC_SUPER_MAGIC){return Err(invalid("Verified procfs descriptor directory unavailable"))}
    let number=file.as_raw_fd().to_string();
    let reopened=fs::File::from(openat(&proc,number.as_str(),OFlags::PATH|OFlags::CLOEXEC,Mode::empty()).map_err(io::Error::from)?);
    if pdf_guard_id(&file)?!=pdf_guard_id(&reopened)?{return Err(invalid("Staged descriptor identity changed"))}
    before_gate()?;guard.verify()?;
    // Registry mutex serializes accepted cancellation vs begin_commit.
    // Once committing, scoped cancellation returns TooLate, not false success.
    reservation.begin_verified_commit().map_err(job_archive_error)?;
    after_gate()?;guard.verify()?;
    linkat(&proc,number.as_str(),dir,leaf.as_str(),AtFlags::SYMLINK_FOLLOW)
        .map_err(|e|if e==rustix::io::Errno::EXIST{ArchiveError::AlreadyExists(destination.display().to_string())}else{invalid("Could not publish verified export without overwrite")})?;
    if let Err(e)=guard.verify(){return Err(ArchiveError::Other(format!("File saved in selected directory but original path changed. File retained. {e}")))}
    // Dropping the anonymous file after successful link keeps only output.
    drop(reopened);drop(file);
    if let Err(e)=reservation.finish_verified_success(){return Err(ArchiveError::Other(format!("File saved at {:?}; job receipt failed: {e:?}",destination)))}
    Ok(destination)
}
#[cfg(target_os="linux")]
pub(crate) fn prepare_new_pdf(path:&Path)->Result<PreparedExport>{prepare_new_export(path,"pdf")}
#[cfg(target_os="linux")]
pub(crate) fn write_prepared_pdf(target:PreparedExport,bytes:&[u8],reservation:&mut crate::jobs_dispatch::LegacyReservation)->Result<PathBuf>{
    if bytes.len()>64*1024*1024||!bytes.starts_with(b"%PDF-")||!bytes.ends_with(b"%%EOF\n"){return Err(invalid("Invalid or oversized generated PDF"))}
    publish_new_export_checked(target,bytes,reservation,||Ok(()),||Ok(()))
}
#[cfg(target_os="linux")]
pub(crate) fn prepare_new_page_png(path:&Path)->Result<PreparedExport>{prepare_new_export(path,"png")}
#[cfg(target_os="linux")]
pub(crate) fn write_prepared_page_png(target:PreparedExport,bytes:&[u8],reservation:&mut crate::jobs_dispatch::LegacyReservation)->Result<PathBuf>{
    if bytes.is_empty()||bytes.len()>crate::page_png::MAX_OUTPUT||!bytes.starts_with(b"\x89PNG\r\n\x1a\n"){return Err(invalid("Invalid bounded PNG"))}
    publish_new_export_checked(target,bytes,reservation,||Ok(()),||Ok(()))
}
#[cfg(all(test,target_os="linux"))]
mod image_pdf_export_tests{
    use super::*;
    use crate::jobs_dispatch::JobDispatch;
    const PDF:&[u8]=b"%PDF-1.4\n%%EOF\n";
    #[test]fn registry_cancel_before_gate_never_publishes_and_after_gate_too_late(){
        let d=tempfile::tempdir().unwrap();let root=d.path().canonicalize().unwrap();let p=root.join("page.pdf");
        let jobs=JobDispatch::default();let mut r=jobs.reserve_legacy().unwrap();let cancel=r.cancellation();
        let target=prepare_new_pdf(&p).unwrap();
        assert!(jobs.reserve_legacy().is_err());
        let res=publish_new_export_checked(target,PDF,&mut r,||{cancel.cancel().unwrap();Ok(())},||Ok(()));
        assert!(res.is_err());assert!(!p.exists());assert_eq!(fs::read_dir(&root).unwrap().count(),0);
        drop(r);
        let mut r=jobs.reserve_legacy().unwrap();let cancel=r.cancellation();let target=prepare_new_pdf(&p).unwrap();
        publish_new_export_checked(target,PDF,&mut r,||Ok(()),||{assert!(matches!(cancel.cancel(),Err(JobError::TooLate)));Ok(())}).unwrap();
        assert_eq!(fs::read(&p).unwrap(),PDF);assert!(prepare_new_pdf(&p).is_err());
    }
    #[test]fn directory_swap_after_staging_never_publishes(){
        let d=tempfile::tempdir().unwrap();let root=d.path().canonicalize().unwrap();let old=root.join("old");let moved=root.join("moved");
        fs::create_dir(&old).unwrap();let p=old.join("new.pdf");
        let jobs=JobDispatch::default();let mut r=jobs.reserve_legacy().unwrap();let target=prepare_new_pdf(&p).unwrap();
        assert!(publish_new_export_checked(target,PDF,&mut r,||{fs::rename(&old,&moved).unwrap();fs::create_dir(&old).unwrap();Ok(())},||Ok(())).is_err());
        assert!(!p.exists());assert!(!moved.join("new.pdf").exists());assert_eq!(fs::read_dir(moved).unwrap().count(),0);
    }
    #[test]fn same_size_restored_mtime_image_change_rejected(){
        let d=tempfile::tempdir().unwrap();let path=d.path().canonicalize().unwrap().join("image.png");
        fs::write(&path,b"image").unwrap();let token=CancelToken::new();let bound=prepare_image_pdf_source(&path,64,&token).unwrap();
        let mtime=fs::metadata(&path).unwrap().modified().unwrap();std::thread::sleep(std::time::Duration::from_millis(10));
        fs::write(&path,b"other").unwrap();fs::File::open(&path).unwrap().set_times(fs::FileTimes::new().set_modified(mtime)).unwrap();
        assert!(bound.snapshot(&token).is_err());
        let link=path.with_file_name("link.png");std::os::unix::fs::symlink(&path,&link).unwrap();assert!(prepare_image_pdf_source(&link,64,&token).is_err());
    }
    #[test]fn no_clobber_target_created_after_picker(){
        let d=tempfile::tempdir().unwrap();let p=d.path().canonicalize().unwrap().join("new.pdf");
        let jobs=JobDispatch::default();let mut r=jobs.reserve_legacy().unwrap();let target=prepare_new_pdf(&p).unwrap();
        fs::write(&p,b"existing").unwrap();assert!(write_prepared_pdf(target,PDF,&mut r).is_err());
        assert_eq!(fs::read(&p).unwrap(),b"existing");assert_eq!(fs::read_dir(d.path()).unwrap().count(),1);
    }
}
