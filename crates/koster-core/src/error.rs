use thiserror::Error;
use uuid::Uuid;

/// Unified error type for all `koster-core` operations.
#[derive(Debug, Error)]
pub enum KosterError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON serialization/deserialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("File hash mismatch: expected {expected}, actual {actual}")]
    HashMismatch { expected: String, actual: String },

    #[error("Invalid name: {0}")]
    InvalidName(String),

    #[error("Instance not found: {0}")]
    InstanceNotFound(String),

    #[error("Instance already exists: {0}")]
    InstanceAlreadyExists(String),

    #[error("Account not found: {0}")]
    AccountNotFound(Uuid),

    #[error("Network request failed after {attempts} attempts for {url}: {last_error}")]
    NetworkRetryExhausted {
        url: String,
        attempts: u32,
        last_error: String,
    },

    #[error("Authentication failed: {0}")]
    AuthError(String),

    #[error("Two-factor authentication code is required")]
    TwoFactorRequired,

    #[error("Unsupported mod loader: {0}")]
    UnsupportedLoader(String),

    #[error("Launch failed: {0}")]
    LaunchError(String),

    #[error("Archive error: {0}")]
    ArchiveError(String),

    #[error("CurseForge API key is missing: {0}")]
    ModApiKeyMissing(String),

    #[error("Mod '{mod_name}' does not allow automated distribution; download manually at {website_url}")]
    ModDistributionRestricted {
        mod_name: String,
        website_url: String,
    },

    #[error("No compatible version found: {0}")]
    ModNotCompatible(String),

    #[error("Operation cancelled")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, KosterError>;
