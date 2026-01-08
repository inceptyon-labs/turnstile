//! Safe file operations for move mode.
//!
//! Implements safe deletion of source files after verified transfer:
//! - Only delete after checksum verification passes
//! - Handle permission errors gracefully
//! - Log all delete operations

use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum FileOpsError {
    #[error("Permission denied: {0}")]
    PermissionDenied(String),
    #[error("File not found: {0}")]
    NotFound(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Checksum verification required before delete")]
    ChecksumNotVerified,
}

/// Result of a safe delete operation
#[derive(Debug, Clone)]
pub enum DeleteResult {
    /// File was successfully deleted
    Deleted,
    /// File was already gone (not an error for move operations)
    AlreadyGone,
    /// Delete failed but was non-critical (logged warning)
    FailedNonCritical(String),
}

/// Safely delete a source file after verified transfer.
///
/// This function should ONLY be called after checksum verification
/// has confirmed the destination file matches the source.
///
/// # Arguments
/// * `source` - Path to the source file to delete
/// * `checksum_verified` - Must be true to proceed (safety check)
///
/// # Returns
/// * `Ok(DeleteResult)` - Indicates outcome of delete attempt
/// * `Err(FileOpsError)` - Critical error that should stop the job
pub fn safe_delete_source(
    source: impl AsRef<Path>,
    checksum_verified: bool,
) -> Result<DeleteResult, FileOpsError> {
    let source = source.as_ref();

    // Safety check: never delete without verification
    if !checksum_verified {
        tracing::error!(
            path = %source.display(),
            "Attempted to delete source without checksum verification"
        );
        return Err(FileOpsError::ChecksumNotVerified);
    }

    // Check if file exists
    if !source.exists() {
        tracing::warn!(
            path = %source.display(),
            "Source file already gone during move operation"
        );
        return Ok(DeleteResult::AlreadyGone);
    }

    // Check if we have write permission to parent directory
    if let Some(parent) = source.parent() {
        let metadata = fs::metadata(parent);
        if let Err(e) = metadata {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                return Err(FileOpsError::PermissionDenied(format!(
                    "Cannot access parent directory: {}",
                    parent.display()
                )));
            }
        }
    }

    // Attempt delete
    match fs::remove_file(source) {
        Ok(()) => {
            tracing::info!(
                path = %source.display(),
                "Successfully deleted source file after verified transfer"
            );
            Ok(DeleteResult::Deleted)
        }
        Err(e) => {
            match e.kind() {
                std::io::ErrorKind::NotFound => {
                    // Race condition: file was deleted by something else
                    tracing::warn!(
                        path = %source.display(),
                        "Source file disappeared during delete attempt"
                    );
                    Ok(DeleteResult::AlreadyGone)
                }
                std::io::ErrorKind::PermissionDenied => {
                    // Permission error - report but don't crash
                    tracing::error!(
                        path = %source.display(),
                        error = %e,
                        "Permission denied when deleting source file"
                    );
                    Err(FileOpsError::PermissionDenied(format!(
                        "Cannot delete {}: {}",
                        source.display(),
                        e
                    )))
                }
                _ => {
                    // Other IO error - log and report
                    tracing::error!(
                        path = %source.display(),
                        error = %e,
                        "Failed to delete source file"
                    );
                    Err(FileOpsError::Io(e))
                }
            }
        }
    }
}

/// Delete source file asynchronously (wraps blocking I/O)
pub async fn safe_delete_source_async(
    source: impl AsRef<Path> + Send + 'static,
    checksum_verified: bool,
) -> Result<DeleteResult, FileOpsError> {
    let source = source.as_ref().to_path_buf();
    tokio::task::spawn_blocking(move || safe_delete_source(&source, checksum_verified))
        .await
        .map_err(|e| FileOpsError::Io(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("Task panicked: {}", e),
        )))?
}

/// Check if a file can likely be deleted (has write permission)
///
/// Note: This is a best-effort check. Due to supplementary groups and ACLs,
/// the actual delete may succeed even if this returns false, or fail even
/// if this returns true. The authoritative check is the actual delete attempt.
pub fn can_delete(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();

    if !path.exists() {
        return false;
    }

    // On Unix, try to access the parent directory for writing
    // This is more reliable than manual permission bit checks
    // because it accounts for supplementary groups and ACLs
    #[cfg(unix)]
    {
        if let Some(parent) = path.parent() {
            // Check if parent exists and we can potentially write to it
            if let Ok(metadata) = fs::metadata(parent) {
                // Quick check: if parent is readonly, we definitely can't delete
                if metadata.permissions().readonly() {
                    return false;
                }

                // Use access() system call for accurate permission check
                // This accounts for effective UID/GID and supplementary groups
                let parent_cstr = match std::ffi::CString::new(parent.as_os_str().as_encoded_bytes()) {
                    Ok(s) => s,
                    Err(_) => return false,
                };

                // W_OK = 2 (write permission check)
                let result = unsafe { libc::access(parent_cstr.as_ptr(), libc::W_OK) };
                return result == 0;
            }
        }
        return false;
    }

    #[cfg(not(unix))]
    {
        // On non-Unix, check if parent directory is not readonly
        if let Some(parent) = path.parent() {
            if let Ok(metadata) = fs::metadata(parent) {
                return !metadata.permissions().readonly();
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_safe_delete_requires_verification() {
        let temp = TempDir::new().unwrap();
        let file = temp.path().join("test.txt");
        fs::write(&file, b"test").unwrap();

        // Should fail without verification
        let result = safe_delete_source(&file, false);
        assert!(matches!(result, Err(FileOpsError::ChecksumNotVerified)));

        // File should still exist
        assert!(file.exists());
    }

    #[test]
    fn test_safe_delete_with_verification() {
        let temp = TempDir::new().unwrap();
        let file = temp.path().join("test.txt");
        fs::write(&file, b"test").unwrap();

        // Should succeed with verification
        let result = safe_delete_source(&file, true);
        assert!(matches!(result, Ok(DeleteResult::Deleted)));

        // File should be gone
        assert!(!file.exists());
    }

    #[test]
    fn test_safe_delete_already_gone() {
        let temp = TempDir::new().unwrap();
        let file = temp.path().join("nonexistent.txt");

        // Should return AlreadyGone for missing file
        let result = safe_delete_source(&file, true);
        assert!(matches!(result, Ok(DeleteResult::AlreadyGone)));
    }

    #[test]
    fn test_can_delete() {
        let temp = TempDir::new().unwrap();
        let file = temp.path().join("test.txt");
        fs::write(&file, b"test").unwrap();

        assert!(can_delete(&file));
        assert!(!can_delete(temp.path().join("nonexistent.txt")));
    }
}
