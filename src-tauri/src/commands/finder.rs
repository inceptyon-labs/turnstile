//! Tauri commands for Finder integration.
//!
//! Security notes:
//! - Uses project's path validation infrastructure from core/paths
//! - Rate limits batch operations to prevent DoS
//! - All paths are canonicalized before use

use crate::core::paths;
use crate::finder::{self, FileInfo};
use serde::Serialize;

/// Maximum number of paths in a single batch request
const MAX_BATCH_SIZE: usize = 1000;

/// Response for Finder operations
#[derive(Debug, Serialize)]
pub struct FinderResponse {
    pub success: bool,
    pub message: String,
}

/// Reveal a file or folder in Finder
#[tauri::command]
pub async fn reveal_in_finder(path: String) -> Result<FinderResponse, String> {
    if path.is_empty() {
        return Err("Path cannot be empty".to_string());
    }

    // Validate path using project's secure validation
    paths::validate_source_path(&path)
        .map_err(|e| format!("Invalid path: {}", e))?;

    finder::reveal_in_finder(&path)
        .map(|_| FinderResponse {
            success: true,
            message: "File revealed in Finder".to_string(),
        })
        .map_err(|e| format!("Failed to reveal in Finder: {}", e))
}

/// Open a file with its default application
#[tauri::command]
pub async fn open_file(path: String) -> Result<FinderResponse, String> {
    if path.is_empty() {
        return Err("Path cannot be empty".to_string());
    }

    // Validate path using project's secure validation
    paths::validate_source_path(&path)
        .map_err(|e| format!("Invalid path: {}", e))?;

    finder::open_file(&path)
        .map(|_| FinderResponse {
            success: true,
            message: "File opened".to_string(),
        })
        .map_err(|e| format!("Failed to open file: {}", e))
}

/// Open a file with a specific application
#[tauri::command]
pub async fn open_with_app(path: String, app_name: String) -> Result<FinderResponse, String> {
    if path.is_empty() {
        return Err("Path cannot be empty".to_string());
    }
    if app_name.is_empty() {
        return Err("Application name cannot be empty".to_string());
    }

    // Validate path using project's secure validation
    paths::validate_source_path(&path)
        .map_err(|e| format!("Invalid path: {}", e))?;

    finder::open_with_app(&path, &app_name)
        .map(|_| FinderResponse {
            success: true,
            message: format!("File opened with {}", app_name),
        })
        .map_err(|e| format!("Failed to open with {}: {}", app_name, e))
}

/// Get file info for display
#[tauri::command]
pub async fn get_file_info(path: String) -> Result<FileInfo, String> {
    if path.is_empty() {
        return Err("Path cannot be empty".to_string());
    }

    // Validate path using project's secure validation
    paths::validate_source_path(&path)
        .map_err(|e| format!("Invalid path: {}", e))?;

    finder::get_file_info(&path).map_err(|e| format!("Failed to get file info: {}", e))
}

/// Get info for multiple files (rate limited)
#[tauri::command]
pub async fn get_files_info(paths: Vec<String>) -> Result<Vec<FileInfoResult>, String> {
    if paths.is_empty() {
        return Err("Paths list cannot be empty".to_string());
    }

    // Rate limit: prevent DoS via large batch requests
    if paths.len() > MAX_BATCH_SIZE {
        return Err(format!(
            "Too many paths (max {} per request)",
            MAX_BATCH_SIZE
        ));
    }

    let results: Vec<FileInfoResult> = paths
        .iter()
        .map(|p| {
            // Validate each path
            if let Err(e) = paths::validate_source_path(p) {
                return FileInfoResult {
                    path: p.clone(),
                    info: None,
                    error: Some(format!("Invalid path: {}", e)),
                };
            }

            match finder::get_file_info(p) {
                Ok(info) => FileInfoResult {
                    path: p.clone(),
                    info: Some(info),
                    error: None,
                },
                Err(e) => FileInfoResult {
                    path: p.clone(),
                    info: None,
                    error: Some(e.to_string()),
                },
            }
        })
        .collect();

    Ok(results)
}

/// Result for individual file info request
#[derive(Debug, Serialize)]
pub struct FileInfoResult {
    pub path: String,
    pub info: Option<FileInfo>,
    pub error: Option<String>,
}

/// Check if a path is within a base directory
#[tauri::command]
pub async fn is_path_within(path: String, base: String) -> Result<bool, String> {
    if path.is_empty() || base.is_empty() {
        return Err("Path and base cannot be empty".to_string());
    }

    finder::is_path_within(&path, &base).map_err(|e| format!("Path check failed: {}", e))
}

/// Format file size for display
#[tauri::command]
pub fn format_file_size(bytes: u64) -> String {
    finder::format_file_size(bytes)
}

/// Validate paths received from drag and drop (rate limited)
#[tauri::command]
pub async fn validate_dropped_paths(paths: Vec<String>) -> Result<Vec<DroppedPathResult>, String> {
    if paths.is_empty() {
        return Err("No paths provided".to_string());
    }

    // Rate limit: prevent DoS via large batch requests
    if paths.len() > MAX_BATCH_SIZE {
        return Err(format!(
            "Too many paths (max {} per request)",
            MAX_BATCH_SIZE
        ));
    }

    let results: Vec<DroppedPathResult> = paths
        .into_iter()
        .map(|p| {
            // Use project's secure path validation (handles traversal, symlinks, etc.)
            if let Err(e) = paths::validate_source_path(&p) {
                return DroppedPathResult {
                    path: p,
                    valid: false,
                    reason: Some(format!("Path validation failed: {}", e)),
                    file_info: None,
                };
            }

            let path = std::path::Path::new(&p);

            if !path.exists() {
                return DroppedPathResult {
                    path: p,
                    valid: false,
                    reason: Some("File not found".to_string()),
                    file_info: None,
                };
            }

            // Get file info
            match finder::get_file_info(path) {
                Ok(info) => DroppedPathResult {
                    path: p,
                    valid: true,
                    reason: None,
                    file_info: Some(info),
                },
                Err(e) => DroppedPathResult {
                    path: p,
                    valid: false,
                    reason: Some(e.to_string()),
                    file_info: None,
                },
            }
        })
        .collect();

    Ok(results)
}

/// Result for dropped path validation
#[derive(Debug, Serialize)]
pub struct DroppedPathResult {
    pub path: String,
    pub valid: bool,
    pub reason: Option<String>,
    pub file_info: Option<FileInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_format_file_size() {
        assert_eq!(format_file_size(0), "0 bytes");
        assert_eq!(format_file_size(1024), "1.00 KB");
        assert_eq!(format_file_size(1048576), "1.00 MB");
    }

    #[tokio::test]
    async fn test_get_file_info_empty_path() {
        let result = get_file_info("".to_string()).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_validate_dropped_paths_empty() {
        let result = validate_dropped_paths(vec![]).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_batch_rate_limit() {
        // Create a batch larger than MAX_BATCH_SIZE
        let large_batch: Vec<String> = (0..MAX_BATCH_SIZE + 1)
            .map(|i| format!("/path/{}", i))
            .collect();

        let result = get_files_info(large_batch).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Too many paths"));
    }

    #[tokio::test]
    async fn test_validate_dropped_paths_rate_limit() {
        let large_batch: Vec<String> = (0..MAX_BATCH_SIZE + 1)
            .map(|i| format!("/path/{}", i))
            .collect();

        let result = validate_dropped_paths(large_batch).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Too many paths"));
    }

    #[tokio::test]
    async fn test_path_traversal_blocked() {
        // Path with traversal should be rejected
        let result = validate_dropped_paths(vec!["../../../etc/passwd".to_string()]).await;
        assert!(result.is_ok());
        let results = result.unwrap();
        assert!(!results[0].valid);
        assert!(results[0].reason.is_some());
    }
}
