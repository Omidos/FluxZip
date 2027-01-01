//! Virtual folder drives for FluxFiles (#34).
//!
//! Creates direct in-app virtual drive mappings to ordinary folders without
//! copying data, creating disk images, installing drivers, or requiring admin
//! privileges. Unmounting removes only the mapping — original files are never
//! deleted or modified by registry operations.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Explicit visibility scope so FluxFiles never confuses an in-app alias with an OS drive letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VirtualDriveScope {
    FluxFilesOnly,
    OsUserMapped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualDrive {
    pub id: String,
    pub name: String,
    pub target_path: String,
    pub read_only: bool,
    pub persist: bool,
    pub scope: VirtualDriveScope,
    #[serde(default)]
    pub os_drive_letter: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VirtualDriveRegistry {
    pub drives: Vec<VirtualDrive>,
    #[serde(default)]
    next_id: u64,
}

impl VirtualDriveRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a direct folder mapping. Does not copy data or follow lost targets automatically.
    pub fn mount(
        &mut self,
        name: &str,
        target: &Path,
        read_only: bool,
        persist: bool,
    ) -> io::Result<VirtualDrive> {
        let clean_name = validate_drive_name(name)?;
        if !target.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose an absolute folder path for the virtual drive.",
            ));
        }
        let meta = fs::metadata(target).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("Target folder unavailable ({}): {e}", target.display()),
            )
        })?;
        if !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Virtual drive target must be an existing directory.",
            ));
        }
        let canonical = fs::canonicalize(target)?;
        let canonical_str = canonical.to_string_lossy().into_owned();

        if self
            .drives
            .iter()
            .any(|d| d.name.eq_ignore_ascii_case(&clean_name))
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("A virtual drive named '{clean_name}' already exists."),
            ));
        }
        if self.drives.iter().any(|d| d.target_path == canonical_str) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "This folder is already mounted as a virtual drive.",
            ));
        }

        self.next_id += 1;
        let drive = VirtualDrive {
            id: format!("vd-{}", self.next_id),
            name: clean_name,
            target_path: canonical_str,
            read_only,
            persist,
            scope: VirtualDriveScope::FluxFilesOnly,
            os_drive_letter: None,
        };
        self.drives.push(drive.clone());
        Ok(drive)
    }

    /// Rename an existing virtual drive without changing the underlying folder.
    pub fn rename(&mut self, id: &str, new_name: &str) -> io::Result<VirtualDrive> {
        let clean_name = validate_drive_name(new_name)?;
        if self
            .drives
            .iter()
            .any(|d| d.id != id && d.name.eq_ignore_ascii_case(&clean_name))
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("A virtual drive named '{clean_name}' already exists."),
            ));
        }
        let drive = self
            .drives
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Virtual drive not found."))?;
        drive.name = clean_name;
        Ok(drive.clone())
    }

    /// Update the read-only flag for a mounted virtual drive.
    pub fn set_read_only(&mut self, id: &str, read_only: bool) -> io::Result<VirtualDrive> {
        let drive = self
            .drives
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Virtual drive not found."))?;
        drive.read_only = read_only;
        Ok(drive.clone())
    }

    /// Unmount removes only the virtual drive entry; original files are never touched.
    pub fn unmount(&mut self, id: &str) -> io::Result<VirtualDrive> {
        let idx = self
            .drives
            .iter()
            .position(|d| d.id == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Virtual drive not found."))?;
        Ok(self.drives.remove(idx))
    }

    /// Check whether a drive's target folder is currently accessible without redirecting.
    pub fn is_accessible(&self, id: &str) -> io::Result<bool> {
        let drive = self
            .drives
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Virtual drive not found."))?;
        Ok(Path::new(&drive.target_path).is_dir())
    }

    /// Persist only entries marked `persist: true` using an atomic temp-file swap.
    pub fn save_to_file(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let persisted = VirtualDriveRegistry {
            drives: self.drives.iter().filter(|d| d.persist).cloned().collect(),
            next_id: self.next_id,
        };
        let json = serde_json::to_vec_pretty(&persisted)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let tmp = temp_sibling(path);
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)
    }

    /// Load persisted virtual drives from JSON. Returns an empty registry if the file does not exist.
    pub fn load_from_file(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => {
                let mut reg: Self = serde_json::from_slice(&bytes)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                // Recompute next_id safely if missing or behind loaded entries.
                let max_id = reg
                    .drives
                    .iter()
                    .filter_map(|d| d.id.strip_prefix("vd-")?.parse::<u64>().ok())
                    .max()
                    .unwrap_or(0);
                if reg.next_id < max_id {
                    reg.next_id = max_id;
                }
                Ok(reg)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::new()),
            Err(e) => Err(e),
        }
    }
}

fn validate_drive_name(raw: &str) -> io::Result<String> {
    let name = raw.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > 64
        || name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '\0'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose a valid virtual drive name (no slashes, colons, or '..').",
        ));
    }
    Ok(name.to_owned())
}

fn temp_sibling(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| format!(".{}.tmp", n.to_string_lossy()))
        .unwrap_or_else(|| ".virtual_drives.tmp".to_owned());
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "fluxfiles_vdrive_{label}_{}_{id}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn mount_rename_readonly_and_unmount_preserve_original() {
        let root = TempDir::new("basic");
        let project = root.path().join("Årsprojekt 2027");
        fs::create_dir_all(&project).unwrap();
        let sentinel = project.join("important.txt");
        fs::write(&sentinel, b"do not lose me").unwrap();

        let mut reg = VirtualDriveRegistry::new();
        let vd = reg.mount("Projekt", &project, false, true).unwrap();
        assert_eq!(vd.scope, VirtualDriveScope::FluxFilesOnly);
        assert!(vd.os_drive_letter.is_none());
        assert!(reg.is_accessible(&vd.id).unwrap());

        // Duplicate name (case-insensitive) and duplicate target must be rejected.
        assert!(reg.mount("projekt", &root.path(), false, false).is_err());
        assert!(reg.mount("Annan", &project, false, false).is_err());

        let renamed = reg.rename(&vd.id, "Arkiv-Projekt").unwrap();
        assert_eq!(renamed.name, "Arkiv-Projekt");
        let ro = reg.set_read_only(&vd.id, true).unwrap();
        assert!(ro.read_only);

        // Unmount must remove ONLY the mapping and leave original data intact.
        reg.unmount(&vd.id).unwrap();
        assert!(reg.drives.is_empty());
        assert_eq!(fs::read(&sentinel).unwrap(), b"do not lose me");
    }

    #[test]
    fn rejects_invalid_names_relative_paths_and_missing_targets() {
        let root = TempDir::new("invalid");
        let mut reg = VirtualDriveRegistry::new();
        for bad in ["", " ", "..", "a/b", "C:", "bad\\name"] {
            assert!(reg.mount(bad, root.path(), false, false).is_err(), "accepted {bad}");
        }
        assert!(reg.mount("Rel", Path::new("relative/dir"), false, false).is_err());
        assert!(reg.mount("Missing", &root.path().join("nope"), false, false).is_err());
    }

    #[test]
    fn persists_only_persistent_drives_and_detects_moved_source() {
        let root = TempDir::new("persist");
        let dir_keep = root.path().join("keep");
        let dir_temp = root.path().join("temp");
        fs::create_dir_all(&dir_keep).unwrap();
        fs::create_dir_all(&dir_temp).unwrap();
        let state_file = root.path().join("virtual_drives.json");

        let mut reg = VirtualDriveRegistry::new();
        let kept = reg.mount("Keep", &dir_keep, true, true).unwrap();
        let _temp = reg.mount("TempOnly", &dir_temp, false, false).unwrap();
        reg.save_to_file(&state_file).unwrap();

        let loaded = VirtualDriveRegistry::load_from_file(&state_file).unwrap();
        assert_eq!(loaded.drives.len(), 1);
        assert_eq!(loaded.drives[0].id, kept.id);
        assert!(loaded.drives[0].read_only);
        assert!(loaded.is_accessible(&kept.id).unwrap());

        // Move/remove original source: must report inaccessible without auto-redirect.
        fs::remove_dir_all(&dir_keep).unwrap();
        assert!(!loaded.is_accessible(&kept.id).unwrap());
    }
}
