//! Restore execution engine.
//!
//! Handles the actual file restoration:
//! - Downloads from SMB mount or HTTP server
//! - Decrypts if needed (Age encryption)
//! - Verifies checksum after download
//! - Reports progress
//!
//! Safety features:
//! - Atomic write pattern using temp files
//! - Cleanup on decryption failure
//! - Destination conflict detection
//! - Path traversal validation

use super::planner::{RestoreError, RestorePlan};
use crate::core::hash::hash_file;
use crate::crypto::age::{decrypt_file, CryptoError};
use crate::transport::Backend;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Temp file suffix for atomic operations
const TEMP_SUFFIX: &str = ".restore_tmp";

/// Buffer size for copy operations (1 MB)
const BUFFER_SIZE: usize = 1024 * 1024;

/// Result of a restore operation
#[derive(Debug)]
pub struct RestoreResult {
    pub file_id: String,
    pub local_path: PathBuf,
    pub bytes_restored: u64,
    pub was_encrypted: bool,
}

/// Progress callback for restore operations
pub type ProgressCallback = Box<dyn Fn(u64, u64) + Send>;

/// Restore executor for downloading and decrypting files
pub struct RestoreExecutor {
    smb_mount_path: Option<PathBuf>,
}

impl RestoreExecutor {
    pub fn new(smb_mount_path: Option<PathBuf>) -> Self {
        Self { smb_mount_path }
    }

    /// Execute a restore plan (sync version for use in spawn_blocking)
    pub fn execute_sync(
        &self,
        plan: RestorePlan,
        passphrase: Option<&str>,
        on_progress: Option<ProgressCallback>,
    ) -> Result<RestoreResult, RestoreError> {
        tracing::info!(
            file_id = %plan.file_id,
            dest = %plan.dest_path.display(),
            encrypted = plan.is_encrypted,
            "Starting restore"
        );

        // H3: Check destination doesn't already exist
        if plan.dest_path.exists() {
            return Err(RestoreError::DestinationExists(
                plan.dest_path.display().to_string(),
            ));
        }

        // Validate we can access the source
        let source_path = self.resolve_source_path(&plan)?;

        // Verify source exists
        if !source_path.exists() {
            return Err(RestoreError::NotFound(source_path.display().to_string()));
        }

        // Get file size for progress
        let file_size = fs::metadata(&source_path).map(|m| m.len()).unwrap_or(0);

        // Ensure destination directory exists
        if let Some(parent) = plan.dest_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                RestoreError::Transport(crate::transport::TransportError::Io(e))
            })?;
        }

        // If encrypted, we need passphrase
        if plan.is_encrypted && passphrase.is_none() {
            return Err(RestoreError::Decryption(CryptoError::Decryption(
                "Passphrase required for encrypted file".to_string(),
            )));
        }

        // C3: Use temp file for atomic write
        let temp_path = self.temp_path(&plan.dest_path);

        // Perform the copy/download to temp file
        let bytes_copied = match self.copy_file_atomic(
            &source_path,
            &temp_path,
            on_progress.as_ref(),
            file_size,
        ) {
            Ok(bytes) => bytes,
            Err(e) => {
                // Cleanup temp on failure
                let _ = fs::remove_file(&temp_path);
                return Err(e);
            }
        };

        // Decrypt if needed
        let final_path = if plan.is_encrypted {
            let passphrase = passphrase.unwrap(); // Safe: checked above

            // Determine decrypted output path
            let decrypted_path = self.get_decrypted_path(&plan);

            // C2: Cleanup temp file on decryption failure
            match decrypt_file(&temp_path, &decrypted_path, passphrase) {
                Ok(()) => {
                    // Remove temp encrypted file after successful decryption
                    let _ = fs::remove_file(&temp_path);
                    decrypted_path
                }
                Err(e) => {
                    // Cleanup on failure
                    let _ = fs::remove_file(&temp_path);
                    let _ = fs::remove_file(&decrypted_path);
                    return Err(RestoreError::Decryption(e));
                }
            }
        } else {
            // Not encrypted: atomic rename temp to final
            fs::rename(&temp_path, &plan.dest_path).map_err(|e| {
                let _ = fs::remove_file(&temp_path);
                RestoreError::Transport(crate::transport::TransportError::Io(e))
            })?;
            plan.dest_path.clone()
        };

        // C1: Use hash algorithm from plan, not hardcoded SHA-256
        let hash_result = hash_file(&final_path, plan.hash_algorithm).map_err(|e| {
            RestoreError::Transport(crate::transport::TransportError::Smb(format!(
                "Failed to hash restored file: {}",
                e
            )))
        })?;

        if hash_result.digest != plan.expected_checksum {
            tracing::error!(
                file_id = %plan.file_id,
                expected = %plan.expected_checksum,
                actual = %hash_result.digest,
                "Checksum verification failed"
            );
            // Clean up bad file
            let _ = fs::remove_file(&final_path);
            return Err(RestoreError::ChecksumMismatch);
        }

        tracing::info!(
            file_id = %plan.file_id,
            path = %final_path.display(),
            bytes = bytes_copied,
            "Restore completed successfully"
        );

        Ok(RestoreResult {
            file_id: plan.file_id,
            local_path: final_path,
            bytes_restored: bytes_copied,
            was_encrypted: plan.is_encrypted,
        })
    }

    /// Resolve the actual source path based on backend
    fn resolve_source_path(&self, plan: &RestorePlan) -> Result<PathBuf, RestoreError> {
        match plan.backend {
            Backend::Smb => {
                let mount = self.smb_mount_path.as_ref().ok_or_else(|| {
                    RestoreError::Transport(crate::transport::TransportError::Unavailable(
                        "SMB mount path not configured".to_string(),
                    ))
                })?;

                // M1: Validate no path traversal using lexical check
                // Check for suspicious patterns before joining
                if plan.source_path.contains("..") {
                    return Err(RestoreError::InvalidPath(
                        "Path traversal detected in source path".to_string(),
                    ));
                }

                let resolved = mount.join(&plan.source_path);

                // Additional check: if file exists, verify it's within mount
                if resolved.exists() {
                    if let Ok(canonical) = resolved.canonicalize() {
                        if let Ok(mount_canonical) = mount.canonicalize() {
                            if !canonical.starts_with(&mount_canonical) {
                                return Err(RestoreError::InvalidPath(
                                    "Path traversal detected in source path".to_string(),
                                ));
                            }
                        }
                    }
                }

                Ok(resolved)
            }
            Backend::Http => {
                // For HTTP, we would need to download first
                // In MVP, we only support SMB restore
                Err(RestoreError::Transport(
                    crate::transport::TransportError::Unavailable(
                        "HTTP restore not yet implemented".to_string(),
                    ),
                ))
            }
        }
    }

    /// Generate temp file path
    fn temp_path(&self, dest: &Path) -> PathBuf {
        let mut temp = dest.to_path_buf();
        let filename = temp
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        temp.set_file_name(format!("{}{}", filename, TEMP_SUFFIX));
        temp
    }

    /// Get decrypted output path using original filename if available
    fn get_decrypted_path(&self, plan: &RestorePlan) -> PathBuf {
        // M2: Use original_filename if available for proper extension handling
        if let Some(ref original) = plan.original_filename {
            if let Some(parent) = plan.dest_path.parent() {
                return parent.join(original);
            }
        }

        // Fallback: strip .age extension or append .decrypted
        let path = &plan.dest_path;
        if path.extension().map_or(false, |e| e == "age") {
            path.with_extension("")
        } else {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            path.with_file_name(format!("{}.decrypted", stem))
        }
    }

    /// Copy file with atomic temp pattern
    fn copy_file_atomic(
        &self,
        source: &Path,
        temp_dest: &Path,
        on_progress: Option<&ProgressCallback>,
        total_size: u64,
    ) -> Result<u64, RestoreError> {
        let mut src_file = fs::File::open(source).map_err(|e| {
            RestoreError::Transport(crate::transport::TransportError::Io(e))
        })?;

        let mut dest_file = fs::File::create(temp_dest).map_err(|e| {
            RestoreError::Transport(crate::transport::TransportError::Io(e))
        })?;

        let mut buffer = vec![0u8; BUFFER_SIZE];
        let mut total_written: u64 = 0;

        loop {
            let bytes_read = src_file.read(&mut buffer).map_err(|e| {
                RestoreError::Transport(crate::transport::TransportError::Io(e))
            })?;

            if bytes_read == 0 {
                break;
            }

            dest_file.write_all(&buffer[..bytes_read]).map_err(|e| {
                RestoreError::Transport(crate::transport::TransportError::Io(e))
            })?;

            total_written += bytes_read as u64;

            if let Some(callback) = on_progress {
                callback(total_written, total_size);
            }
        }

        // Sync to disk before any rename
        dest_file.sync_all().map_err(|e| {
            RestoreError::Transport(crate::transport::TransportError::Io(e))
        })?;

        Ok(total_written)
    }
}

/// Execute restore asynchronously (wraps blocking I/O)
pub async fn execute_restore_async(
    smb_mount_path: Option<PathBuf>,
    plan: RestorePlan,
    passphrase: Option<String>,
    on_progress: Option<ProgressCallback>,
) -> Result<RestoreResult, RestoreError> {
    tokio::task::spawn_blocking(move || {
        let exec = RestoreExecutor::new(smb_mount_path);
        exec.execute_sync(plan, passphrase.as_deref(), on_progress)
    })
    .await
    .map_err(|e| {
        RestoreError::Transport(crate::transport::TransportError::Smb(format!(
            "Task panicked: {}",
            e
        )))
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::hash::HashAlgorithm;
    use tempfile::TempDir;

    fn make_plan(
        source_path: &str,
        dest_path: PathBuf,
        checksum: String,
    ) -> RestorePlan {
        RestorePlan {
            file_id: "test-123".to_string(),
            source_path: source_path.to_string(),
            dest_path,
            backend: Backend::Smb,
            is_encrypted: false,
            expected_checksum: checksum,
            hash_algorithm: HashAlgorithm::Sha256,
            original_filename: None,
        }
    }

    #[test]
    fn test_resolve_source_path_smb() {
        let temp = TempDir::new().unwrap();
        let executor = RestoreExecutor::new(Some(temp.path().to_path_buf()));

        let plan = make_plan(
            "backup/file.txt",
            PathBuf::from("/restore/file.txt"),
            "abc".to_string(),
        );

        let resolved = executor.resolve_source_path(&plan).unwrap();
        assert_eq!(resolved, temp.path().join("backup/file.txt"));
    }

    #[test]
    fn test_resolve_source_path_http_not_implemented() {
        let executor = RestoreExecutor::new(None);

        let plan = RestorePlan {
            file_id: "test-123".to_string(),
            source_path: "backup/file.txt".to_string(),
            dest_path: PathBuf::from("/restore/file.txt"),
            backend: Backend::Http,
            is_encrypted: false,
            expected_checksum: "abc".to_string(),
            hash_algorithm: HashAlgorithm::Sha256,
            original_filename: None,
        };

        let result = executor.resolve_source_path(&plan);
        assert!(result.is_err());
    }

    #[test]
    fn test_execute_restore_unencrypted() {
        let temp = TempDir::new().unwrap();

        // Create a source file
        let source_dir = temp.path().join("backup");
        fs::create_dir_all(&source_dir).unwrap();
        let source_file = source_dir.join("test.txt");
        fs::write(&source_file, b"test content").unwrap();

        // Calculate checksum
        let hash = hash_file(&source_file, HashAlgorithm::Sha256).unwrap();

        let executor = RestoreExecutor::new(Some(temp.path().to_path_buf()));

        let dest_file = temp.path().join("restored/test.txt");
        let plan = make_plan("backup/test.txt", dest_file.clone(), hash.digest);

        let result = executor.execute_sync(plan, None, None).unwrap();

        assert!(dest_file.exists());
        assert_eq!(fs::read(&dest_file).unwrap(), b"test content");
        assert_eq!(result.bytes_restored, 12);
        assert!(!result.was_encrypted);
    }

    #[test]
    fn test_destination_exists_error() {
        let temp = TempDir::new().unwrap();

        // Create source
        let source_dir = temp.path().join("backup");
        fs::create_dir_all(&source_dir).unwrap();
        let source_file = source_dir.join("test.txt");
        fs::write(&source_file, b"test content").unwrap();

        // Create existing destination
        let dest_dir = temp.path().join("restored");
        fs::create_dir_all(&dest_dir).unwrap();
        let dest_file = dest_dir.join("test.txt");
        fs::write(&dest_file, b"existing content").unwrap();

        let hash = hash_file(&source_file, HashAlgorithm::Sha256).unwrap();
        let executor = RestoreExecutor::new(Some(temp.path().to_path_buf()));

        let plan = make_plan("backup/test.txt", dest_file.clone(), hash.digest);

        let result = executor.execute_sync(plan, None, None);
        assert!(matches!(result, Err(RestoreError::DestinationExists(_))));

        // Original file unchanged
        assert_eq!(fs::read(&dest_file).unwrap(), b"existing content");
    }

    #[test]
    fn test_temp_path_generation() {
        let executor = RestoreExecutor::new(None);
        let dest = PathBuf::from("/restore/test.txt");
        let temp = executor.temp_path(&dest);
        assert_eq!(temp.to_string_lossy(), "/restore/test.txt.restore_tmp");
    }

    #[test]
    fn test_get_decrypted_path_with_original() {
        let executor = RestoreExecutor::new(None);
        let plan = RestorePlan {
            file_id: "test".to_string(),
            source_path: "backup/file.age".to_string(),
            dest_path: PathBuf::from("/restore/file.age"),
            backend: Backend::Smb,
            is_encrypted: true,
            expected_checksum: "abc".to_string(),
            hash_algorithm: HashAlgorithm::Sha256,
            original_filename: Some("photo.jpg".to_string()),
        };

        let decrypted = executor.get_decrypted_path(&plan);
        assert_eq!(decrypted, PathBuf::from("/restore/photo.jpg"));
    }

    #[test]
    fn test_get_decrypted_path_strips_age() {
        let executor = RestoreExecutor::new(None);
        let plan = RestorePlan {
            file_id: "test".to_string(),
            source_path: "backup/file.jpg.age".to_string(),
            dest_path: PathBuf::from("/restore/file.jpg.age"),
            backend: Backend::Smb,
            is_encrypted: true,
            expected_checksum: "abc".to_string(),
            hash_algorithm: HashAlgorithm::Sha256,
            original_filename: None,
        };

        let decrypted = executor.get_decrypted_path(&plan);
        assert_eq!(decrypted, PathBuf::from("/restore/file.jpg"));
    }
}
