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

/// Maximum number of nodes or input entries shown in the read-only virtual filesystem.
pub const VFS_NODE_LIMIT: usize = 200_000;
pub const PREVIEW_BYTE_LIMIT: u64 = 4 * 1024 * 1024;

/// Canonical slash-delimited virtual name. This is a label, never a filesystem destination.
pub fn vfs_name(raw: &str) -> Result<String> {
    if raw.len() > 4096 || raw.chars().any(|c| c.is_control()) {
        return Err(ArchiveError::CorruptArchive("Archive entry name is too long or contains control characters".into()));
    }
    let path = safe_archive_path(raw)?;
    let mut parts = Vec::new();
    for component in path.components() {
        let std::path::Component::Normal(part) = component else {
            return Err(ArchiveError::CorruptArchive("Non-relative archive entry".into()));
        };
        let part = part.to_str().ok_or_else(|| ArchiveError::CorruptArchive("Non-UTF-8 archive entry".into()))?;
        parts.push(part);
    }
    if parts.len() > 128 {
        return Err(ArchiveError::CorruptArchive("Archive entry exceeds the depth limit".into()));
    }
    Ok(parts.join("/"))
}

/// Validate a complete archive namespace, including implicitly created folders. Reject
/// duplicate names, aliases that would collide on a case-insensitive platform, and
/// a regular file serving as another file's parent. Root directory markers are ignored.
pub fn vfs_validate<'a>(entries: impl IntoIterator<Item = (&'a str, bool)>) -> Result<()> {
    use std::collections::BTreeMap;
    #[derive(Debug)]
    struct Node { name: String, directory: bool, explicit: bool }
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    let mut name_bytes = 0usize;
    for (count, (raw, is_dir)) in entries.into_iter().enumerate() {
        if count >= VFS_NODE_LIMIT {
            return Err(ArchiveError::InvalidInput("Too many entries for the virtual filesystem".into()));
        }
        let name = vfs_name(raw)?;
        if name.is_empty() {
            if is_dir { continue; }
            return Err(ArchiveError::CorruptArchive("Empty archive file name".into()));
        }
        let mut current = String::new();
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            if !current.is_empty() { current.push('/'); }
            current.push_str(part);
            let final_entry = parts.peek().is_none();
            let directory = !final_entry || is_dir;
            let key = current.to_lowercase();
            if let Some(node) = nodes.get_mut(&key) {
                if node.name != current || node.directory != directory || (final_entry && node.explicit) {
                    return Err(ArchiveError::CorruptArchive(format!("Ambiguous archive path: {current}")));
                }
                if final_entry { node.explicit = true; }
            } else {
                name_bytes = name_bytes.saturating_add(current.len()).saturating_add(key.len());
                if nodes.len() >= VFS_NODE_LIMIT || name_bytes > 32 * 1024 * 1024 {
                    return Err(ArchiveError::InvalidInput("Virtual filesystem index exceeds the safety limit".into()));
                }
                nodes.insert(key, Node { name: current.clone(), directory, explicit: final_entry });
            }
        }
    }
    Ok(())
}
