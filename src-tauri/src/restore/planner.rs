//! Restore planning and execution.

use crate::core::hash::{hash_file, HashAlgorithm};
use crate::transport::http_download::HttpDownloader;
use crate::transport::smb;
use crate::transport::Backend;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RestoreError {
    #[error("File not found on server: {0}")]
    NotFound(String),
    #[error("Transport error: {0}")]
    Transport(#[from] crate::transport::TransportError),
    #[error("Decryption error: {0}")]
    Decryption(#[from] crate::crypto::age::CryptoError),
    #[error("Checksum verification failed")]
    ChecksumMismatch,
    #[error("Checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatchDetails { expected: String, actual: String },
    #[error("Destination already exists: {0}")]
    DestinationExists(String),
    #[error("Invalid path: {0}")]
    InvalidPath(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

/// Restore plan for a single file
#[derive(Debug)]
pub struct RestorePlan {
    pub file_id: String,
    pub source_path: String,
    pub dest_path: PathBuf,
    pub backend: Backend,
    pub is_encrypted: bool,
    pub expected_checksum: String,
    /// Hash algorithm used for checksum (default SHA-256)
    pub hash_algorithm: HashAlgorithm,
    /// Original filename before encryption (for proper extension handling)
    pub original_filename: Option<String>,
}

/// Create restore plan based on file info and backend availability
pub fn plan_restore(
    file_id: &str,
    remote_path: &str,
    local_dest: PathBuf,
    is_encrypted: bool,
    checksum: &str,
    hash_algorithm: HashAlgorithm,
    original_filename: Option<String>,
    smb_available: bool,
) -> RestorePlan {
    RestorePlan {
        file_id: file_id.to_string(),
        source_path: remote_path.to_string(),
        dest_path: local_dest,
        backend: if smb_available { Backend::Smb } else { Backend::Http },
        is_encrypted,
        expected_checksum: checksum.to_string(),
        hash_algorithm,
        original_filename,
    }
}

/// Execute a restore plan
///
/// Downloads/copies the file from the server to the local destination,
/// verifies the checksum, and optionally decrypts.
pub async fn execute_restore<F>(
    plan: &RestorePlan,
    smb_mount_path: Option<&Path>,
    http_base_url: Option<&str>,
    on_progress: Option<F>,
) -> Result<RestoreResult, RestoreError>
where
    F: Fn(u64) + Send + 'static,
{
    // Check destination doesn't already exist
    if plan.dest_path.exists() {
        return Err(RestoreError::DestinationExists(
            plan.dest_path.display().to_string(),
        ));
    }

    // Ensure parent directory exists
    if let Some(parent) = plan.dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    match plan.backend {
        Backend::Smb => {
            execute_smb_restore(plan, smb_mount_path, on_progress).await
        }
        Backend::Http => {
            execute_http_restore(plan, http_base_url, on_progress).await
        }
    }
}

/// Execute restore via SMB copy
async fn execute_smb_restore<F>(
    plan: &RestorePlan,
    smb_mount_path: Option<&Path>,
    on_progress: Option<F>,
) -> Result<RestoreResult, RestoreError>
where
    F: Fn(u64) + Send + 'static,
{
    let mount_path = smb_mount_path.ok_or_else(|| {
        RestoreError::InvalidPath("SMB mount path not configured".to_string())
    })?;

    // Build full source path
    let source_path = if plan.source_path.starts_with('/') {
        PathBuf::from(&plan.source_path)
    } else {
        mount_path.join(&plan.source_path)
    };

    // Check source exists
    if !source_path.exists() {
        return Err(RestoreError::NotFound(source_path.display().to_string()));
    }

    // Copy file with progress
    let source = source_path.clone();
    let dest = plan.dest_path.clone();
    let bytes_copied = tokio::task::spawn_blocking(move || -> Result<u64, RestoreError> {
        let source_meta = std::fs::metadata(&source)?;
        let size = source_meta.len();

        let progress_cb: Option<smb::ProgressCallback> = on_progress.map(|f| {
            Box::new(f) as smb::ProgressCallback
        });

        smb::copy_file(&source, &dest, progress_cb, None, None)?;
        Ok(size)
    })
    .await
    .map_err(|e| RestoreError::InvalidPath(format!("Task panicked: {}", e)))??;

    // Verify checksum
    verify_checksum(&plan.dest_path, &plan.expected_checksum, plan.hash_algorithm).await?;

    Ok(RestoreResult {
        file_id: plan.file_id.clone(),
        bytes_restored: bytes_copied,
        backend_used: Backend::Smb,
    })
}

/// Execute restore via HTTP download with Range header support
async fn execute_http_restore<F>(
    plan: &RestorePlan,
    http_base_url: Option<&str>,
    on_progress: Option<F>,
) -> Result<RestoreResult, RestoreError>
where
    F: Fn(u64) + Send + 'static,
{
    let base_url = http_base_url.ok_or_else(|| {
        RestoreError::InvalidPath("HTTP base URL not configured".to_string())
    })?;

    let downloader = HttpDownloader::new(base_url);

    // Check if file exists on server
    match downloader.get_file_info(&plan.source_path).await {
        Ok(_info) => {}
        Err(crate::transport::TransportError::Http(msg)) if msg.contains("not found") => {
            return Err(RestoreError::NotFound(plan.source_path.clone()));
        }
        Err(e) => return Err(e.into()),
    }

    // Download file with progress
    let bytes_downloaded = downloader
        .download_file(&plan.source_path, &plan.dest_path, 0, on_progress)
        .await?;

    // Verify checksum
    verify_checksum(&plan.dest_path, &plan.expected_checksum, plan.hash_algorithm).await?;

    Ok(RestoreResult {
        file_id: plan.file_id.clone(),
        bytes_restored: bytes_downloaded,
        backend_used: Backend::Http,
    })
}

/// Verify file checksum matches expected
async fn verify_checksum(
    path: &Path,
    expected: &str,
    algorithm: HashAlgorithm,
) -> Result<(), RestoreError> {
    let path = path.to_path_buf();
    let expected = expected.to_string();

    let result = tokio::task::spawn_blocking(move || hash_file(&path, algorithm))
        .await
        .map_err(|e| RestoreError::InvalidPath(format!("Hash task panicked: {}", e)))?
        .map_err(|e| RestoreError::InvalidPath(format!("Hash failed: {}", e)))?;

    if result.digest != expected {
        return Err(RestoreError::ChecksumMismatchDetails {
            expected,
            actual: result.digest,
        });
    }

    Ok(())
}

/// Result of a successful restore operation
#[derive(Debug)]
pub struct RestoreResult {
    pub file_id: String,
    pub bytes_restored: u64,
    pub backend_used: Backend,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_plan_restore_smb() {
        let plan = plan_restore(
            "file-123",
            "/mnt/storage/backup/file.txt",
            PathBuf::from("/Users/test/restored.txt"),
            false,
            "abc123",
            HashAlgorithm::Sha256,
            None,
            true,
        );

        assert_eq!(plan.backend, Backend::Smb);
        assert!(!plan.is_encrypted);
        assert_eq!(plan.hash_algorithm, HashAlgorithm::Sha256);
    }

    #[test]
    fn test_plan_restore_http_fallback() {
        let plan = plan_restore(
            "file-123",
            "/mnt/storage/backup/file.txt",
            PathBuf::from("/Users/test/restored.txt"),
            true,
            "abc123",
            HashAlgorithm::Blake3,
            Some("original.txt".to_string()),
            false,
        );

        assert_eq!(plan.backend, Backend::Http);
        assert!(plan.is_encrypted);
        assert_eq!(plan.hash_algorithm, HashAlgorithm::Blake3);
        assert_eq!(plan.original_filename, Some("original.txt".to_string()));
    }
}
