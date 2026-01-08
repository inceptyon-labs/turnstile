//! Storage connection commands for SMB mounting and status checks.

use crate::AppState;
use serde::{Deserialize, Serialize};
use std::process::Command;
use tauri::State;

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
    let smb_server_url = state
        .db
        .get_setting("smb_server_url")
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "SMB server URL not configured. Please set it in Settings.".to_string())?;

    if smb_server_url.is_empty() {
        return Err("SMB server URL not configured. Please set it in Settings.".to_string());
    }

    tracing::info!("Opening Finder to mount SMB share: {}", smb_server_url);

    // Use `open` command to trigger Finder's mount dialog
    // This will prompt for credentials if not saved in Keychain
    let result = Command::new("open")
        .arg(&smb_server_url)
        .spawn();

    match result {
        Ok(_) => {
            tracing::info!("Finder mount dialog opened for {}", smb_server_url);
            Ok(())
        }
        Err(e) => {
            tracing::error!("Failed to open Finder mount dialog: {}", e);
            Err(format!("Failed to open mount dialog: {}", e))
        }
    }
}

/// Unmount the SMB share
#[tauri::command]
pub async fn unmount_smb_share(state: State<'_, AppState>) -> Result<(), String> {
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
                Ok(())
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                tracing::error!("Failed to unmount SMB share: {}", stderr);
                Err(format!("Failed to unmount: {}", stderr))
            }
        }
        Err(e) => {
            tracing::error!("Failed to run diskutil: {}", e);
            Err(format!("Failed to unmount: {}", e))
        }
    }
}
