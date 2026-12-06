use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors returned by the configuration engine.
///
/// Variants deliberately carry no credential material. Command output that is
/// included in a message must already have passed through
/// [`crate::core::redaction::redact_text`].
#[derive(Debug, thiserror::Error)]
pub enum Error
{
    #[error("I/O error at {path}: {source}")]
    Io
    {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Could not parse {path}: {message}")]
    Parse
    {
        path: PathBuf, message: String
    },

    #[error("Unsupported operation for {target}/{tool}: {reason}")]
    Unsupported
    {
        target: String, tool: String, reason: String
    },

    #[error("Unsupported config schema version {found}; this build supports version {supported}")]
    ConfigVersion
    {
        found: u32, supported: u32
    },

    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("Credential storage is not available: {0}")]
    CredentialStoreUnavailable(String),

    #[error("Credential error: {0}")]
    Credential(String),

    #[error("Credential is missing for profile {0}")]
    MissingCredential(String),

    #[error("Command failed for {target} during {stage}: {message}")]
    Command
    {
        target: String, stage: String, message: String
    },

    #[error("Command timed out for {target} during {stage} after {seconds} seconds")]
    CommandTimeout
    {
        target: String, stage: String, seconds: u64
    },

    #[error("External changes conflict with the desired state for {tool}: {details}")]
    ExternalConflict
    {
        tool: String, details: String
    },

    #[error("Native file {path} cannot be parsed: {reason}")]
    CorruptNativeFile
    {
        path: PathBuf, reason: String
    },

    #[error("Verification failed for {tool}: {message}")]
    Verification
    {
        tool: String, message: String
    },

    #[error("Target not found: {0}")]
    TargetNotFound(String),

    #[error("Profile not found: {0}")]
    ProfileNotFound(String),

    #[error("TOML target is not compatible: {0}")]
    TomlCompatibility(String),

    #[error("Backup error: {0}")]
    Backup(String),

    #[error("Backup was not found: {0}")]
    BackupNotFound(String),

    #[error("Backup does not match this target/tool: {0}")]
    BackupMismatch(String),

    #[error("Secret-bearing backups require credential storage: {0}")]
    SecretBackupUnavailable(String),

    #[error("{message}; the previous native files were restored")]
    RolledBack
    {
        message: String
    },

    #[error("{message}; restoring the previous native files also failed: {rollback_error}")]
    RollbackFailed
    {
        message: String, rollback_error: String
    },

    #[error("This native file is managed by another tool and will not be modified: {0}")]
    ExternallyManaged(PathBuf),

    #[error("{0}")]
    Other(String),
}

impl Error
{
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self
    {
        Self::Io { path: path.into(), source }
    }

    pub fn parse(path: impl Into<PathBuf>, message: impl Into<String>) -> Self
    {
        Self::Parse {
            path: path.into(),
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self
    {
        Self::InvalidConfig(message.into())
    }

    /// A stable, non-secret category used by the GUI for localization.
    pub fn category(&self) -> &'static str
    {
        match self {
            Self::Io { .. } => "io",
            Self::Parse { .. } => "parse",
            Self::Unsupported { .. } => "unsupported",
            Self::ConfigVersion { .. } => "config_version",
            Self::InvalidConfig(_) => "invalid_config",
            Self::CredentialStoreUnavailable(_) => "credential_store_unavailable",
            Self::Credential(_) => "credential",
            Self::MissingCredential(_) => "missing_credential",
            Self::Command { .. } => "command",
            Self::CommandTimeout { .. } => "command_timeout",
            Self::ExternalConflict { .. } => "external_conflict",
            Self::CorruptNativeFile { .. } => "corrupt_native_file",
            Self::Verification { .. } => "verification",
            Self::TargetNotFound(_) => "target_not_found",
            Self::ProfileNotFound(_) => "profile_not_found",
            Self::TomlCompatibility(_) => "toml_compatibility",
            Self::Backup(_) => "backup",
            Self::BackupNotFound(_) => "backup_not_found",
            Self::BackupMismatch(_) => "backup_mismatch",
            Self::SecretBackupUnavailable(_) => "secret_backup_unavailable",
            Self::RolledBack { .. } => "rolled_back",
            Self::RollbackFailed { .. } => "rollback_failed",
            Self::ExternallyManaged(_) => "externally_managed",
            Self::Other(_) => "other",
        }
    }
}

impl From<crate::core::credentials::CredentialError> for Error
{
    fn from(value: crate::core::credentials::CredentialError) -> Self
    {
        match value {
            crate::core::credentials::CredentialError::Unavailable(message) => Self::CredentialStoreUnavailable(message),
            crate::core::credentials::CredentialError::Backend(message) => Self::Credential(message),
        }
    }
}
