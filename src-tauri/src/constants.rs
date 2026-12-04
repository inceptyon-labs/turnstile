//! Application-wide constants.
//!
//! Centralizes magic numbers and configuration values that are used
//! across multiple modules.

/// Application identifier for Keychain and other system services
pub const APP_IDENTIFIER: &str = "com.turnstile.app";

/// Application name for display
pub const APP_NAME: &str = "Turnstile";

/// Temp file suffix for atomic operations (offload)
pub const OFFLOAD_TEMP_SUFFIX: &str = ".offload_tmp";

/// Temp file suffix for restore operations
pub const RESTORE_TEMP_SUFFIX: &str = ".restore_tmp";

/// Temp file suffix for encryption operations
pub const CRYPTO_TEMP_SUFFIX: &str = ".age_tmp";

/// Default buffer size for I/O operations (256KB)
pub const DEFAULT_BUFFER_SIZE: usize = 256 * 1024;

/// Buffer size for file copy operations (2MB)
/// Balanced for SMB - large enough to reduce syscalls, small enough to avoid blocking
/// NOTE: We do NOT use periodic flush() on macOS SMB - it triggers the same ~15s
/// synchronous SMB FLUSH as close(). The close latency is unavoidable.
pub const COPY_BUFFER_SIZE: usize = 2 * 1024 * 1024;

/// Estimated SMB flush throughput for finalize duration calculation (bytes/sec)
/// Conservative estimate - actual flush rate varies wildly based on server load,
/// network conditions, and Samba/parity settings. Using 15MB/s to avoid
/// the progress bar completing before the actual operation finishes.
pub const SMB_FLUSH_RATE_ESTIMATE: u64 = 15 * 1024 * 1024;

/// Buffer size for hash computation (256KB)
/// Larger than typical 64KB to reduce syscalls on fast SSDs
/// BLAKE3 can achieve ~3GB/s, SHA-256 ~300MB/s
pub const HASH_BUFFER_SIZE: usize = 256 * 1024;

/// Buffer size for encryption operations (256KB)
/// Matches Age library recommendation for streaming
pub const CRYPTO_BUFFER_SIZE: usize = 256 * 1024;

/// Chunk size for HTTP tus uploads (1MB)
/// Matches server expectations and provides good resume granularity
pub const TUS_CHUNK_SIZE: usize = 1024 * 1024;

/// Default window for throughput calculation (seconds)
pub const THROUGHPUT_WINDOW_SECS: f64 = 5.0;

/// Maximum batch size for bulk operations (e.g., Finder)
pub const MAX_BATCH_SIZE: usize = 1000;

/// Minimum passphrase length for encryption
pub const MIN_PASSPHRASE_LENGTH: usize = 12;

/// Maximum label length for keychain entries
pub const MAX_KEYCHAIN_LABEL_LENGTH: usize = 64;

/// Default concurrency for job execution
pub const DEFAULT_CONCURRENCY: usize = 3;

/// Maximum retries for transient failures
pub const MAX_RETRIES: u32 = 3;

/// Retry delay base in milliseconds (exponential backoff)
pub const RETRY_DELAY_BASE_MS: u64 = 1000;

/// Database file name
pub const DATABASE_FILENAME: &str = "turnstile.db";

/// Default hash algorithm
pub const DEFAULT_HASH_ALGORITHM: &str = "sha256";

/// tus protocol version
pub const TUS_VERSION: &str = "1.0.0";

/// User-agent string for HTTP requests
pub fn user_agent() -> String {
    format!(
        "{}/{} (macOS)",
        APP_NAME,
        env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_user_agent() {
        let ua = user_agent();
        assert!(ua.contains(APP_NAME));
        assert!(ua.contains("macOS"));
    }

    #[test]
    fn test_constants_defined() {
        assert!(!APP_IDENTIFIER.is_empty());
        assert!(!APP_NAME.is_empty());
        const { assert!(DEFAULT_BUFFER_SIZE > 0) };
        const { assert!(MAX_BATCH_SIZE > 0) };
    }
}
