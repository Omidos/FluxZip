//! Shared validation for archive names and declared output sizes.
use crate::{ArchiveError, Result};
use std::path::PathBuf;

/// The same portable path contract on every operating system. Never reinterpret
/// an absolute, traversal or Windows device/alternate stream path as relative.
pub fn safe_archive_path(raw: &str) -> Result<PathBuf> {
    let normal = raw.replace('\\', "/");
    let unsafe_path = || ArchiveError::CorruptArchive(format!("Unsafe path in archive: {raw}"));
    if normal.starts_with('/') || normal.contains('\0') {
        return Err(unsafe_path());
    }
    let mut path = PathBuf::new();
    for component in normal.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }
        if component == ".." || component.contains(':') || component.ends_with(['.', ' ']) {
            return Err(unsafe_path());
        }
        let stem = component
            .split('.')
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(
                &stem[3..],
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            ))
        {
            return Err(unsafe_path());
        }
        path.push(component);
    }
    Ok(path)
}

/// Reject overflow and implausible resource consumption before writing data.
/// Highly compressed small documents remain permitted. Large expansions are
/// subject to a 10,000:1 safety ceiling and 1 TiB hard output ceiling.
pub fn check_archive_size(bytes: u64, compressed: u64) -> Result<()> {
    if bytes > (1u64 << 40) || (bytes > (1u64 << 30) && bytes > compressed.saturating_mul(10_000)) {
        return Err(ArchiveError::InvalidInput(format!(
            "Archive expands to {bytes} bytes; extraction exceeds the safety limit"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_names() {
        for p in [
            "../escape",
            "/etc/passwd",
            "C:/escape",
            "\\\\server\\file",
            "a/../b",
            "NUL.txt",
            "foo:stream",
            "a/.. ",
        ] {
            assert!(safe_archive_path(p).is_err(), "{p}");
        }
        assert_eq!(
            safe_archive_path("Åäö och 😊/hello.txt").unwrap(),
            PathBuf::from("Åäö och 😊").join("hello.txt")
        );
    }
}
