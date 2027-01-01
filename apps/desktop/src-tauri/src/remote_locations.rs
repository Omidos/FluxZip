//! Cloud and network storage location adapter & capability matrix for FluxFiles (#24, #26).
//!
//! Pure-Rust, zero external dependencies, offline-safe.
//! - Never stores, logs, or accepts plaintext credentials in URLs or serialized records.
//! - Distinguishes local OS-mounted folders from confirmed remote synchronization.
//! - Never claims a protocol supports move-with-delete unless remote commit is confirmed.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteProtocol {
    LocalMountedCloud,
    Smb,
    Nfs,
    Ftp,
    Ftps,
    Sftp,
    WebDav,
    WebDavs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncConfidence {
    /// Local filesystem write only; remote cloud upload is managed externally and unconfirmed.
    LocalWriteOnly,
    /// Protocol supports confirmed direct write/stat against the remote host.
    RemoteConfirmed,
    /// Read-only or status unavailable while offline / disconnected.
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolCapabilities {
    pub protocol: RemoteProtocol,
    pub encrypted_transport: bool,
    pub supports_range_read: bool,
    pub supports_resume: bool,
    pub sync_confidence: SyncConfidence,
    pub safe_to_delete_source_after_move: bool,
    pub implemented_in_core: bool,
    pub status_reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedCloudFolder {
    pub provider: String,
    pub path: String,
    pub accessible: bool,
    pub sync_confidence: SyncConfidence,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedRemoteEndpoint {
    pub protocol: RemoteProtocol,
    pub host: String,
    pub port: Option<u16>,
    pub remote_path: String,
    pub capabilities: ProtocolCapabilities,
}

/// Return honest capability reporting for each network/cloud protocol (#24, #26).
pub fn capabilities_for(protocol: RemoteProtocol) -> ProtocolCapabilities {
    match protocol {
        RemoteProtocol::LocalMountedCloud => ProtocolCapabilities {
            protocol,
            encrypted_transport: false,
            supports_range_read: true,
            supports_resume: false,
            sync_confidence: SyncConfidence::LocalWriteOnly,
            safe_to_delete_source_after_move: false,
            implemented_in_core: true,
            status_reason: "Uses existing OS-mounted folder; remote upload status must be verified in the provider client.".into(),
        },
        RemoteProtocol::Smb => ProtocolCapabilities {
            protocol,
            encrypted_transport: false,
            supports_range_read: true,
            supports_resume: false,
            sync_confidence: SyncConfidence::Unconfirmed,
            safe_to_delete_source_after_move: false,
            implemented_in_core: false,
            status_reason: "Prefer OS-mounted SMB share (Windows UNC / Linux GVFS/CIFS). Native SMB client pending.".into(),
        },
        RemoteProtocol::Nfs => ProtocolCapabilities {
            protocol,
            encrypted_transport: false,
            supports_range_read: true,
            supports_resume: false,
            sync_confidence: SyncConfidence::Unconfirmed,
            safe_to_delete_source_after_move: false,
            implemented_in_core: false,
            status_reason: "Prefer OS-mounted NFS export. Native NFS client pending.".into(),
        },
        RemoteProtocol::Ftp => ProtocolCapabilities {
            protocol,
            encrypted_transport: false,
            supports_range_read: true,
            supports_resume: true,
            sync_confidence: SyncConfidence::Unconfirmed,
            safe_to_delete_source_after_move: false,
            implemented_in_core: false,
            status_reason: "Unencrypted legacy protocol; disabled by default unless explicitly confirmed.".into(),
        },
        RemoteProtocol::Ftps => ProtocolCapabilities {
            protocol,
            encrypted_transport: true,
            supports_range_read: true,
            supports_resume: true,
            sync_confidence: SyncConfidence::Unconfirmed,
            safe_to_delete_source_after_move: false,
            implemented_in_core: false,
            status_reason: "FTPS adapter not yet bundled in core.".into(),
        },
        RemoteProtocol::Sftp => ProtocolCapabilities {
            protocol,
            encrypted_transport: true,
            supports_range_read: true,
            supports_resume: true,
            sync_confidence: SyncConfidence::Unconfirmed,
            safe_to_delete_source_after_move: false,
            implemented_in_core: false,
            status_reason: "SFTP adapter not yet bundled in core; prefer OS-mounted SSHFS/GVFS.".into(),
        },
        RemoteProtocol::WebDav => ProtocolCapabilities {
            protocol,
            encrypted_transport: false,
            supports_range_read: true,
            supports_resume: false,
            sync_confidence: SyncConfidence::Unconfirmed,
            safe_to_delete_source_after_move: false,
            implemented_in_core: false,
            status_reason: "Unencrypted WebDAV; use WebDAVS (HTTPS) when available.".into(),
        },
        RemoteProtocol::WebDavs => ProtocolCapabilities {
            protocol,
            encrypted_transport: true,
            supports_range_read: true,
            supports_resume: false,
            sync_confidence: SyncConfidence::Unconfirmed,
            safe_to_delete_source_after_move: false,
            implemented_in_core: false,
            status_reason: "WebDAVS adapter not yet bundled in core; prefer OS-mounted share.".into(),
        },
    }
}

/// Parse and validate a remote endpoint URL without accepting embedded credentials.
pub fn parse_remote_endpoint(raw: &str) -> io::Result<ParsedRemoteEndpoint> {
    let trimmed = raw.trim();
    let (scheme, rest) = trimmed.split_once("://").ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "Enter a URL with a scheme such as sftp:// or webdavs://.")
    })?;
    let protocol = match scheme.to_ascii_lowercase().as_str() {
        "smb" => RemoteProtocol::Smb,
        "nfs" => RemoteProtocol::Nfs,
        "ftp" => RemoteProtocol::Ftp,
        "ftps" => RemoteProtocol::Ftps,
        "sftp" => RemoteProtocol::Sftp,
        "webdav" | "dav" => RemoteProtocol::WebDav,
        "webdavs" | "davs" => RemoteProtocol::WebDavs,
        other => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("Unsupported remote protocol scheme: {other}"),
            ))
        }
    };

    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Remote host is required."));
    }
    if authority.contains('@') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Do not embed usernames or passwords in URLs. Use OS credential prompts instead.",
        ));
    }
    if authority.chars().any(|c| c.is_whitespace() || c == '\0') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid characters in remote host."));
    }

    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Invalid remote port number."))?;
        if h.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Remote host is required."));
        }
        (h.to_owned(), Some(port))
    } else {
        (authority.to_owned(), None)
    };

    if path_part.split('/').any(|seg| seg == "..") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Path traversal ('..') is not allowed in remote paths.",
        ));
    }

    let capabilities = capabilities_for(protocol);
    Ok(ParsedRemoteEndpoint {
        protocol,
        host,
        port,
        remote_path: path_part.to_owned(),
        capabilities,
    })
}

/// Detect existing local cloud-sync folders under the provided home directory without network calls or sign-in prompts.
pub fn detect_local_cloud_folders(home: &Path) -> Vec<DetectedCloudFolder> {
    let candidates: [(&str, PathBuf); 5] = [
        ("OneDrive", home.join("OneDrive")),
        ("Dropbox", home.join("Dropbox")),
        ("Google Drive", home.join("Google Drive")),
        ("Nextcloud", home.join("Nextcloud")),
        ("iCloud Drive", home.join("Library/Mobile Documents/com~apple~CloudDocs")),
    ];

    let mut found = Vec::new();
    for (provider, path) in candidates {
        if path.is_dir() {
            found.push(DetectedCloudFolder {
                provider: provider.to_owned(),
                path: path.to_string_lossy().into_owned(),
                accessible: true,
                sync_confidence: SyncConfidence::LocalWriteOnly,
                note: "Local folder detected. FluxFiles cannot confirm cloud upload completion offline.".into(),
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "fluxfiles_remote_{label}_{}_{id}",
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
    fn parses_supported_schemes_and_reports_honest_capabilities() {
        let ep = parse_remote_endpoint("sftp://nas.local:2222/share/docs").unwrap();
        assert_eq!(ep.protocol, RemoteProtocol::Sftp);
        assert_eq!(ep.host, "nas.local");
        assert_eq!(ep.port, Some(2222));
        assert_eq!(ep.remote_path, "/share/docs");
        assert!(ep.capabilities.encrypted_transport);
        assert!(!ep.capabilities.safe_to_delete_source_after_move);
        assert!(!ep.capabilities.implemented_in_core);

        let dav = parse_remote_endpoint("davs://cloud.example/files").unwrap();
        assert_eq!(dav.protocol, RemoteProtocol::WebDavs);
        assert!(dav.capabilities.encrypted_transport);

        let ftp = parse_remote_endpoint("ftp://legacy.local/pub").unwrap();
        assert!(!ftp.capabilities.encrypted_transport);
    }

    #[test]
    fn rejects_embedded_credentials_traversal_and_unknown_schemes() {
        for bad in [
            "sftp://user:secret@nas.local/share",
            "smb://host/a/../b",
            "http://example.com/file",
            "ftp://host:notaport/x",
            "sftp:///missing-host",
            "not-a-url",
        ] {
            assert!(parse_remote_endpoint(bad).is_err(), "should reject {bad}");
        }
    }

    #[test]
    fn detects_existing_cloud_folders_as_local_write_only() {
        let home = TempDir::new("cloud");
        fs::create_dir_all(home.path().join("OneDrive")).unwrap();
        fs::create_dir_all(home.path().join("Nextcloud")).unwrap();
        let found = detect_local_cloud_folders(home.path());
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|c| c.sync_confidence == SyncConfidence::LocalWriteOnly));
        assert!(found.iter().any(|c| c.provider == "OneDrive"));
        assert!(found.iter().any(|c| c.provider == "Nextcloud"));
    }
}
