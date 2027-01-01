use thiserror::Error;

/// Structured error type shared across all engines, CLI, and GUI.
#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Invalid arguments: {0}")]
    InvalidInput(String),

    #[error("Wrong or missing password")]
    WrongPassword,

    #[error("Password required for encrypted archive")]
    PasswordRequired,

    #[error("Corrupt archive: {0}")]
    CorruptArchive(String),

    #[error("Unsupported format or feature: {0}")]
    Unsupported(String),

    #[error("Destination already exists: {0}")]
    AlreadyExists(String),

    #[error("Another operation is running.")]
    Busy,

    #[error("Operation cancelled")]
    Cancelled,

    #[error("7-Zip backend unavailable: {0}")]
    BackendUnavailable(String),

    #[error("{0}")]
    Other(String),
}

impl ArchiveError {
    /// Standardized CLI exit code:
    /// 0 = success, 1 = general error, 2 = invalid usage,
    /// 3 = password error, 4 = corrupt archive, 5 = cancelled.
    pub fn exit_code(&self) -> i32 {
        match self {
            ArchiveError::InvalidInput(_) => 2,
            ArchiveError::WrongPassword | ArchiveError::PasswordRequired => 3,
            ArchiveError::CorruptArchive(_) => 4,
            ArchiveError::Cancelled => 5,
            _ => 1,
        }
    }

    pub fn code_str(&self) -> &'static str {
        match self {
            ArchiveError::Io(_) => "io_error",
            ArchiveError::InvalidInput(_) => "invalid_input",
            ArchiveError::WrongPassword => "wrong_password",
            ArchiveError::PasswordRequired => "password_required",
            ArchiveError::CorruptArchive(_) => "corrupt_archive",
            ArchiveError::Unsupported(_) => "unsupported",
            ArchiveError::AlreadyExists(_) => "already_exists",
            ArchiveError::Busy => "busy",
            ArchiveError::Cancelled => "cancelled",
            ArchiveError::BackendUnavailable(_) => "backend_unavailable",
            ArchiveError::Other(_) => "error",
        }
    }
}

pub type Result<T> = std::result::Result<T, ArchiveError>;
