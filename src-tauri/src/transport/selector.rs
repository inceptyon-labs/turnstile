//! Backend selection and fallback logic.
//!
//! Implements the backend selector that:
//! - Auto-selects SMB when available (preferred for speed)
//! - Falls back to HTTP when SMB fails
//! - Sticks with HTTP for the remainder of a job once fallen back

use super::{smb::SmbCopier, tus::TusClient, Backend, TransportError};
use crate::core::hash::HashAlgorithm;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Backend selector configuration
#[derive(Debug, Clone)]
pub struct BackendConfig {
    /// SMB mount path (e.g., /Volumes/backup)
    pub smb_mount_path: String,
    /// tus endpoint URL (e.g., http://unraid:1080/files/)
    pub tus_endpoint: String,
    /// Whether to prefer SMB over HTTP
    pub prefer_smb: bool,
}

/// Backend selector that chooses between SMB and HTTP
///
/// Once SMB fails mid-job, the selector will "stick" with HTTP
/// for the remainder of that job to avoid repeated failures.
pub struct BackendSelector {
    config: BackendConfig,
    smb_copier: Option<SmbCopier>,
    tus_client: TusClient,
    /// Whether SMB has failed for this job (sticky fallback)
    smb_failed: Arc<AtomicBool>,
}

impl BackendSelector {
    /// Create a new backend selector
    pub fn new(config: BackendConfig) -> Self {
        // Initialize SMB copier if mount path is configured
        let smb_copier = if !config.smb_mount_path.is_empty() {
            Some(SmbCopier::new(&config.smb_mount_path))
        } else {
            None
        };

        let tus_client = TusClient::new(&config.tus_endpoint);

        Self {
            config,
            smb_copier,
            tus_client,
            smb_failed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Select the best available backend
    ///
    /// Returns SMB if:
    /// - SMB is configured and preferred
    /// - SMB hasn't failed yet this job
    /// - SMB mount is accessible
    ///
    /// Otherwise returns HTTP
    pub async fn select(&self) -> Backend {
        // If SMB already failed this job, stick with HTTP
        if self.smb_failed.load(Ordering::SeqCst) {
            tracing::debug!("SMB previously failed, using HTTP");
            return Backend::Http;
        }

        // If SMB not configured or not preferred, use HTTP
        if !self.config.prefer_smb {
            tracing::debug!("SMB not preferred, using HTTP");
            return Backend::Http;
        }

        if self.smb_copier.is_none() {
            tracing::debug!("SMB not configured (empty mount path), using HTTP");
            return Backend::Http;
        }

        // Check if SMB is available
        if let Some(ref smb) = self.smb_copier {
            tracing::debug!(mount_path = %smb.mount_path().display(), "Checking SMB availability");
            if smb.is_available().await {
                tracing::info!(mount_path = %smb.mount_path().display(), "Selected SMB backend");
                return Backend::Smb;
            }
            tracing::warn!(mount_path = %smb.mount_path().display(), "SMB mount not available, falling back to HTTP");
        }

        Backend::Http
    }

    /// Mark SMB as failed for this job (triggers sticky fallback)
    pub fn mark_smb_failed(&self) {
        tracing::warn!("SMB failed, switching to HTTP for remainder of job");
        self.smb_failed.store(true, Ordering::SeqCst);
    }

    /// Reset the SMB failure state (for new job)
    pub fn reset_failure_state(&self) {
        self.smb_failed.store(false, Ordering::SeqCst);
    }

    /// Check if SMB has failed for this job
    pub fn is_smb_failed(&self) -> bool {
        self.smb_failed.load(Ordering::SeqCst)
    }

    /// Get the SMB copier (if configured)
    pub fn smb(&self) -> Option<&SmbCopier> {
        self.smb_copier.as_ref()
    }

    /// SMB mount root; destinations sent over HTTP are relative to it
    pub fn smb_mount_path(&self) -> &str {
        &self.config.smb_mount_path
    }

    /// Get the tus client
    pub fn tus(&self) -> &TusClient {
        &self.tus_client
    }

    /// Copy a file using SMB backend with automatic fallback detection
    ///
    /// Returns:
    /// - `Ok(CopyResult::Success(Backend::Smb, checksum))` - SMB copy succeeded
    /// - `Ok(CopyResult::NeedsFallback)` - SMB failed, caller should use HTTP
    /// - `Err(_)` - Unrecoverable error (includes cancellation)
    ///
    /// If SMB fails, this marks SMB as failed for the remainder of the job.
    pub async fn try_smb_copy<F, G>(
        &self,
        source: impl AsRef<Path>,
        dest: impl AsRef<Path>,
        checksum: &str,
        algorithm: HashAlgorithm,
        on_progress: Option<F>,
        on_finalize: Option<G>,
        cancellation_token: Option<CancellationToken>,
    ) -> Result<CopyResult, TransportError>
    where
        F: Fn(u64) + Send + 'static,
        G: FnOnce(u64, u64) + Send + 'static,
    {
        tracing::debug!(
            source = %source.as_ref().display(),
            dest = %dest.as_ref().display(),
            "try_smb_copy called"
        );

        // Check for cancellation
        if let Some(ref token) = cancellation_token {
            if token.is_cancelled() {
                return Err(TransportError::Canceled);
            }
        }

        // If SMB already failed this job, signal fallback immediately
        if self.smb_failed.load(Ordering::Acquire) {
            tracing::debug!("SMB already marked as failed for this job, returning NeedsFallback");
            return Ok(CopyResult::NeedsFallback);
        }

        // If SMB not configured, signal fallback
        let smb = match &self.smb_copier {
            Some(s) => {
                tracing::debug!(mount_path = %s.mount_path().display(), "SMB copier is configured");
                s
            }
            None => {
                tracing::debug!("No SMB copier configured, returning NeedsFallback");
                return Ok(CopyResult::NeedsFallback);
            }
        };

        // Check if SMB is available
        tracing::debug!(mount_path = %smb.mount_path().display(), "Checking if SMB is available...");
        if !smb.is_available().await {
            tracing::warn!(mount_path = %smb.mount_path().display(), "SMB mount not available (health probe failed), signaling fallback to HTTP");
            self.mark_smb_failed();
            return Ok(CopyResult::NeedsFallback);
        }
        tracing::debug!(mount_path = %smb.mount_path().display(), "SMB is available, proceeding with copy");

        // Try SMB copy with cancellation token
        let result = if let Some(progress) = on_progress {
            smb.copy_file_with_progress(source.as_ref(), dest.as_ref(), checksum, algorithm, progress, on_finalize, cancellation_token)
                .await
        } else {
            smb.copy_file(source.as_ref(), dest.as_ref(), checksum, algorithm, cancellation_token)
                .await
        };

        match result {
            Ok(computed_checksum) => Ok(CopyResult::Success(Backend::Smb, computed_checksum)),
            Err(TransportError::Canceled) => {
                tracing::info!("SMB copy was canceled");
                Err(TransportError::Canceled)
            }
            Err(e) => {
                tracing::error!("SMB copy failed: {}, signaling fallback to HTTP", e);
                self.mark_smb_failed();
                Ok(CopyResult::NeedsFallback)
            }
        }
    }

    /// Get the currently selected backend (for logging/metrics)
    pub async fn current_backend(&self) -> Backend {
        self.select().await
    }
}

/// Result of a copy operation attempt
#[derive(Debug, Clone)]
pub enum CopyResult {
    /// Copy succeeded with the given backend and computed checksum
    Success(Backend, String),
    /// SMB failed or unavailable, caller should use HTTP tus client
    NeedsFallback,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sticky_fallback() {
        let config = BackendConfig {
            smb_mount_path: String::new(),
            tus_endpoint: "http://localhost:1080/files/".to_string(),
            prefer_smb: false,
        };

        let selector = BackendSelector::new(config);

        // Initially not failed
        assert!(!selector.is_smb_failed());

        // Mark as failed
        selector.mark_smb_failed();
        assert!(selector.is_smb_failed());

        // Reset
        selector.reset_failure_state();
        assert!(!selector.is_smb_failed());
    }
}
