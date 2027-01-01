use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Archive container/compression format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    Zip,
    SevenZip,
    Tar,
    TarGz,
    TarXz,
    TarBz2,
    TarZst,
    Gz,
    Xz,
    Bz2,
    Zst,
    Rar,
    Iso,
    Wim,
    Cab,
    Msi,
    Unknown,
}

impl ArchiveFormat {
    pub fn can_create(self) -> bool {
        matches!(
            self,
            Self::Zip
                | Self::SevenZip
                | Self::Tar
                | Self::TarGz
                | Self::TarXz
                | Self::TarBz2
                | Self::TarZst
        )
    }

    pub fn default_extension(self) -> &'static str {
        match self {
            Self::Zip => ".zip",
            Self::SevenZip => ".7z",
            Self::Tar => ".tar",
            Self::TarGz => ".tar.gz",
            Self::TarXz => ".tar.xz",
            Self::TarBz2 => ".tar.bz2",
            Self::TarZst => ".tar.zst",
            Self::Gz => ".gz",
            Self::Xz => ".xz",
            Self::Bz2 => ".bz2",
            Self::Zst => ".zst",
            Self::Rar => ".rar",
            Self::Iso => ".iso",
            Self::Wim => ".wim",
            Self::Cab => ".cab",
            Self::Msi => ".msi",
            Self::Unknown => "",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::SevenZip => "7z",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarXz => "TAR.XZ",
            Self::TarBz2 => "TAR.BZ2",
            Self::TarZst => "TAR.ZST",
            Self::Gz => "GZIP",
            Self::Xz => "XZ",
            Self::Bz2 => "BZIP2",
            Self::Zst => "ZSTD",
            Self::Rar => "RAR",
            Self::Iso => "ISO",
            Self::Wim => "WIM",
            Self::Cab => "CAB",
            Self::Msi => "MSI",
            Self::Unknown => "Archive",
        }
    }
}

/// High-level human-friendly compression presets shown in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionProfile {
    /// Parallel standard ZIP / Zip64 (FluxZip native engine).
    FastZip,
    /// Multi-threaded 7z LZMA2 for smallest archive size.
    Smallest7z,
    /// Multi-threaded TAR.ZST for ultra-fast local backups.
    UltraFastZst,
    /// Custom user-chosen format & level.
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverwritePolicy {
    #[default]
    Error,
    Overwrite,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionSettings {
    pub format: ArchiveFormat,
    /// Compression level 0 (store) through 9 (smallest). Default: 6.
    pub level: u32,
    /// Worker thread count. 0 = auto (all available logical cores).
    pub threads: usize,
    /// Parallel block size in bytes for the ZIP engine (64 KiB .. 16 MiB). Default: 1 MiB.
    pub block_size: usize,
    /// Optional split volume size in bytes (e.g., 100 MiB). None = single file.
    pub volume_size: Option<u64>,
    /// Optional password for AES-256 encryption.
    #[serde(skip_serializing)]
    pub password: Option<String>,
    /// Encrypt archive headers / filenames (supported by `.7z`).
    pub encrypt_headers: bool,
    pub overwrite: OverwritePolicy,
    /// Internal-only exact file exclusion for safe staged replacement inside
    /// a selected folder. Never serialized or supplied by the UI.
    #[serde(skip)]
    pub excluded_input: Option<PathBuf>,
}

impl Default for CompressionSettings {
    fn default() -> Self {
        Self {
            format: ArchiveFormat::Zip,
            level: 6,
            threads: 0,
            block_size: 2 * 1024 * 1024, // 2 MiB
            volume_size: None,
            password: None,
            encrypt_headers: false,
            overwrite: OverwritePolicy::Error,
            excluded_input: None,
        }
    }
}

impl CompressionSettings {
    /// Validate requested options before allocating output or staging. A
    /// supplied empty password is not permission to create plaintext, and an
    /// unsupported encryption/splitting request must not be silently ignored.
    pub fn validate_format_options(&self) -> crate::Result<()> {
        use crate::ArchiveError;
        if !self.format.can_create() {
            return Err(ArchiveError::Unsupported(format!("Cannot create archive of format {}", self.format.display_name())));
        }
        if !matches!(self.format, ArchiveFormat::Zip | ArchiveFormat::SevenZip)
            && (self.password.is_some() || self.encrypt_headers)
        {
            return Err(ArchiveError::Unsupported(format!(
                "{} does not support password encryption or encrypted headers. Choose ZIP or 7z.", self.format.display_name(),
            )));
        }
        if matches!(self.format, ArchiveFormat::TarZst | ArchiveFormat::TarGz | ArchiveFormat::TarXz | ArchiveFormat::TarBz2)
            && self.volume_size.is_some()
        {
            return Err(ArchiveError::Unsupported(format!(
                "{} does not support split volumes. Choose ZIP or 7z.", self.format.display_name(),
            )));
        }
        if self.encrypt_headers && self.format != ArchiveFormat::SevenZip {
            return Err(ArchiveError::Unsupported("Encrypted headers are supported only by 7z".into()));
        }
        if self.password.as_ref().is_some_and(|p| p.trim().is_empty())
            || (self.encrypt_headers && self.password.is_none())
        {
            return Err(ArchiveError::PasswordRequired);
        }
        Ok(())
    }

    /// Match only the designated file, never other archives or directories.
    pub fn excludes_input(&self, path: &Path) -> bool {
        self.excluded_input.as_ref().is_some_and(|excluded| {
            path.file_name() == excluded.file_name()
                && path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_file())
                && (path == excluded || path.canonicalize().is_ok_and(|canonical| canonical == *excluded))
        })
    }

    pub fn from_profile(profile: CompressionProfile) -> Self {
        match profile {
            CompressionProfile::FastZip => Self {
                format: ArchiveFormat::Zip,
                level: 6,
                ..Self::default()
            },
            CompressionProfile::Smallest7z => Self {
                format: ArchiveFormat::SevenZip,
                level: 7,
                ..Self::default()
            },
            CompressionProfile::UltraFastZst => Self {
                format: ArchiveFormat::TarZst,
                level: 3,
                ..Self::default()
            },
            CompressionProfile::Custom => Self::default(),
        }
    }

    pub fn effective_threads(&self) -> usize {
        if self.threads == 0 {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        } else {
            self.threads.max(1)
        }
    }

    pub fn effective_block_size(&self) -> usize {
        self.block_size.clamp(64 * 1024, 16 * 1024 * 1024)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractOptions {
    pub output_dir: PathBuf,
    /// Optional list of entry paths/prefixes to extract. Empty = extract all.
    pub include: Vec<String>,
    pub threads: usize,
    #[serde(skip_serializing)]
    pub password: Option<String>,
    pub overwrite: OverwritePolicy,
}

impl ExtractOptions {
    pub fn effective_threads(&self) -> usize {
        if self.threads == 0 {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        } else {
            self.threads.max(1)
        }
    }
}

/// Metadata for one entry inside an archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEntry {
    pub path: String,
    pub is_dir: bool,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub modified: Option<DateTime<Utc>>,
    pub crc32: Option<u32>,
    pub encrypted: bool,
    pub method: String,
    pub has_block_index: bool,
}

/// Visual state of one cell in the BlockGrid progress visualization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockState {
    Pending,
    Active,
    Done,
}

/// Real-time progress event emitted during compress/extract/test.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub phase: String,
    pub bytes_processed: u64,
    pub total_bytes: u64,
    pub compressed_bytes: u64,
    pub files_processed: u64,
    pub total_files: u64,
    pub current_entry: Option<String>,
    pub speed_bytes_per_sec: f64,
    pub eta_seconds: Option<f64>,
    pub percent: f64,
    pub engine: String,
    /// Optional block grid state (up to 64 visual cells) for the BlockGrid UI.
    pub blocks_completed: u64,
    pub blocks_total: u64,
}

/// Final summary returned when an operation succeeds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationSummary {
    pub engine: String,
    pub format: ArchiveFormat,
    pub files_count: u64,
    #[serde(default)]
    pub directories_count: Option<u64>,
    #[serde(default)]
    pub destination_dir: Option<PathBuf>,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub elapsed_ms: u64,
    pub speed_bytes_per_sec: f64,
    pub ratio_percent: f64,
    pub output_paths: Vec<PathBuf>,
}

/// Result of listing an archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveListing {
    pub path: PathBuf,
    pub format: ArchiveFormat,
    pub engine: String,
    pub encrypted: bool,
    pub total_uncompressed: u64,
    pub total_compressed: u64,
    pub entries: Vec<ArchiveEntry>,
}
