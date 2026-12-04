//! Transfer orchestration for coordinating backends and move mode.
//!
//! The orchestrator handles the complete file transfer lifecycle:
//! 1. Encrypt file if requested
//! 2. Select backend (SMB preferred, HTTP fallback)
//! 3. Copy with checksum verification
//! 4. Delete source if move mode and verification passed
//!
//! This ensures the critical safety invariant: source files are ONLY
//! deleted after checksum verification confirms successful transfer.

use super::selector::{BackendConfig, BackendSelector, CopyResult};
use super::tus::UploadMetadata;
use super::TransportError;
use crate::core::file_ops::{safe_delete_source_async, DeleteResult, FileOpsError};
use crate::core::hash::{hash_file, hash_file_full_and_partial, hash_file_partial, HashAlgorithm, PartialHashResult};
use crate::core::queue::TransferMode;
use crate::crypto::age::{encrypt_file, CryptoError};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

/// Errors from the transfer orchestrator
#[derive(Debug, Error)]
pub enum OrchestratorError {
    #[error("Transport error: {0}")]
    Transport(TransportError),
    #[error("File operation error: {0}")]
    FileOps(#[from] FileOpsError),
    #[error("Source file not found: {0}")]
    SourceNotFound(String),
    #[error("Encryption error: {0}")]
    Encryption(#[from] CryptoError),
    #[error("Hash error: {0}")]
    Hash(String),
    #[error("Transfer canceled")]
    Canceled,
}

impl From<TransportError> for OrchestratorError {
    fn from(err: TransportError) -> Self {
        match err {
            TransportError::Canceled => OrchestratorError::Canceled,
            other => OrchestratorError::Transport(other),
        }
    }
}

/// Result of a completed transfer
#[derive(Debug, Clone)]
pub struct TransferResult {
    /// Which backend was used
    pub backend: TransferBackend,
    /// Bytes transferred
    pub bytes_transferred: u64,
    /// Whether source was deleted (move mode)
    pub source_deleted: bool,
    /// Delete result details for move mode
    pub delete_result: Option<DeleteOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferBackend {
    Smb,
    Http,
}

#[derive(Debug, Clone)]
pub enum DeleteOutcome {
    Deleted,
    AlreadyGone,
    Skipped, // Copy mode, not move
}

/// Proof that a transfer was verified (used for type-safe delete)
///
/// This type cannot be constructed outside this module, ensuring
/// that deletion can only happen after verification.
#[derive(Debug)]
pub struct VerifiedTransfer {
    source_path: PathBuf,
    dest_path: PathBuf,
    checksum: String,
}

impl VerifiedTransfer {
    /// Get the source path
    pub fn source(&self) -> &Path {
        &self.source_path
    }

    /// Get the destination path
    pub fn dest(&self) -> &Path {
        &self.dest_path
    }

    /// Get the checksum (source hash, used for catalog)
    pub fn checksum(&self) -> &str {
        &self.checksum
    }
}

/// Transfer orchestrator for a job
pub struct TransferOrchestrator {
    selector: BackendSelector,
    mode: TransferMode,
    device_id: String,
    /// Passphrase for encryption (if encryption is enabled)
    passphrase: Option<String>,
    /// Obfuscate filenames with hash-based names
    obfuscate_filenames: bool,
    /// Hash algorithm to use for verification
    hash_algorithm: HashAlgorithm,
    /// Use full hash verification for Move operations (slower but safest)
    verify_moves_fully: bool,
}

/// Generate an obfuscated filename based on SHA-256 hash of the original path
///
/// Uses first 32 characters of the hex-encoded SHA-256 hash as the filename.
/// Preserves the file extension if present.
///
/// 128 bits (16 bytes) of hash: collision probability only becomes significant
/// at 2^64 files (birthday attack), far beyond practical use.
///
/// Example: "vacation_photo.jpg" -> "a3b8c9d1e2f3a4b5c6d7e8f9a0b1c2d3.jpg"
fn generate_obfuscated_filename(original_path: &Path) -> String {
    // Hash the full original path for uniqueness
    let mut hasher = Sha256::new();
    hasher.update(original_path.to_string_lossy().as_bytes());
    let hash = hasher.finalize();

    // Use first 32 characters of hex hash (16 bytes = 128 bits of entropy)
    let hash_prefix = hex::encode(&hash[..16]);

    // Preserve extension if present
    if let Some(ext) = original_path.extension() {
        format!("{}.{}", hash_prefix, ext.to_string_lossy())
    } else {
        hash_prefix
    }
}

impl TransferOrchestrator {
    /// Create a new transfer orchestrator
    pub fn new(config: BackendConfig, mode: TransferMode, device_id: String, hash_algorithm: HashAlgorithm, verify_moves_fully: bool) -> Self {
        Self {
            selector: BackendSelector::new(config),
            mode,
            device_id,
            passphrase: None,
            obfuscate_filenames: false,
            hash_algorithm,
            verify_moves_fully,
        }
    }

    /// Create a new transfer orchestrator with encryption enabled
    pub fn with_encryption(
        config: BackendConfig,
        mode: TransferMode,
        device_id: String,
        passphrase: String,
        hash_algorithm: HashAlgorithm,
        verify_moves_fully: bool,
    ) -> Self {
        Self {
            selector: BackendSelector::new(config),
            mode,
            device_id,
            passphrase: Some(passphrase),
            obfuscate_filenames: false,
            hash_algorithm,
            verify_moves_fully,
        }
    }

    /// Create a new transfer orchestrator with encryption and obfuscation
    pub fn with_encryption_and_obfuscation(
        config: BackendConfig,
        mode: TransferMode,
        device_id: String,
        passphrase: String,
        obfuscate_filenames: bool,
        hash_algorithm: HashAlgorithm,
        verify_moves_fully: bool,
    ) -> Self {
        Self {
            selector: BackendSelector::new(config),
            mode,
            device_id,
            passphrase: Some(passphrase),
            obfuscate_filenames,
            hash_algorithm,
            verify_moves_fully,
        }
    }

    /// Set the passphrase for encryption
    pub fn set_passphrase(&mut self, passphrase: Option<String>) {
        self.passphrase = passphrase;
    }

    /// Set filename obfuscation mode
    pub fn set_obfuscate_filenames(&mut self, obfuscate: bool) {
        self.obfuscate_filenames = obfuscate;
    }

    /// Set move verification mode
    pub fn set_verify_moves_fully(&mut self, verify: bool) {
        self.verify_moves_fully = verify;
    }

    /// Transfer a single file with automatic backend selection
    ///
    /// For encrypted transfers, the file is encrypted to a temp location first,
    /// then the encrypted file is transferred. The checksum of the encrypted file
    /// is used for verification.
    ///
    /// For move mode, the source is deleted only after successful verification.
    /// Returns a VerifiedTransfer proof token on success.
    ///
    /// If a cancellation_token is provided, the transfer can be canceled mid-operation.
    /// If on_finalize is provided, it's called when SMB enters finalize phase (close flush)
    /// with (file_size, estimated_duration_ms) for UI progress feedback.
    ///
    /// # Verification Strategy
    /// - If `source_partial_hash` is provided, post-transfer verification is performed
    /// - For Move mode with `verify_moves_fully`: full hash of destination is computed
    /// - Otherwise: partial hash (head + tail + size) - fast, catches 99%+ of issues
    pub async fn transfer_file<F, G>(
        &self,
        source: impl AsRef<Path>,
        dest: impl AsRef<Path>,
        checksum: &str,
        file_size: u64,
        is_encrypted: bool,
        source_partial_hash: Option<&PartialHashResult>,
        on_progress: Option<F>,
        on_finalize: Option<G>,
        cancellation_token: Option<CancellationToken>,
    ) -> Result<(TransferResult, VerifiedTransfer), OrchestratorError>
    where
        F: Fn(u64) + Send + Clone + 'static,
        G: FnOnce(u64, u64) + Send + 'static,
    {
        // Check for cancellation at start
        if let Some(ref token) = cancellation_token {
            if token.is_cancelled() {
                return Err(OrchestratorError::Canceled);
            }
        }
        let source = source.as_ref();
        let dest = dest.as_ref();

        // Validate source exists
        if !source.exists() {
            return Err(OrchestratorError::SourceNotFound(
                source.display().to_string(),
            ));
        }

        // Apply filename obfuscation if enabled
        let dest = if self.obfuscate_filenames {
            let obfuscated_name = generate_obfuscated_filename(source);
            let obfuscated_dest = dest.with_file_name(&obfuscated_name);
            tracing::info!(
                original = %source.file_name().map(|f| f.to_string_lossy()).unwrap_or_default(),
                obfuscated = %obfuscated_name,
                "Obfuscating filename"
            );
            obfuscated_dest
        } else {
            dest.to_path_buf()
        };
        let dest = dest.as_path();

        // Handle encryption before transfer
        let (transfer_source, transfer_dest, transfer_checksum, encrypted_temp, encrypted_partial_hash) =
            if is_encrypted && self.passphrase.is_some() {
                let passphrase = self.passphrase.as_ref().unwrap();

                // Create temp encrypted file in system temp dir
                let temp_dir = std::env::temp_dir();
                let encrypted_filename = format!(
                    "{}.age",
                    source.file_name().map(|f| f.to_string_lossy()).unwrap_or_default()
                );
                let encrypted_path = temp_dir.join(&encrypted_filename);

                // Encrypt the file
                tracing::info!(
                    source = %source.display(),
                    encrypted = %encrypted_path.display(),
                    "Encrypting file before transfer"
                );

                let source_clone = source.to_path_buf();
                let encrypted_clone = encrypted_path.clone();
                let passphrase_clone = passphrase.clone();

                // Helper to clean up temp file on error
                let cleanup_temp = |path: &Path| {
                    if let Err(e) = std::fs::remove_file(path) {
                        tracing::warn!(path = %path.display(), error = %e, "Failed to clean up temp encrypted file after error");
                    }
                };

                let encrypt_result = tokio::task::spawn_blocking(move || {
                    encrypt_file(&source_clone, &encrypted_clone, &passphrase_clone)
                })
                .await;

                // Handle encryption errors with cleanup
                match encrypt_result {
                    Err(e) => {
                        cleanup_temp(&encrypted_path);
                        return Err(OrchestratorError::Hash(format!("Encryption task panicked: {}", e)));
                    }
                    Ok(Err(e)) => {
                        cleanup_temp(&encrypted_path);
                        return Err(OrchestratorError::Encryption(e));
                    }
                    Ok(Ok(())) => {}
                }

                // Compute checksum of encrypted file (both full and partial) in single pass
                // This avoids reading the encrypted file twice
                let encrypted_path_clone = encrypted_path.clone();
                let encrypted_path_for_cleanup = encrypted_path.clone();
                let algorithm = self.hash_algorithm;
                let hash_result = tokio::task::spawn_blocking(move || {
                    hash_file_full_and_partial(&encrypted_path_clone, algorithm)
                        .map_err(|e| e.to_string())
                })
                .await;

                // Handle hash errors with cleanup
                let (encrypted_checksum, encrypted_partial) = match hash_result {
                    Err(e) => {
                        cleanup_temp(&encrypted_path_for_cleanup);
                        return Err(OrchestratorError::Hash(format!("Hash task panicked: {}", e)));
                    }
                    Ok(Err(e)) => {
                        cleanup_temp(&encrypted_path_for_cleanup);
                        return Err(OrchestratorError::Hash(e));
                    }
                    Ok(Ok(result)) => (result.full_hash, result.partial),
                };

                // Append .age to destination path
                let encrypted_dest = dest.with_extension(
                    dest.extension()
                        .map(|e| format!("{}.age", e.to_string_lossy()))
                        .unwrap_or_else(|| "age".to_string())
                );

                tracing::debug!(
                    encrypted_checksum = %encrypted_checksum,
                    encrypted_dest = %encrypted_dest.display(),
                    "Encrypted file ready for transfer"
                );

                (encrypted_path.clone(), encrypted_dest, encrypted_checksum, Some(encrypted_path), Some(encrypted_partial))
            } else {
                (source.to_path_buf(), dest.to_path_buf(), checksum.to_string(), None, None)
            };

        // For encrypted transfers, use the encrypted file's partial hash for verification
        // For non-encrypted transfers, use the source partial hash passed from executor
        let verification_partial_hash: Option<&PartialHashResult> = if encrypted_partial_hash.is_some() {
            encrypted_partial_hash.as_ref()
        } else {
            source_partial_hash
        };

        // Get encrypted file size if needed
        let transfer_size = if encrypted_temp.is_some() {
            std::fs::metadata(&transfer_source)
                .map(|m| m.len())
                .unwrap_or(file_size)
        } else {
            file_size
        };

        // Check cancellation before SMB attempt
        if let Some(ref token) = cancellation_token {
            if token.is_cancelled() {
                // Clean up encrypted temp file if it exists
                if let Some(ref temp_path) = encrypted_temp {
                    let _ = std::fs::remove_file(temp_path);
                }
                return Err(OrchestratorError::Canceled);
            }
        }

        // Try SMB first if available
        tracing::debug!(
            source = %transfer_source.display(),
            dest = %transfer_dest.display(),
            "Attempting SMB transfer"
        );

        let smb_result = if let Some(progress) = on_progress.clone() {
            self.selector
                .try_smb_copy(&transfer_source, &transfer_dest, &transfer_checksum, self.hash_algorithm, Some(progress), on_finalize, cancellation_token.clone())
                .await?
        } else {
            self.selector
                .try_smb_copy::<fn(u64), fn(u64, u64)>(&transfer_source, &transfer_dest, &transfer_checksum, self.hash_algorithm, None, None, cancellation_token.clone())
                .await?
        };

        tracing::debug!(result = ?smb_result, "SMB transfer attempt result");

        let (backend, bytes_transferred, final_checksum) = match smb_result {
            CopyResult::Success(_, computed_checksum) => {
                tracing::info!(
                    source = %transfer_source.display(),
                    dest = %transfer_dest.display(),
                    size = transfer_size,
                    computed_checksum = %computed_checksum,
                    "SMB transfer succeeded"
                );
                (TransferBackend::Smb, transfer_size, computed_checksum)
            }
            CopyResult::NeedsFallback => {
                // Check cancellation before HTTP fallback
                if let Some(ref token) = cancellation_token {
                    if token.is_cancelled() {
                        // Clean up encrypted temp file if it exists
                        if let Some(ref temp_path) = encrypted_temp {
                            let _ = std::fs::remove_file(temp_path);
                        }
                        return Err(OrchestratorError::Canceled);
                    }
                }

                tracing::warn!(
                    source = %transfer_source.display(),
                    "SMB unavailable or failed, falling back to HTTP tus"
                );
                // Fall back to HTTP tus
                let result = self
                    .upload_via_http(&transfer_source, &transfer_dest, &transfer_checksum, transfer_size, is_encrypted, on_progress, cancellation_token.clone())
                    .await?;
                tracing::info!(
                    dest = %transfer_dest.display(),
                    bytes = result,
                    "HTTP tus transfer completed"
                );
                // For HTTP, we use the source checksum (pre-computed before transfer)
                // We trust the transfer succeeded based on tus protocol completion
                (TransferBackend::Http, result, transfer_checksum.clone())
            }
        };

        // Clean up temp encrypted file if used
        if let Some(ref temp_path) = encrypted_temp {
            if let Err(e) = std::fs::remove_file(temp_path) {
                tracing::warn!(
                    path = %temp_path.display(),
                    error = %e,
                    "Failed to clean up temp encrypted file"
                );
            }
        }

        // Safety guard: Move mode MUST have verification hash to prevent unverified deletion
        // For encrypted files, we use encrypted_partial_hash; for plain files, source_partial_hash
        if self.mode == TransferMode::Move && verification_partial_hash.is_none() {
            tracing::error!(
                dest = %transfer_dest.display(),
                "Move mode requires verification hash - refusing to delete source without verification"
            );
            return Err(OrchestratorError::Hash(
                "Move mode requires verification hash to safely delete source".to_string()
            ));
        }

        // Post-transfer verification (if partial hash provided)
        // This is the safety net that catches transfer corruption
        // For encrypted files, compares against encrypted file hash; for plain files, against source hash
        if let Some(verify_partial) = verification_partial_hash {
            let use_full_verification = self.mode == TransferMode::Move && self.verify_moves_fully;

            if use_full_verification {
                // Full hash verification for Move mode with verify_moves_fully enabled
                // This is slower but safest for destructive operations
                tracing::info!(
                    dest = %transfer_dest.display(),
                    algorithm = ?verify_partial.algorithm,
                    "Performing full hash verification for Move operation"
                );

                let dest_path = transfer_dest.clone();
                let algorithm = verify_partial.algorithm;
                let expected_checksum = final_checksum.clone();

                let dest_hash = tokio::task::spawn_blocking(move || {
                    hash_file(&dest_path, algorithm)
                })
                .await
                .map_err(|e| OrchestratorError::Hash(format!("Verification task panicked: {}", e)))?
                .map_err(|e| OrchestratorError::Hash(e.to_string()))?;

                if dest_hash.digest != expected_checksum {
                    tracing::error!(
                        dest = %transfer_dest.display(),
                        expected = %expected_checksum,
                        actual = %dest_hash.digest,
                        "Full hash verification FAILED - destination corrupted!"
                    );
                    return Err(OrchestratorError::Hash(format!(
                        "Transfer verification failed: expected {}, got {}",
                        expected_checksum, dest_hash.digest
                    )));
                }

                tracing::info!(
                    dest = %transfer_dest.display(),
                    hash = %dest_hash.digest,
                    "Full hash verification passed"
                );
            } else {
                // Partial hash verification (default) - fast, catches 99%+ of issues
                // Reads only 64MB (32MB head + 32MB tail) vs full file
                tracing::info!(
                    dest = %transfer_dest.display(),
                    algorithm = ?verify_partial.algorithm,
                    "Performing partial hash verification (head + tail + size)"
                );

                let dest_path = transfer_dest.clone();
                let algorithm = verify_partial.algorithm;

                let dest_partial = tokio::task::spawn_blocking(move || {
                    hash_file_partial(&dest_path, algorithm)
                })
                .await
                .map_err(|e| OrchestratorError::Hash(format!("Verification task panicked: {}", e)))?
                .map_err(|e| OrchestratorError::Hash(e.to_string()))?;

                // Check size first (fast)
                if dest_partial.file_size != verify_partial.file_size {
                    tracing::error!(
                        dest = %transfer_dest.display(),
                        expected_size = verify_partial.file_size,
                        actual_size = dest_partial.file_size,
                        "Size verification FAILED - file truncated or incomplete!"
                    );
                    return Err(OrchestratorError::Hash(format!(
                        "Size mismatch: expected {} bytes, got {} bytes",
                        verify_partial.file_size, dest_partial.file_size
                    )));
                }

                // Check head hash (catches header corruption, truncation)
                if dest_partial.head_hash != verify_partial.head_hash {
                    tracing::error!(
                        dest = %transfer_dest.display(),
                        expected = %verify_partial.head_hash,
                        actual = %dest_partial.head_hash,
                        "Head hash verification FAILED - file start corrupted!"
                    );
                    return Err(OrchestratorError::Hash(format!(
                        "Head hash mismatch: expected {}, got {}",
                        verify_partial.head_hash, dest_partial.head_hash
                    )));
                }

                // Check tail hash (catches incomplete writes, end-of-file corruption)
                if dest_partial.tail_hash != verify_partial.tail_hash {
                    tracing::error!(
                        dest = %transfer_dest.display(),
                        expected = %verify_partial.tail_hash,
                        actual = %dest_partial.tail_hash,
                        "Tail hash verification FAILED - file end corrupted!"
                    );
                    return Err(OrchestratorError::Hash(format!(
                        "Tail hash mismatch: expected {}, got {}",
                        verify_partial.tail_hash, dest_partial.tail_hash
                    )));
                }

                tracing::info!(
                    dest = %transfer_dest.display(),
                    size = dest_partial.file_size,
                    "Partial hash verification passed (size + head + tail)"
                );
            }
        }

        // Create verified transfer proof (use original source for move mode)
        // Verification has passed (or was skipped if no partial hash provided)
        let verified = VerifiedTransfer {
            source_path: source.to_path_buf(),
            dest_path: transfer_dest.clone(),
            checksum: final_checksum,
        };

        // Handle move mode deletion
        let (source_deleted, delete_result) = if self.mode == TransferMode::Move {
            // Check for cancellation before deleting source - critical safety check
            // We don't want to delete the source if the job was canceled
            if let Some(ref token) = cancellation_token {
                if token.is_cancelled() {
                    tracing::info!(
                        source = %source.display(),
                        "Job canceled before source deletion in move mode, keeping source file"
                    );
                    return Err(OrchestratorError::Canceled);
                }
            }

            // Safe delete - checksum verification already passed in copy_and_verify
            let result = self.delete_verified_source(&verified).await?;
            match result {
                DeleteResult::Deleted => (true, Some(DeleteOutcome::Deleted)),
                DeleteResult::AlreadyGone => (false, Some(DeleteOutcome::AlreadyGone)),
                DeleteResult::FailedNonCritical(_) => (false, Some(DeleteOutcome::AlreadyGone)),
            }
        } else {
            (false, Some(DeleteOutcome::Skipped))
        };

        Ok((
            TransferResult {
                backend,
                bytes_transferred,
                source_deleted,
                delete_result,
            },
            verified,
        ))
    }

    /// Delete source file after verified transfer
    ///
    /// This method takes a VerifiedTransfer proof, ensuring type safety:
    /// you can only call this if you have proof of successful verification.
    pub async fn delete_verified_source(
        &self,
        verified: &VerifiedTransfer,
    ) -> Result<DeleteResult, OrchestratorError> {
        tracing::info!(
            source = %verified.source_path.display(),
            checksum = %verified.checksum,
            "Deleting source file after verified transfer"
        );

        // Clone the path for the async operation
        let source_path = verified.source_path.clone();

        // The true here is safe because we have the VerifiedTransfer proof
        let result = safe_delete_source_async(source_path, true).await?;

        Ok(result)
    }

    /// Upload file via HTTP tus protocol
    async fn upload_via_http<F>(
        &self,
        source: impl AsRef<Path>,
        dest: impl AsRef<Path>,
        _checksum: &str,
        file_size: u64,
        is_encrypted: bool,
        on_progress: Option<F>,
        cancellation_token: Option<CancellationToken>,
    ) -> Result<u64, OrchestratorError>
    where
        F: Fn(u64) + Send + 'static,
    {
        // Check cancellation at start
        if let Some(ref token) = cancellation_token {
            if token.is_cancelled() {
                return Err(OrchestratorError::Canceled);
            }
        }

        let source = source.as_ref();
        let dest = dest.as_ref();
        let tus = self.selector.tus();

        let filename = source
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".to_string());

        // The server only knows its own path to the share, so send the destination
        // relative to the share root (the SMB mount path on this Mac)
        let mount_root = self.selector.smb_mount_path();
        let relative_dest = dest.strip_prefix(mount_root).map_err(|_| {
            OrchestratorError::Transport(TransportError::Http(format!(
                "Destination {} is outside the share root {}",
                dest.display(),
                mount_root
            )))
        })?;

        let metadata = UploadMetadata {
            filename,
            dest_path: relative_dest.to_string_lossy().into_owned(),
            device_id: self.device_id.clone(),
            is_encrypted,
        };

        // Create upload
        let upload_url = tus.create_upload(file_size, &metadata).await?;

        // Upload with progress
        let final_offset = tus
            .upload_file(source, &upload_url, 0, file_size, on_progress)
            .await?;

        // Verify upload completed
        if final_offset != file_size {
            return Err(OrchestratorError::Transport(TransportError::Http(
                format!(
                    "Upload incomplete: {} of {} bytes",
                    final_offset, file_size
                ),
            )));
        }

        // Note: Server-side checksum verification should happen on tusd server.
        // The tus protocol supports Upload-Checksum header for verification.
        // For now, we trust the transfer completed if offset matches size.

        Ok(final_offset)
    }

    /// Reset the backend selector for a new job
    pub fn reset_for_new_job(&self) {
        self.selector.reset_failure_state();
    }

    /// Check if SMB has failed for this job
    pub fn is_smb_failed(&self) -> bool {
        self.selector.is_smb_failed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_verified_transfer_proof() {
        // VerifiedTransfer can only be created inside this module
        // This test verifies the API works as expected
        let verified = VerifiedTransfer {
            source_path: PathBuf::from("/test/source.txt"),
            dest_path: PathBuf::from("/backup/source.txt"),
            checksum: "abc123".to_string(),
        };

        assert_eq!(verified.source().display().to_string(), "/test/source.txt");
        assert_eq!(verified.dest().display().to_string(), "/backup/source.txt");
    }

    #[test]
    fn test_obfuscated_filename_generation() {
        // Test basic filename obfuscation
        let path = PathBuf::from("/Users/test/vacation_photo.jpg");
        let obfuscated = generate_obfuscated_filename(&path);

        // Should have 32 hex chars (128 bits) + extension
        assert!(obfuscated.ends_with(".jpg"));
        let name_part = obfuscated.trim_end_matches(".jpg");
        assert_eq!(name_part.len(), 32);
        assert!(name_part.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn test_obfuscated_filename_no_extension() {
        // Test file without extension
        let path = PathBuf::from("/Users/test/README");
        let obfuscated = generate_obfuscated_filename(&path);

        // Should just be 32 hex chars
        assert_eq!(obfuscated.len(), 32);
        assert!(obfuscated.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn test_obfuscated_filename_deterministic() {
        // Same path should always produce same obfuscated name
        let path = PathBuf::from("/Users/test/photo.jpg");
        let obf1 = generate_obfuscated_filename(&path);
        let obf2 = generate_obfuscated_filename(&path);

        assert_eq!(obf1, obf2);
    }

    #[test]
    fn test_obfuscated_filename_different_paths() {
        // Different paths should produce different obfuscated names
        let path1 = PathBuf::from("/Users/test/photo1.jpg");
        let path2 = PathBuf::from("/Users/test/photo2.jpg");
        let obf1 = generate_obfuscated_filename(&path1);
        let obf2 = generate_obfuscated_filename(&path2);

        assert_ne!(obf1, obf2);
    }
}
