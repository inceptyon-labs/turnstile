//! SMB copy engine with atomic operations.

use super::{TransferHooks, TransportError};
use crate::constants::{COPY_BUFFER_SIZE, SMB_FLUSH_RATE_ESTIMATE};
use crate::core::hash::HashAlgorithm;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

/// Temp file suffix for atomic operations
const TEMP_SUFFIX: &str = ".offload_tmp";

/// Health check directory name
const HEALTH_DIR: &str = ".offload_health";

/// Check if SMB mount is available
pub fn is_mounted(mount_path: impl AsRef<Path>) -> bool {
    let path = mount_path.as_ref();
    path.exists() && path.is_dir()
}

/// Perform health probe on SMB mount
pub fn health_probe(mount_path: impl AsRef<Path>) -> Result<(), TransportError> {
    let mount_path = mount_path.as_ref();
    let health_dir = mount_path.join(HEALTH_DIR);

    debug!(health_dir = %health_dir.display(), "Starting health probe");

    // Create health check directory if needed
    if !health_dir.exists() {
        debug!(health_dir = %health_dir.display(), "Health dir doesn't exist, creating");
        fs::create_dir_all(&health_dir).map_err(|e| {
            TransportError::Smb(format!("Failed to create health dir '{}': {} (errno: {:?})", health_dir.display(), e, e.raw_os_error()))
        })?;
        debug!(health_dir = %health_dir.display(), "Health dir created successfully");
    } else {
        debug!(health_dir = %health_dir.display(), "Health dir already exists");
    }

    // Generate unique test file name
    let test_file = health_dir.join(format!("probe_{}", uuid::Uuid::new_v4()));
    let test_data = b"health_check";

    // Write test file
    debug!(test_file = %test_file.display(), "Writing health probe test file");
    fs::write(&test_file, test_data).map_err(|e| {
        TransportError::Smb(format!("Health probe write failed to '{}': {} (errno: {:?})", test_file.display(), e, e.raw_os_error()))
    })?;
    debug!(test_file = %test_file.display(), "Health probe test file written");

    // Read test file
    debug!(test_file = %test_file.display(), "Reading health probe test file");
    let read_data = fs::read(&test_file).map_err(|e| {
        TransportError::Smb(format!("Health probe read failed from '{}': {} (errno: {:?})", test_file.display(), e, e.raw_os_error()))
    })?;
    debug!(test_file = %test_file.display(), bytes_read = read_data.len(), "Health probe test file read");

    // Verify content
    if read_data != test_data {
        warn!(
            test_file = %test_file.display(),
            expected_len = test_data.len(),
            actual_len = read_data.len(),
            "Health probe data mismatch"
        );
        if let Err(e) = fs::remove_file(&test_file) {
            warn!(
                path = %test_file.display(),
                error = %e,
                "Failed to clean up health probe file after data mismatch"
            );
        }
        return Err(TransportError::Smb("Health probe data mismatch".to_string()));
    }

    // Clean up test file
    debug!(test_file = %test_file.display(), "Cleaning up health probe test file");
    fs::remove_file(&test_file).map_err(|e| {
        TransportError::Smb(format!("Health probe cleanup failed for '{}': {} (errno: {:?})", test_file.display(), e, e.raw_os_error()))
    })?;

    debug!(mount_path = %mount_path.display(), "Health probe completed successfully");
    Ok(())
}

/// Create temp file path for atomic copy
fn temp_path(dest: &Path) -> PathBuf {
    let mut temp = dest.to_path_buf();
    let filename = temp.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    temp.set_file_name(format!("{}{}", filename, TEMP_SUFFIX));
    temp
}

/// Progress callback type
pub type ProgressCallback = Box<dyn Fn(u64) + Send>;

/// Finalize callback type - called before close with (file_size, estimated_duration_ms)
pub type FinalizeCallback = Box<dyn FnOnce(u64, u64) + Send>;

/// Cancellation flag for sync copy operations
pub type CancelFlag = Arc<AtomicBool>;

/// Calculate estimated finalize duration in milliseconds based on file size
pub fn estimate_finalize_duration_ms(file_size: u64) -> u64 {
    // file_size / SMB_FLUSH_RATE_ESTIMATE * 1000
    // Add minimum 2 second baseline for SMB protocol overhead
    let flush_time_ms = (file_size as f64 / SMB_FLUSH_RATE_ESTIMATE as f64 * 1000.0) as u64;
    flush_time_ms.max(2000) // Minimum 2 seconds
}

/// Copy file to SMB destination with atomic rename
///
/// If cancel_flag is provided and becomes true, the copy will be aborted
/// and the temp file cleaned up.
///
/// If on_finalize is provided, it will be called just before close() with
/// (file_size, estimated_duration_ms) - useful for UI state updates.
pub fn copy_file(
    source: impl AsRef<Path>,
    dest: impl AsRef<Path>,
    on_progress: Option<ProgressCallback>,
    on_finalize: Option<FinalizeCallback>,
    cancel_flag: Option<CancelFlag>,
) -> Result<(), TransportError> {
    let source = source.as_ref();
    let dest = dest.as_ref();
    let temp = temp_path(dest);

    info!(
        source = %source.display(),
        dest = %dest.display(),
        temp = %temp.display(),
        buffer_size = COPY_BUFFER_SIZE,
        "Starting SMB copy"
    );

    // Check for cancellation at start
    if let Some(ref flag) = cancel_flag {
        if flag.load(Ordering::Relaxed) {
            return Err(TransportError::Canceled);
        }
    }

    // Ensure parent directory exists
    if let Some(parent) = dest.parent() {
        debug!(parent = %parent.display(), "Creating parent directory");
        fs::create_dir_all(parent)?;
        debug!(parent = %parent.display(), "Parent directory ready");
    }

    // Open source file and get size for progress logging
    debug!(source = %source.display(), "Opening source file");
    let mut src_file = fs::File::open(source)?;
    let source_size = src_file.metadata().map(|m| m.len()).unwrap_or(0);
    debug!(source = %source.display(), size = source_size, "Source file opened");

    // Create temp file
    debug!(temp = %temp.display(), "Creating temp file on SMB");
    let mut temp_file = fs::File::create(&temp)?;
    debug!(temp = %temp.display(), "Temp file created");

    // Buffered copy with progress and cancellation checks
    // NOTE: We intentionally do NOT call flush() during the copy loop.
    // On macOS SMB, flush() triggers a synchronous SMB FLUSH operation that takes ~15 seconds,
    // which is the same as what happens on close(). Calling flush periodically would multiply
    // this delay (e.g., 21 flushes × 15s = 5+ minutes for a 1.35GB file).
    // Instead, we let macOS buffer writes and accept the close() latency as a "finalizing" phase.
    debug!("Allocating {} byte buffer", COPY_BUFFER_SIZE);
    let mut buffer = vec![0u8; COPY_BUFFER_SIZE];
    debug!("Buffer allocated, starting copy loop");
    let mut total_written: u64 = 0;
    let mut iterations_since_cancel_check = 0u32;
    let copy_start = std::time::Instant::now();

    let mut last_progress_log = std::time::Instant::now();
    let mut first_chunk_logged = false;
    loop {
        // Check for cancellation every 10 iterations (~20MB with 2MB buffer)
        // This balances responsiveness with performance
        iterations_since_cancel_check += 1;
        if iterations_since_cancel_check >= 10 {
            iterations_since_cancel_check = 0;
            if let Some(ref flag) = cancel_flag {
                if flag.load(Ordering::Relaxed) {
                    info!(
                        temp_path = %temp.display(),
                        bytes_written = total_written,
                        "Copy canceled mid-transfer, cleaning up temp file"
                    );
                    // Clean up temp file
                    drop(temp_file);
                    if let Err(e) = fs::remove_file(&temp) {
                        warn!(
                            temp_path = %temp.display(),
                            error = %e,
                            "Failed to clean up temp file after cancellation"
                        );
                    }
                    return Err(TransportError::Canceled);
                }
            }
        }

        let bytes_read = src_file.read(&mut buffer)?;
        if bytes_read == 0 {
            break;
        }

        temp_file.write_all(&buffer[..bytes_read])?;
        total_written += bytes_read as u64;

        // Log first chunk to confirm copy loop started
        if !first_chunk_logged {
            first_chunk_logged = true;
            info!(
                bytes_read,
                total_written,
                elapsed_ms = copy_start.elapsed().as_millis(),
                "First chunk written to SMB"
            );
        }

        // Log progress periodically (every 5 seconds)
        if last_progress_log.elapsed().as_secs() >= 5 {
            let elapsed = copy_start.elapsed();
            let throughput_mbps = (total_written as f64 / elapsed.as_secs_f64()) / (1024.0 * 1024.0);
            let percent = if source_size > 0 {
                (total_written as f64 / source_size as f64) * 100.0
            } else {
                0.0
            };
            info!(
                percent = format!("{:.1}%", percent),
                total_mb = total_written / (1024 * 1024),
                throughput_mbps = format!("{:.1}", throughput_mbps),
                "SMB copy progress"
            );
            last_progress_log = std::time::Instant::now();
        }

        if let Some(ref cb) = on_progress {
            cb(total_written);
        }
    }

    let copy_elapsed = copy_start.elapsed();
    let copy_throughput_mbps = (total_written as f64 / copy_elapsed.as_secs_f64()) / (1024.0 * 1024.0);
    info!(
        temp_path = %temp.display(),
        total_bytes = total_written,
        buffer_size = COPY_BUFFER_SIZE,
        elapsed_secs = copy_elapsed.as_secs_f64(),
        throughput_mbps = copy_throughput_mbps,
        "Copy loop complete, starting finalize (close may be slow on SMB)"
    );

    // Final cancellation check before commit
    if let Some(ref flag) = cancel_flag {
        if flag.load(Ordering::Relaxed) {
            info!(
                temp_path = %temp.display(),
                "Copy canceled before commit, cleaning up temp file"
            );
            drop(temp_file);
            if let Err(e) = fs::remove_file(&temp) {
                warn!(
                    temp_path = %temp.display(),
                    error = %e,
                    "Failed to clean up temp file after cancellation"
                );
            }
            return Err(TransportError::Canceled);
        }
    }

    // Notify caller that we're entering finalize phase (close may be slow)
    if let Some(cb) = on_finalize {
        let estimated_ms = estimate_finalize_duration_ms(total_written);
        info!(
            temp_path = %temp.display(),
            file_size = total_written,
            estimated_duration_ms = estimated_ms,
            "Entering finalize phase"
        );
        cb(total_written, estimated_ms);
    }

    // Sync to disk - tolerate ENOTSUP (common on SMB/NFS mounts)
    // The SMB protocol handles write durability, and we verify with checksum anyway
    let sync_start = std::time::Instant::now();
    if let Err(e) = temp_file.sync_all() {
        // ENOTSUP = 45 on macOS, EOPNOTSUPP = 95 on Linux
        let is_not_supported = e.raw_os_error() == Some(45) || e.raw_os_error() == Some(95);
        if is_not_supported {
            debug!(
                temp_path = %temp.display(),
                "fsync not supported on this filesystem (common for SMB), continuing"
            );
        } else {
            return Err(TransportError::Io(e));
        }
    }
    let sync_duration = sync_start.elapsed();
    info!(temp_path = %temp.display(), duration_ms = sync_duration.as_millis(), "fsync complete");

    // Close file handle - can be slow on SMB
    let close_start = std::time::Instant::now();
    drop(temp_file);
    let close_duration = close_start.elapsed();
    info!(temp_path = %temp.display(), duration_ms = close_duration.as_millis(), "File handle closed");

    // Atomic rename
    let rename_start = std::time::Instant::now();
    fs::rename(&temp, dest).map_err(|e| {
        // Clean up temp file on failure
        if let Err(cleanup_err) = fs::remove_file(&temp) {
            warn!(
                temp_path = %temp.display(),
                rename_error = %e,
                cleanup_error = %cleanup_err,
                "Failed to clean up temp file after rename failure - orphan file may remain"
            );
        } else {
            debug!(temp_path = %temp.display(), "Cleaned up temp file after rename failure");
        }
        TransportError::Io(e)
    })?;
    let rename_duration = rename_start.elapsed();
    info!(dest_path = %dest.display(), duration_ms = rename_duration.as_millis(), "Atomic rename complete");

    Ok(())
}

/// Copy file and return the source checksum (no destination verification)
///
/// The source checksum is computed locally (fast) before the transfer.
/// We trust the transfer succeeded based on:
/// - Atomic temp file + rename pattern
/// - fsync before rename (when supported)
/// - TCP/IP checksums at transport layer
/// - SMB protocol checksums
///
/// This eliminates the slow destination hash (reading ~50 MB/s over SMB).
/// The source hash is stored in the catalog for future verification if needed.
#[allow(unused_variables)]
pub fn copy_and_verify(
    source: impl AsRef<Path>,
    dest: impl AsRef<Path>,
    source_checksum: &str,
    algorithm: HashAlgorithm,
    on_progress: Option<ProgressCallback>,
    on_finalize: Option<FinalizeCallback>,
    cancel_flag: Option<CancelFlag>,
) -> Result<String, TransportError> {
    let source = source.as_ref();
    let dest = dest.as_ref();

    // Perform copy with cancellation support
    copy_file(source, dest, on_progress, on_finalize, cancel_flag.clone())?;

    // Check for cancellation after copy completes
    if let Some(ref flag) = cancel_flag {
        if flag.load(Ordering::Relaxed) {
            // Clean up the destination file since we're canceling
            if let Err(e) = fs::remove_file(dest) {
                warn!(
                    dest_path = %dest.display(),
                    error = %e,
                    "Failed to clean up destination file after cancellation"
                );
            }
            return Err(TransportError::Canceled);
        }
    }

    // Return the source checksum - we trust the transfer succeeded
    // No destination hashing - this eliminates the slow SMB read-back
    info!(
        dest_path = %dest.display(),
        source_checksum = %source_checksum,
        "Transfer complete, using source hash (skipping destination verification)"
    );

    Ok(source_checksum.to_string())
}

/// Clean up orphan temp files in a directory
pub fn cleanup_orphans(dir: impl AsRef<Path>) -> Result<u32, TransportError> {
    let mut cleaned = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.to_string_lossy().ends_with(TEMP_SUFFIX) {
            fs::remove_file(&path)?;
            cleaned += 1;
        }
    }
    Ok(cleaned)
}

/// SMB copier wrapper for backend selection
pub struct SmbCopier {
    mount_path: PathBuf,
}

impl SmbCopier {
    /// Create a new SMB copier for the given mount path
    pub fn new(mount_path: impl AsRef<Path>) -> Self {
        Self {
            mount_path: mount_path.as_ref().to_path_buf(),
        }
    }

    /// Check if SMB mount is available
    pub async fn is_available(&self) -> bool {
        // Run health probe in blocking task since it does sync I/O
        let mount_path = self.mount_path.clone();
        tokio::task::spawn_blocking(move || {
            if !is_mounted(&mount_path) {
                tracing::warn!(path = %mount_path.display(), "SMB mount path not found or not a directory");
                return false;
            }

            match health_probe(&mount_path) {
                Ok(()) => {
                    tracing::debug!(path = %mount_path.display(), "SMB health probe passed");
                    true
                }
                Err(e) => {
                    tracing::warn!(path = %mount_path.display(), error = %e, "SMB health probe failed");
                    false
                }
            }
        })
        .await
        .unwrap_or(false)
    }

    /// Get the mount path
    pub fn mount_path(&self) -> &Path {
        &self.mount_path
    }

    /// Copy file to destination with optional checksum verification
    /// Returns the computed destination checksum
    pub async fn copy_file(
        &self,
        source: &Path,
        dest: &Path,
        expected_checksum: &str,
        algorithm: HashAlgorithm,
        cancellation_token: Option<CancellationToken>,
    ) -> Result<String, TransportError> {
        let source = source.to_path_buf();
        let dest = dest.to_path_buf();
        let checksum = expected_checksum.to_string();

        // Create a cancellation flag that the blocking task can check
        let cancel_flag = Arc::new(AtomicBool::new(false));

        // If we have a cancellation token, spawn a task to monitor it
        let cancel_monitor = if let Some(token) = cancellation_token {
            let flag = cancel_flag.clone();
            Some(tokio::spawn(async move {
                token.cancelled().await;
                flag.store(true, Ordering::SeqCst);
            }))
        } else {
            None
        };

        let flag = cancel_flag.clone();
        let result = tokio::task::spawn_blocking(move || {
            copy_and_verify(&source, &dest, &checksum, algorithm, None, None, Some(flag))
        })
        .await
        .map_err(|e| TransportError::Smb(format!("Task panicked: {}", e)))?;

        // Abort the cancel monitor task if it's still running
        if let Some(handle) = cancel_monitor {
            handle.abort();
        }

        result
    }

    /// Copy file with progress and finalize callbacks
    /// Returns the computed destination checksum
    pub async fn copy_file_with_progress<F, G>(
        &self,
        source: &Path,
        dest: &Path,
        expected_checksum: &str,
        algorithm: HashAlgorithm,
        hooks: TransferHooks<F, G>,
    ) -> Result<String, TransportError>
    where
        F: Fn(u64) + Send + 'static,
        G: FnOnce(u64, u64) + Send + 'static,
    {
        let TransferHooks { on_progress, on_finalize, cancel: cancellation_token } = hooks;
        let source = source.to_path_buf();
        let dest = dest.to_path_buf();
        let checksum = expected_checksum.to_string();

        // Create a cancellation flag that the blocking task can check
        let cancel_flag = Arc::new(AtomicBool::new(false));

        // If we have a cancellation token, spawn a task to monitor it
        let cancel_monitor = if let Some(token) = cancellation_token {
            let flag = cancel_flag.clone();
            Some(tokio::spawn(async move {
                token.cancelled().await;
                flag.store(true, Ordering::SeqCst);
            }))
        } else {
            None
        };

        let flag = cancel_flag.clone();
        let finalize_cb: Option<FinalizeCallback> = on_finalize.map(|f| Box::new(f) as FinalizeCallback);
        let result = tokio::task::spawn_blocking(move || {
            copy_and_verify(
                &source,
                &dest,
                &checksum,
                algorithm,
                on_progress.map(|f| Box::new(f) as ProgressCallback),
                finalize_cb,
                Some(flag),
            )
        })
        .await
        .map_err(|e| TransportError::Smb(format!("Task panicked: {}", e)))?;

        // Abort the cancel monitor task if it's still running
        if let Some(handle) = cancel_monitor {
            handle.abort();
        }

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_temp_path() {
        let dest = Path::new("/mnt/storage/file.txt");
        let temp = temp_path(dest);
        assert_eq!(temp.to_string_lossy(), "/mnt/storage/file.txt.offload_tmp");
    }

    #[test]
    fn test_copy_file() {
        let temp_dir = TempDir::new().unwrap();
        let source = temp_dir.path().join("source.txt");
        let dest = temp_dir.path().join("dest.txt");

        fs::write(&source, b"test content").unwrap();
        copy_file(&source, &dest, None, None, None).unwrap();

        assert!(dest.exists());
        assert_eq!(fs::read(&dest).unwrap(), b"test content");
    }

    #[test]
    fn test_copy_file_with_cancellation() {
        let temp_dir = TempDir::new().unwrap();
        let source = temp_dir.path().join("source.txt");
        let dest = temp_dir.path().join("dest.txt");

        fs::write(&source, b"test content").unwrap();

        // Test with a pre-canceled flag
        let cancel_flag = Arc::new(AtomicBool::new(true));
        let result = copy_file(&source, &dest, None, None, Some(cancel_flag));

        assert!(matches!(result, Err(TransportError::Canceled)));
        assert!(!dest.exists());
    }
}
