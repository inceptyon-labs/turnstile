pub mod http_download;
pub mod orchestrator;
pub mod selector;
pub mod smb;
pub mod tus;

use thiserror::Error;
use tokio_util::sync::CancellationToken;

/// Callbacks and cancellation for one transfer. `on_progress` gets the bytes copied
/// so far; `on_finalize` gets (file size, estimated flush ms) when SMB starts its close flush.
pub struct TransferHooks<F, G> {
    pub on_progress: Option<F>,
    pub on_finalize: Option<G>,
    pub cancel: Option<CancellationToken>,
}

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("SMB error: {0}")]
    Smb(String),
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("Checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("Backend unavailable: {0}")]
    Unavailable(String),
    #[error("Transfer canceled")]
    Canceled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Smb,
    Http,
}

impl Backend {
    pub fn as_str(&self) -> &'static str {
        match self {
            Backend::Smb => "smb",
            Backend::Http => "http",
        }
    }
}
