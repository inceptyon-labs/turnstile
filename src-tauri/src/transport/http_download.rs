//! HTTP download client with Range header support for resumable downloads.
//!
//! Used for restoring files when SMB is unavailable.

use super::TransportError;
use futures::StreamExt;
use std::path::Path;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

/// Default connection timeout (30 seconds)
const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 30;

/// Default request timeout (5 minutes for large downloads)
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 300;

/// HTTP download client for restoring files
pub struct HttpDownloader {
    base_url: String,
    client: reqwest::Client,
}

impl HttpDownloader {
    /// Create a new HTTP downloader
    pub fn new(base_url: &str) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS))
            .timeout(std::time::Duration::from_secs(DEFAULT_REQUEST_TIMEOUT_SECS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            client,
        }
    }

    /// Check if a remote file exists and get its size
    pub async fn get_file_info(&self, remote_path: &str) -> Result<FileInfo, TransportError> {
        let url = format!("{}/{}", self.base_url, remote_path.trim_start_matches('/'));

        let response = self
            .client
            .head(&url)
            .send()
            .await
            .map_err(|e| TransportError::Http(format!("HEAD request failed: {}", e)))?;

        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(TransportError::Http(format!(
                "File not found: {}",
                remote_path
            )));
        }

        if !response.status().is_success() {
            return Err(TransportError::Http(format!(
                "HEAD returned status: {}",
                response.status()
            )));
        }

        // Get content length
        let content_length = response
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        // Check if server supports Range requests
        let accepts_ranges = response
            .headers()
            .get(reqwest::header::ACCEPT_RANGES)
            .map(|v| v.to_str().unwrap_or("") == "bytes")
            .unwrap_or(false);

        Ok(FileInfo {
            size: content_length,
            accepts_ranges,
        })
    }

    /// Download a file with optional Range header for resumption
    ///
    /// If `start_offset` is provided, uses Range header to resume download.
    pub async fn download_file<F>(
        &self,
        remote_path: &str,
        local_path: impl AsRef<Path>,
        start_offset: u64,
        on_progress: Option<F>,
    ) -> Result<u64, TransportError>
    where
        F: Fn(u64) + Send,
    {
        let url = format!("{}/{}", self.base_url, remote_path.trim_start_matches('/'));
        let local_path = local_path.as_ref();

        // Ensure parent directory exists
        if let Some(parent) = local_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| TransportError::Http(format!("Failed to create directory: {}", e)))?;
        }

        // Build request with optional Range header
        let mut request = self.client.get(&url);
        if start_offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={}-", start_offset));
        }

        let response = request
            .send()
            .await
            .map_err(|e| TransportError::Http(format!("GET request failed: {}", e)))?;

        // Check for success or partial content
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(TransportError::Http(format!(
                "File not found: {}",
                remote_path
            )));
        }

        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            // File might already be complete
            return Err(TransportError::Http(
                "Range not satisfiable - file may already be complete".to_string(),
            ));
        }

        if !status.is_success() && status != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(TransportError::Http(format!(
                "GET returned status: {}",
                status
            )));
        }

        // Open file for writing (append if resuming)
        let mut file = if start_offset > 0 {
            tokio::fs::OpenOptions::new()
                .write(true)
                .append(true)
                .open(local_path)
                .await
                .map_err(|e| TransportError::Http(format!("Failed to open file for append: {}", e)))?
        } else {
            File::create(local_path)
                .await
                .map_err(|e| TransportError::Http(format!("Failed to create file: {}", e)))?
        };

        // Stream response body to file
        let mut bytes_written = start_offset;
        let mut stream = response.bytes_stream();

        while let Some(chunk_result) = stream.next().await {
            let chunk = chunk_result
                .map_err(|e| TransportError::Http(format!("Stream error: {}", e)))?;

            file.write_all(&chunk)
                .await
                .map_err(|e| TransportError::Http(format!("Write error: {}", e)))?;

            bytes_written += chunk.len() as u64;

            if let Some(ref callback) = on_progress {
                callback(bytes_written);
            }
        }

        // Sync to disk
        file.sync_all()
            .await
            .map_err(|e| TransportError::Http(format!("Sync error: {}", e)))?;

        Ok(bytes_written)
    }

    /// Download file with checksum verification
    pub async fn download_and_verify<F>(
        &self,
        remote_path: &str,
        local_path: impl AsRef<Path>,
        expected_checksum: &str,
        algorithm: crate::core::hash::HashAlgorithm,
        on_progress: Option<F>,
    ) -> Result<u64, TransportError>
    where
        F: Fn(u64) + Send + 'static,
    {
        let local_path = local_path.as_ref();

        // Download the file
        let bytes = self
            .download_file(remote_path, local_path, 0, on_progress)
            .await?;

        // Verify checksum
        let local_path_owned = local_path.to_path_buf();
        let expected = expected_checksum.to_string();

        let result = tokio::task::spawn_blocking(move || {
            crate::core::hash::hash_file(&local_path_owned, algorithm)
        })
        .await
        .map_err(|e| TransportError::Http(format!("Hash task panicked: {}", e)))?
        .map_err(|e| TransportError::Http(format!("Hash failed: {}", e)))?;

        if result.digest != expected {
            // Remove bad file
            let _ = tokio::fs::remove_file(local_path).await;
            return Err(TransportError::ChecksumMismatch {
                expected,
                actual: result.digest,
            });
        }

        Ok(bytes)
    }
}

/// Information about a remote file
#[derive(Debug, Clone)]
pub struct FileInfo {
    pub size: u64,
    pub accepts_ranges: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_url_construction() {
        let downloader = HttpDownloader::new("http://localhost:8080/files");
        // URL construction is internal, just verify struct creation works
        assert_eq!(downloader.base_url, "http://localhost:8080/files");
    }

    #[test]
    fn test_url_trailing_slash() {
        let downloader = HttpDownloader::new("http://localhost:8080/files/");
        assert_eq!(downloader.base_url, "http://localhost:8080/files");
    }
}
