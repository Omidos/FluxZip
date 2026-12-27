//! Resolve destinations independent of the installed process working directory.
use std::{io, path::{Component, Path, PathBuf}};

pub fn resolve_destination(raw: &str, fallback: &Path) -> io::Result<PathBuf> {
    let candidate = Path::new(raw);
    if raw.trim().is_empty() || candidate.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Choose a destination folder and a valid name."));
    }
    if candidate.is_absolute() {
        return Ok(candidate.to_owned());
    }
    // A filename typed into the save field must not resolve against the executable's
    // (often read-only) installation directory. Other relative paths are ambiguous.
    let mut parts = candidate.components();
    if matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none() && fallback.is_absolute() {
        return Ok(fallback.join(candidate));
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, "Choose an absolute destination using the file picker."))
}

pub fn ensure_directory(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {}. Choose a folder you can write to.", path.display(), e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simple_name_uses_user_folder_not_working_directory() {
        let home = std::env::temp_dir();
        assert_eq!(resolve_destination("Årsrapport 2026.zip", &home).unwrap(), home.join("Årsrapport 2026.zip"));
        assert_eq!(resolve_destination(home.join("ny/Arkiv.zip").to_str().unwrap(), &home).unwrap(), home.join("ny/Arkiv.zip"));
    }
    #[test]
    fn rejects_blank_traversal_and_ambiguous_relative() {
        let home = std::env::temp_dir();
        for path in ["", " ", "../x.zip", "foo/bar.zip", "."] {
            assert!(resolve_destination(path, &home).is_err(), "{path}");
        }
    }
}
