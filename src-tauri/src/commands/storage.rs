//! Storage connection commands for SMB mounting, status checks, and directory browsing.

use crate::core::paths::{normalize_new_path_within_base, normalize_within_base, PathError};
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;
use tauri::State;

/// Validate that a string is a valid SMB URL
///
/// Prevents command injection and phishing by ensuring the URL
/// only uses the smb:// protocol with valid hostname/path patterns.
fn validate_smb_url(url: &str) -> Result<(), String> {
    // Must start with smb://
    if !url.starts_with("smb://") {
        return Err("URL must start with 'smb://'".to_string());
    }

    // Extract the part after smb://
    let rest = &url[6..];

    // Must have at least a hostname
    if rest.is_empty() {
        return Err("SMB URL must include a hostname".to_string());
    }

    // Check for dangerous characters that could be used for injection
    // Allow alphanumeric, dots, hyphens, underscores, slashes, and @
    let valid_chars = |c: char| {
        c.is_alphanumeric() || c == '.' || c == '-' || c == '_' || c == '/' || c == '@' || c == ':'
    };

    if !rest.chars().all(valid_chars) {
        return Err("SMB URL contains invalid characters".to_string());
    }

    // Prevent obvious injection attempts
    if rest.contains("..") || rest.contains("//") && rest.len() > rest.find("//").unwrap() + 2 {
        // Allow initial // but not later ones
        let after_host = rest.split('/').skip(1).collect::<Vec<_>>().join("/");
        if after_host.contains("//") {
            return Err("SMB URL contains invalid path sequences".to_string());
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageStatus {
    /// Whether the SMB share is currently mounted
    pub smb_mounted: bool,
    /// The expected mount path
    pub smb_mount_path: String,
    /// The SMB server URL (for mounting)
    pub smb_server_url: Option<String>,
    /// Whether HTTP endpoint is configured
    pub http_available: bool,
    /// The HTTP endpoint URL
    pub http_endpoint: Option<String>,
}

/// Check the current storage connection status
#[tauri::command]
pub async fn get_storage_status(state: State<'_, AppState>) -> Result<StorageStatus, String> {
    // MEDIUM-005: Rate limit storage operations
    state.rate_limit.check_storage()?;

    let smb_mount_path = state
        .db
        .get_setting("smb_mount_path")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "/Volumes/Turnstile".to_string());

    let smb_server_url = state
        .db
        .get_setting("smb_server_url")
        .map_err(|e| e.to_string())?;

    let http_endpoint = state
        .db
        .get_setting("http_endpoint")
        .map_err(|e| e.to_string())?;

    let smb_mounted = std::path::Path::new(&smb_mount_path).exists();
    let http_available = http_endpoint.as_ref().map(|s| !s.is_empty()).unwrap_or(false);

    // Filter out empty string as None
    let smb_server_url = smb_server_url.filter(|s| !s.is_empty());

    tracing::debug!(
        "Storage status: mounted={}, path={}, server_url={:?}, http_available={}",
        smb_mounted, smb_mount_path, smb_server_url, http_available
    );

    Ok(StorageStatus {
        smb_mounted,
        smb_mount_path,
        smb_server_url,
        http_available,
        http_endpoint,
    })
}

/// Open Finder's "Connect to Server" dialog to mount the SMB share
#[tauri::command]
pub async fn mount_smb_share(state: State<'_, AppState>) -> Result<(), String> {
    // MEDIUM-005: Rate limit storage operations
    state.rate_limit.check_storage()?;

    let smb_server_url = state
        .db
        .get_setting("smb_server_url")
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "SMB server URL not configured. Please set it in Settings.".to_string())?;

    if smb_server_url.is_empty() {
        return Err("SMB server URL not configured. Please set it in Settings.".to_string());
    }

    // HIGH-002: Validate SMB URL before executing open command
    validate_smb_url(&smb_server_url)
        .map_err(|e| format!("Invalid SMB URL: {}. Please check your settings.", e))?;

    tracing::info!("Opening Finder to mount SMB share: {}", smb_server_url);

    // Use `open` command to trigger Finder's mount dialog
    // This will prompt for credentials if not saved in Keychain
    let result = Command::new("open")
        .arg(&smb_server_url)
        .spawn();

    match result {
        Ok(_) => {
            tracing::info!("Finder mount dialog opened for {}", smb_server_url);
            let _ = state.db.log_event(
                "info",
                "storage",
                &format!("Temporal bridge connection initiated: {}", smb_server_url),
                None,
                None,
            );
            Ok(())
        }
        Err(e) => {
            tracing::error!("Failed to open Finder mount dialog: {}", e);
            let _ = state.db.log_event(
                "error",
                "storage",
                &format!("Failed to initiate temporal bridge: {}", e),
                None,
                None,
            );
            Err(format!("Failed to open mount dialog: {}", e))
        }
    }
}

/// Unmount the SMB share
#[tauri::command]
pub async fn unmount_smb_share(state: State<'_, AppState>) -> Result<(), String> {
    // MEDIUM-005: Rate limit storage operations
    state.rate_limit.check_storage()?;

    let smb_mount_path = state
        .db
        .get_setting("smb_mount_path")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "/Volumes/Turnstile".to_string());

    if !std::path::Path::new(&smb_mount_path).exists() {
        return Ok(()); // Already unmounted
    }

    tracing::info!("Unmounting SMB share at {}", smb_mount_path);

    // Use diskutil to unmount
    let result = Command::new("diskutil")
        .args(["unmount", &smb_mount_path])
        .output();

    match result {
        Ok(output) => {
            if output.status.success() {
                tracing::info!("SMB share unmounted successfully");
                let _ = state.db.log_event(
                    "info",
                    "storage",
                    &format!("Temporal bridge disconnected: {}", smb_mount_path),
                    None,
                    None,
                );
                Ok(())
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                tracing::error!("Failed to unmount SMB share: {}", stderr);
                let _ = state.db.log_event(
                    "error",
                    "storage",
                    &format!("Failed to disconnect temporal bridge: {}", stderr),
                    None,
                    None,
                );
                Err(format!("Failed to unmount: {}", stderr))
            }
        }
        Err(e) => {
            tracing::error!("Failed to run diskutil: {}", e);
            let _ = state.db.log_event(
                "error",
                "storage",
                &format!("Failed to disconnect temporal bridge: {}", e),
                None,
                None,
            );
            Err(format!("Failed to unmount: {}", e))
        }
    }
}

/// A single entry (file or directory) in a remote directory listing
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryEntry {
    /// Name of the file/folder
    pub name: String,
    /// Full path from the SMB root
    pub path: String,
    /// Whether this is a directory
    pub is_dir: bool,
    /// File size in bytes (0 for directories)
    pub size: u64,
    /// Last modified timestamp (Unix epoch seconds)
    pub modified: Option<i64>,
}

/// Result of listing a remote directory
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryListing {
    /// Current path being listed (relative to SMB root)
    pub path: String,
    /// Parent path (None if at root)
    pub parent: Option<String>,
    /// Entries in this directory
    pub entries: Vec<DirectoryEntry>,
}

/// List contents of a directory on the remote storage
///
/// `path` is relative to the SMB mount point. Use "/" or "" for root.
#[tauri::command]
pub async fn list_remote_directory(
    state: State<'_, AppState>,
    path: String,
) -> Result<DirectoryListing, String> {
    // MEDIUM-005: Rate limit storage operations
    state.rate_limit.check_storage()?;

    let smb_mount_path = state
        .db
        .get_setting("smb_mount_path")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "/Volumes/Turnstile".to_string());

    // Verify mount exists
    if !Path::new(&smb_mount_path).exists() {
        return Err("Storage not connected. Please mount the SMB share first.".to_string());
    }

    // HIGH-003: Use secure path normalization to prevent traversal attacks
    let rel_path = path.trim_start_matches('/');
    let full_path = if rel_path.is_empty() {
        std::path::PathBuf::from(&smb_mount_path)
    } else {
        // Validate that the path stays within the SMB mount
        normalize_within_base(rel_path, &smb_mount_path).map_err(|e| match e {
            PathError::DirectoryTraversal(p) => {
                format!("Invalid path: directory traversal detected in '{}'", p)
            }
            PathError::EscapesBase { path, .. } => {
                format!("Invalid path: '{}' escapes the storage directory", path)
            }
            PathError::NotFound(p) => format!("Directory not found: {}", p),
            other => format!("Path error: {}", other),
        })?
    };

    let dir_path = &full_path;
    if !dir_path.exists() {
        return Err(format!("Directory not found: {}", path));
    }
    if !dir_path.is_dir() {
        return Err(format!("Not a directory: {}", path));
    }

    tracing::debug!("Listing remote directory: {}", full_path.display());

    let mut entries = Vec::new();

    let read_dir = std::fs::read_dir(dir_path)
        .map_err(|e| format!("Failed to read directory: {}", e))?;

    for entry_result in read_dir {
        let entry = match entry_result {
            Ok(e) => e,
            Err(e) => {
                tracing::warn!("Skipping unreadable entry: {}", e);
                continue;
            }
        };

        let name = entry.file_name().to_string_lossy().to_string();

        // Skip hidden files and system files
        if name.starts_with('.') || name.starts_with("._") {
            continue;
        }

        let metadata = match entry.metadata() {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("Skipping entry with unreadable metadata: {}", e);
                continue;
            }
        };

        let is_dir = metadata.is_dir();
        let size = if is_dir { 0 } else { metadata.len() };

        let modified = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);

        let entry_rel_path = if rel_path.is_empty() {
            name.clone()
        } else {
            format!("{}/{}", rel_path, name)
        };

        entries.push(DirectoryEntry {
            name,
            path: entry_rel_path,
            is_dir,
            size,
            modified,
        });
    }

    // Sort: directories first, then alphabetically
    entries.sort_by(|a, b| {
        match (a.is_dir, b.is_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        }
    });

    // Calculate parent path
    let parent = if rel_path.is_empty() {
        None
    } else {
        let p = Path::new(rel_path);
        p.parent()
            .map(|pp| pp.to_string_lossy().to_string())
            .or(Some(String::new()))
    };

    Ok(DirectoryListing {
        path: if rel_path.is_empty() { "/".to_string() } else { format!("/{}", rel_path) },
        parent,
        entries,
    })
}

/// Create a new directory on the remote storage
///
/// `path` is relative to the SMB mount point.
#[tauri::command]
pub async fn create_remote_directory(
    state: State<'_, AppState>,
    path: String,
) -> Result<DirectoryEntry, String> {
    // MEDIUM-005: Rate limit storage operations
    state.rate_limit.check_storage()?;

    let smb_mount_path = state
        .db
        .get_setting("smb_mount_path")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "/Volumes/Turnstile".to_string());

    // Verify mount exists
    if !Path::new(&smb_mount_path).exists() {
        return Err("Storage not connected. Please mount the SMB share first.".to_string());
    }

    // HIGH-004: Use secure path normalization to prevent traversal attacks
    let rel_path = path.trim_start_matches('/');
    if rel_path.is_empty() {
        return Err("Cannot create root directory".to_string());
    }

    // Validate that the new path would stay within the SMB mount
    let full_path = normalize_new_path_within_base(rel_path, &smb_mount_path).map_err(|e| {
        match e {
            PathError::DirectoryTraversal(p) => {
                format!("Invalid path: directory traversal detected in '{}'", p)
            }
            PathError::EscapesBase { path, .. } => {
                format!("Invalid path: '{}' escapes the storage directory", path)
            }
            other => format!("Path error: {}", other),
        }
    })?;
    let dir_path = &full_path;

    // Check if already exists
    if dir_path.exists() {
        return Err(format!("Directory already exists: {}", path));
    }

    tracing::info!("Creating remote directory: {}", full_path.display());

    // Create the directory (and parents if needed)
    std::fs::create_dir_all(dir_path)
        .map_err(|e| format!("Failed to create directory: {}", e))?;

    // Return the new entry
    let name = dir_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| rel_path.to_string());

    Ok(DirectoryEntry {
        name,
        path: format!("/{}", rel_path),
        is_dir: true,
        size: 0,
        modified: Some(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)),
    })
}
