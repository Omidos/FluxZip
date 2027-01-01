//! Read-only shortcuts. Never create a directory, request permissions or execute a command.
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Serialize)]
pub struct QuickLocation {
    pub id: String,
    /// Canonical existing directory; the browser rechecks access when opening it.
    pub path: String,
    pub aliases: Vec<String>,
}

pub(crate) fn push_existing(
    result: &mut Vec<QuickLocation>,
    id: &str,
    path: Option<PathBuf>,
    alias: Option<&str>,
) {
    // Relative environment values must not accidentally refer to the current
    // working directory or a read-only installation directory.
    let Some(path) = path.filter(|p| p.is_absolute()) else { return };
    let Ok(path) = path.canonicalize() else { return };
    if !path.is_dir() { return }
    // Never round-trip a lossy pathname into a potentially different directory.
    let Some(path) = path.to_str() else { return };
    if let Some(existing) = result.iter_mut().find(|r| r.path == path) {
        if let Some(alias) = alias {
            if !existing.aliases.iter().any(|a| a == alias) {
                existing.aliases.push(alias.to_owned());
            }
        }
        return;
    }
    result.push(QuickLocation {
        id: id.into(),
        path: path.into(),
        aliases: alias.into_iter().map(str::to_owned).collect(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_redirected_unicode_locations_and_temp_aliases() {
        let fixture = tempfile::tempdir().unwrap();
        let same = fixture.path().join("Omdirigerad Åska");
        let separate = fixture.path().join("Andra mappen");
        std::fs::create_dir(&same).unwrap();
        std::fs::create_dir(&separate).unwrap();
        let mut found = vec![];
        push_existing(&mut found, "temp", Some(same.clone()), Some("%TEMP%"));
        push_existing(&mut found, "tmp", Some(same.clone()), Some("%TMP%"));
        push_existing(&mut found, "tmp", Some(same.clone()), Some("%TMP%"));
        push_existing(&mut found, "other", Some(separate), None);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].aliases, vec!["%TEMP%", "%TMP%"]);
        assert_eq!(found[0].path, same.canonicalize().unwrap().to_str().unwrap());
    }

    #[test]
    fn separate_temp_paths_remain_separate() {
        let fixture = tempfile::tempdir().unwrap();
        let temp = fixture.path().join("temp");
        let tmp = fixture.path().join("tmp");
        std::fs::create_dir(&temp).unwrap();
        std::fs::create_dir(&tmp).unwrap();
        let mut found = vec![];
        push_existing(&mut found, "temp", Some(temp), Some("%TEMP%"));
        push_existing(&mut found, "tmp", Some(tmp), Some("%TMP%"));
        assert_eq!(found.len(), 2);
        assert_ne!(found[0].path, found[1].path);
    }

    #[cfg(unix)]
    #[test]
    fn inaccessible_descendant_is_not_exposed_and_permissions_stay_unchanged() {
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().unwrap();
        let blocked = fixture.path().join("denied");
        let child = blocked.join("private");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let denied = child.canonicalize().is_err();
        let mut found = vec![];
        push_existing(&mut found, "private", Some(child), None);
        let mode = std::fs::metadata(&blocked).unwrap().permissions().mode() & 0o777;
        // Restore only the disposable fixture so its TempDir destructor can clean it.
        std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(mode, 0);
        if denied { assert!(found.is_empty()); }
    }

    #[test]
    fn missing_relative_and_files_are_not_navigable_shortcuts() {
        let fixture = tempfile::tempdir().unwrap();
        let file = fixture.path().join("file");
        std::fs::write(&file, b"unchanged").unwrap();
        let missing = fixture.path().join("missing");
        let mut found = vec![];
        push_existing(&mut found, "missing-env", None, None);
        push_existing(&mut found, "relative", Some(PathBuf::from("tmp")), None);
        push_existing(&mut found, "missing", Some(missing.clone()), None);
        push_existing(&mut found, "file", Some(file.clone()), None);
        assert!(found.is_empty());
        assert!(!missing.exists());
        assert_eq!(std::fs::read(file).unwrap(), b"unchanged");
    }
}
