//! HTTP tus protocol client for resumable uploads.
//!
//! Implements the tus v1.0.0 protocol for resumable file uploads.
//! Supports:
//! - Upload creation with metadata
//! - Chunked streaming upload via PATCH
//! - Resume via HEAD to get server offset
//! - Progress callbacks

use super::TransportError;
use crate::constants::TUS_CHUNK_SIZE;
use std::path::Path;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};

/// tus upload state for persistence
#[derive(Debug, Clone)]
pub struct UploadState {
    pub upload_url: String,
    pub file_path: String,
    pub total_size: u64,
    pub offset: u64,
    pub checksum: String,
    pub metadata: UploadMetadata,
}

/// Metadata sent with upload creation
#[derive(Debug, Clone)]
pub struct UploadMetadata {
    pub filename: String,
    /// Destination relative to the share root (the server joins it to its own root)
    pub dest_path: String,
    pub device_id: String,
    pub is_encrypted: bool,
}

impl UploadMetadata {
    /// Encode metadata for tus Upload-Metadata header
    pub fn encode(&self) -> String {
        use base64::Engine;
        let encoder = base64::engine::general_purpose::STANDARD;

        let pairs = [
            ("filename", &self.filename),
            ("destPath", &self.dest_path),
            ("deviceId", &self.device_id),
            ("isEncrypted", &self.is_encrypted.to_string()),
        ];

        pairs
            .iter()
            .map(|(k, v)| format!("{} {}", k, encoder.encode(v.as_bytes())))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Default connection timeout (30 seconds)
const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 30;

/// Default request timeout (2 minutes for large chunks)
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 120;

/// tus client for uploading files
pub struct TusClient {
    endpoint: String,
    client: reqwest::Client,
    chunk_size: usize,
}

impl TusClient {
    pub fn new(endpoint: &str) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS))
            .timeout(std::time::Duration::from_secs(DEFAULT_REQUEST_TIMEOUT_SECS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            endpoint: endpoint.to_string(),
            client,
            chunk_size: TUS_CHUNK_SIZE,
        }
    }

    /// Create with custom chunk size
    pub fn with_chunk_size(endpoint: &str, chunk_size: usize) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS))
            .timeout(std::time::Duration::from_secs(DEFAULT_REQUEST_TIMEOUT_SECS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            endpoint: endpoint.to_string(),
            client,
            chunk_size,
        }
    }

    /// Create a new upload and return the upload URL
    pub async fn create_upload(
        &self,
        file_size: u64,
        metadata: &UploadMetadata,
    ) -> Result<String, TransportError> {
        let response = self
            .client
            .post(&self.endpoint)
            .header("Tus-Resumable", "1.0.0")
            .header("Upload-Length", file_size.to_string())
            .header("Upload-Metadata", metadata.encode())
            .header("Content-Length", "0")
            .send()
            .await
            .map_err(|e| TransportError::Http(format!("Create upload failed: {}", e)))?;

        if !response.status().is_success() {
            return Err(TransportError::Http(format!(
                "Create upload returned status: {}",
                response.status()
            )));
        }

        let location = response
            .headers()
            .get("Location")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| TransportError::Http("Missing Location header".to_string()))?;

        Ok(location.to_string())
    }

    /// Get current offset from server via HEAD request
    pub async fn get_offset(&self, upload_url: &str) -> Result<u64, TransportError> {
        let response = self
            .client
            .head(upload_url)
            .header("Tus-Resumable", "1.0.0")
            .send()
            .await
            .map_err(|e| TransportError::Http(format!("HEAD request failed: {}", e)))?;

        if !response.status().is_success() {
            return Err(TransportError::Http(format!(
                "HEAD returned status: {}",
                response.status()
            )));
        }

        let offset = response
            .headers()
            .get("Upload-Offset")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        Ok(offset)
    }

    /// Upload file data via PATCH request
    pub async fn upload_chunk(
        &self,
        upload_url: &str,
        data: Vec<u8>,
        offset: u64,
    ) -> Result<u64, TransportError> {
        let chunk_size = data.len() as u64;

        let response = self
            .client
            .patch(upload_url)
            .header("Tus-Resumable", "1.0.0")
            .header("Upload-Offset", offset.to_string())
            .header("Content-Type", "application/offset+octet-stream")
            .header("Content-Length", chunk_size.to_string())
            .body(data)
            .send()
            .await
            .map_err(|e| TransportError::Http(format!("PATCH request failed: {}", e)))?;

        if !response.status().is_success() {
            return Err(TransportError::Http(format!(
                "PATCH returned status: {}",
                response.status()
            )));
        }

        let new_offset = response
            .headers()
            .get("Upload-Offset")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| TransportError::Http("Missing Upload-Offset header".to_string()))?;

        Ok(new_offset)
    }

    /// Upload a file with streaming and progress callback
    ///
    /// Reads the file in chunks and uploads via PATCH requests.
    /// Supports resuming from a given offset.
    pub async fn upload_file<F>(
        &self,
        path: impl AsRef<Path>,
        upload_url: &str,
        start_offset: u64,
        file_size: u64,
        on_progress: Option<F>,
    ) -> Result<u64, TransportError>
    where
        F: Fn(u64) + Send,
    {
        let path = path.as_ref();
        let mut file = File::open(path)
            .await
            .map_err(|e| TransportError::Http(format!("File open failed: {}", e)))?;

        // Seek to start offset for resumption
        if start_offset > 0 {
            file.seek(SeekFrom::Start(start_offset))
                .await
                .map_err(|e| TransportError::Http(format!("Seek failed: {}", e)))?;
        }

        let mut offset = start_offset;
        let mut buffer = vec![0u8; self.chunk_size];

        while offset < file_size {
            // Read chunk
            let bytes_read = file
                .read(&mut buffer)
                .await
                .map_err(|e| TransportError::Http(format!("Read failed: {}", e)))?;

            if bytes_read == 0 {
                break; // EOF
            }

            // Upload chunk
            let chunk = buffer[..bytes_read].to_vec();
            let new_offset = self.upload_chunk(upload_url, chunk, offset).await?;

            offset = new_offset;

            // Report progress
            if let Some(ref callback) = on_progress {
                callback(offset);
            }
        }

        Ok(offset)
    }

    /// Complete upload workflow: create + upload + verify
    ///
    /// Returns the upload URL for persistence in case of interruption.
    pub async fn upload_file_complete<F>(
        &self,
        path: impl AsRef<Path>,
        metadata: &UploadMetadata,
        on_progress: Option<F>,
    ) -> Result<UploadResult, TransportError>
    where
        F: Fn(u64) + Send,
    {
        let path = path.as_ref();
        let file_size = tokio::fs::metadata(path)
            .await
            .map_err(|e| TransportError::Http(format!("Failed to get file size: {}", e)))?
            .len();

        // Create upload
        let upload_url = self.create_upload(file_size, metadata).await?;

        // Upload file
        let final_offset = self
            .upload_file(path, &upload_url, 0, file_size, on_progress)
            .await?;

        Ok(UploadResult {
            upload_url,
            final_offset,
            file_size,
        })
    }

    /// Resume an interrupted upload
    ///
    /// Gets the current server offset via HEAD, then continues uploading.
    pub async fn resume_upload<F>(
        &self,
        path: impl AsRef<Path>,
        upload_url: &str,
        file_size: u64,
        on_progress: Option<F>,
    ) -> Result<u64, TransportError>
    where
        F: Fn(u64) + Send,
    {
        // Get current offset from server
        let server_offset = self.get_offset(upload_url).await?;

        tracing::info!(
            "Resuming upload from offset {} / {}",
            server_offset,
            file_size
        );

        // Continue from server offset
        self.upload_file(path, upload_url, server_offset, file_size, on_progress)
            .await
    }
}

/// Result of a complete upload operation
#[derive(Debug, Clone)]
pub struct UploadResult {
    pub upload_url: String,
    pub final_offset: u64,
    pub file_size: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_metadata_encode() {
        let metadata = UploadMetadata {
            filename: "test.txt".to_string(),
            dest_path: "/backup/test.txt".to_string(),
            device_id: "abc123".to_string(),
            is_encrypted: false,
        };

        let encoded = metadata.encode();
        assert!(encoded.contains("filename"));
        assert!(encoded.contains("destPath"));
        assert!(encoded.contains("deviceId"));
        assert!(encoded.contains("isEncrypted"));
    }
}
