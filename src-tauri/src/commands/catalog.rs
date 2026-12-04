use super::validation::{validate_dest_path, validate_file_ids, validate_search_query, validate_uuid};
use crate::AppState;
use serde::{Deserialize, Serialize};
use tauri::State;

#[derive(Debug, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub file_id: String,
    pub source_path: String,
    pub dest_path: String,
    pub checksum: String,
    pub size_bytes: u64,
    pub offloaded_at: i64,
    pub is_encrypted: bool,
    pub original_filename: Option<String>,
}

impl From<crate::db::queries::CatalogFile> for CatalogEntry {
    fn from(cf: crate::db::queries::CatalogFile) -> Self {
        Self {
            file_id: cf.file_id,
            source_path: cf.source_path,
            dest_path: cf.dest_path,
            checksum: cf.checksum,
            size_bytes: cf.size_bytes,
            offloaded_at: cf.offloaded_at,
            is_encrypted: cf.is_encrypted,
            original_filename: cf.original_filename,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CatalogStats {
    pub total_files: u64,
    pub total_bytes: u64,
    pub encrypted_files: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RestoreRequest {
    pub file_ids: Vec<String>,
    pub dest_path: String,
}

#[tauri::command]
pub async fn search_catalog(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<CatalogEntry>, String> {
    // Validate and sanitize query for FTS5 safety
    let sanitized_query = validate_search_query(&query).map_err(|e| e.to_string())?;
    tracing::info!("Searching catalog for: {}", sanitized_query);

    // Use FTS5 search
    let results = state
        .db
        .search_catalog(&sanitized_query, 100)
        .map_err(|e| e.to_string())?;

    Ok(results.into_iter().map(CatalogEntry::from).collect())
}

#[tauri::command]
pub async fn restore_files(
    state: State<'_, AppState>,
    request: RestoreRequest,
) -> Result<String, String> {
    // Validate all inputs
    let _file_uuids = validate_file_ids(&request.file_ids).map_err(|e| e.to_string())?;
    validate_dest_path(&request.dest_path).map_err(|e| e.to_string())?;

    tracing::info!(
        "Restoring {} files to {}",
        request.file_ids.len(),
        request.dest_path
    );

    // Get SMB mount path from settings
    let smb_mount_path = state
        .db
        .get_setting("smb_mount_path")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "/Volumes/Turnstile".to_string());

    // Check if SMB is available
    let smb_available = std::path::Path::new(&smb_mount_path).exists();

    // For now, only SMB restore is supported (HTTP Range downloads are not implemented yet)
    if !smb_available {
        return Err("SMB mount not available. HTTP restore not yet supported.".to_string());
    }

    // Create restore job ID
    let job_id = uuid::Uuid::new_v4().to_string();

    // Restore files via SMB copy
    let dest_base = std::path::PathBuf::from(&request.dest_path);
    std::fs::create_dir_all(&dest_base).map_err(|e| format!("Failed to create dest dir: {}", e))?;

    for file_id in &request.file_ids {
        // Look up file in catalog by ID
        let file = match state.db.get_catalog_file(file_id).map_err(|e| e.to_string())? {
            Some(f) => f,
            None => {
                tracing::warn!("File not found in catalog: {}", file_id);
                continue;
            }
        };
        let source = std::path::Path::new(&file.dest_path);
        let filename = source
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let dest = dest_base.join(&filename);

        // Copy file
        if source.exists() {
            std::fs::copy(source, &dest).map_err(|e| format!("Failed to copy: {}", e))?;
            tracing::info!("Restored: {} -> {}", source.display(), dest.display());
        } else {
            tracing::warn!("Source file not found: {}", source.display());
        }
    }

    Ok(job_id)
}

/// Look up catalog entries by their destination paths
/// Used by CatalogBrowser to identify which files in a remote folder are in the catalog
#[tauri::command]
pub async fn get_catalog_entries_by_dest_paths(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Result<Vec<CatalogEntry>, String> {
    if paths.is_empty() {
        return Ok(vec![]);
    }

    tracing::debug!("Looking up {} dest paths in catalog", paths.len());

    let results = state
        .db
        .get_catalog_entries_by_dest_paths(&paths)
        .map_err(|e| e.to_string())?;

    Ok(results.into_iter().map(CatalogEntry::from).collect())
}

/// List all catalog files for tree view browser
#[tauri::command]
pub async fn list_catalog_files(
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<CatalogEntry>, String> {
    let max_limit = limit.unwrap_or(10000);
    tracing::info!("Listing catalog files (limit: {})", max_limit);

    let results = state
        .db
        .list_all_catalog_files(max_limit)
        .map_err(|e| e.to_string())?;

    Ok(results.into_iter().map(CatalogEntry::from).collect())
}

#[tauri::command]
pub async fn get_catalog_stats(state: State<'_, AppState>) -> Result<CatalogStats, String> {
    // Query catalog stats using direct SQL (not FTS5 search)
    let stats = state
        .db
        .get_catalog_stats()
        .map_err(|e| e.to_string())?;

    Ok(CatalogStats {
        total_files: stats.total_files,
        total_bytes: stats.total_bytes,
        encrypted_files: stats.encrypted_files,
    })
}

/// Delete a single catalog entry by file_id
#[tauri::command]
pub async fn delete_catalog_entry(
    state: State<'_, AppState>,
    file_id: String,
) -> Result<bool, String> {
    // Validate file_id is a valid UUID
    validate_uuid(&file_id, "file_id").map_err(|e| e.to_string())?;

    tracing::info!("Deleting catalog entry: {}", file_id);

    let deleted = state
        .db
        .delete_catalog_entry(&file_id)
        .map_err(|e| e.to_string())?;

    if deleted {
        tracing::info!("Deleted catalog entry: {}", file_id);
    } else {
        tracing::warn!("Catalog entry not found: {}", file_id);
    }

    Ok(deleted)
}

/// Delete multiple catalog entries by file_ids
#[tauri::command]
pub async fn delete_catalog_entries(
    state: State<'_, AppState>,
    file_ids: Vec<String>,
) -> Result<usize, String> {
    // Validate all file_ids are valid UUIDs
    validate_file_ids(&file_ids).map_err(|e| e.to_string())?;

    tracing::info!("Deleting {} catalog entries", file_ids.len());

    let deleted = state
        .db
        .delete_catalog_entries(&file_ids)
        .map_err(|e| e.to_string())?;

    tracing::info!("Deleted {} catalog entries", deleted);

    Ok(deleted)
}

/// Clear all catalog entries
/// WARNING: This is destructive and cannot be undone
#[tauri::command]
pub async fn clear_catalog(state: State<'_, AppState>) -> Result<usize, String> {
    tracing::warn!("Clearing all catalog entries!");

    let deleted = state.db.clear_catalog().map_err(|e| e.to_string())?;

    tracing::info!("Cleared {} catalog entries", deleted);

    Ok(deleted)
}

/// Result of catalog sync operation
#[derive(Debug, Serialize, Deserialize)]
pub struct SyncResult {
    /// Number of entries checked
    pub checked: usize,
    /// Number of orphaned entries removed (dest file missing)
    pub removed: usize,
    /// Number of valid entries kept
    pub kept: usize,
}

/// Check if a file is confirmed missing (only on explicit NotFound error)
/// Returns true only if we're certain the file doesn't exist
/// Returns false for permission errors, IO errors, or if file exists
fn is_confirmed_missing(path: &std::path::Path) -> bool {
    match std::fs::metadata(path) {
        Ok(_) => false, // File exists
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Sync catalog with filesystem - removes entries where destination file no longer exists
/// This is useful after manually deleting files from the destination
///
/// Safety features:
/// - Uses metadata() instead of exists() to distinguish NotFound from IO/permission errors
/// - Only deletes entries when file is confirmed missing (NotFound)
/// - Paginates through catalog to handle any size
/// - Runs filesystem checks in spawn_blocking to avoid blocking async runtime
#[tauri::command]
pub async fn sync_catalog(state: State<'_, AppState>) -> Result<SyncResult, String> {
    tracing::info!("Syncing catalog with filesystem...");

    const PAGE_SIZE: u32 = 5000;
    let mut offset: u32 = 0;
    let mut total_checked: usize = 0;
    let mut orphaned_ids: Vec<String> = Vec::new();

    // Paginate through all catalog entries
    loop {
        let entries = state
            .db
            .list_catalog_for_sync(PAGE_SIZE, offset)
            .map_err(|e| e.to_string())?;

        if entries.is_empty() {
            break;
        }

        let batch_size = entries.len();
        total_checked += batch_size;

        // Check filesystem in spawn_blocking to avoid blocking async runtime
        let batch_orphaned = tokio::task::spawn_blocking(move || {
            let mut missing: Vec<String> = Vec::new();
            for entry in entries {
                let dest_path = std::path::Path::new(&entry.dest_path);
                if is_confirmed_missing(dest_path) {
                    missing.push(entry.file_id);
                }
            }
            missing
        })
        .await
        .map_err(|e| format!("Spawn blocking failed: {}", e))?;

        // Log any orphaned files found in this batch
        for file_id in &batch_orphaned {
            tracing::debug!(file_id = %file_id, "Destination file confirmed missing, marking for removal");
        }
        orphaned_ids.extend(batch_orphaned);

        // If we got fewer than PAGE_SIZE, we've reached the end
        if (batch_size as u32) < PAGE_SIZE {
            break;
        }

        offset += PAGE_SIZE;
    }

    let removed_count = orphaned_ids.len();
    let kept_count = total_checked.saturating_sub(removed_count);

    // Delete orphaned entries (already chunked in delete_catalog_entries)
    if !orphaned_ids.is_empty() {
        state
            .db
            .delete_catalog_entries(&orphaned_ids)
            .map_err(|e| e.to_string())?;
    }

    tracing::info!(
        checked = total_checked,
        removed = removed_count,
        kept = kept_count,
        "Catalog sync complete"
    );

    Ok(SyncResult {
        checked: total_checked,
        removed: removed_count,
        kept: kept_count,
    })
}
