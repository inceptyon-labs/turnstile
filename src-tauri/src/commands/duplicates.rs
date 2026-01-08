//! Commands for duplicate detection.

use crate::core::duplicates::{
    check_for_duplicates, filter_duplicates, DuplicateAction, DuplicateCheckResult, DuplicateInfo,
};
use crate::AppState;
use serde::{Deserialize, Serialize};
use tauri::State;

/// Request to check files for duplicates
#[derive(Debug, Deserialize)]
pub struct CheckDuplicatesRequest {
    /// List of (source_path, checksum) pairs to check
    pub files: Vec<FileToCheck>,
}

#[derive(Debug, Deserialize)]
pub struct FileToCheck {
    pub source_path: String,
    pub checksum: String,
}

/// Response from duplicate check
#[derive(Debug, Serialize)]
pub struct CheckDuplicatesResponse {
    pub has_duplicates: bool,
    pub duplicates: Vec<DuplicateInfo>,
    pub files_checked: usize,
    pub unique_count: usize,
}

impl From<DuplicateCheckResult> for CheckDuplicatesResponse {
    fn from(result: DuplicateCheckResult) -> Self {
        Self {
            has_duplicates: result.has_duplicates(),
            duplicates: result.duplicates,
            files_checked: result.files_checked,
            unique_count: result.unique_count,
        }
    }
}

/// Check a list of files for duplicates in the catalog
#[tauri::command]
pub async fn check_duplicates(
    state: State<'_, AppState>,
    request: CheckDuplicatesRequest,
) -> Result<CheckDuplicatesResponse, String> {
    let files: Vec<(String, String)> = request
        .files
        .into_iter()
        .map(|f| (f.source_path, f.checksum))
        .collect();

    let result = check_for_duplicates(&state.db, &files).map_err(|e| e.to_string())?;

    Ok(result.into())
}

/// Request to filter files based on duplicate action
#[derive(Debug, Deserialize)]
pub struct FilterDuplicatesRequest {
    pub files: Vec<FileToCheck>,
    pub action: DuplicateAction,
}

/// Response with filtered files
#[derive(Debug, Serialize)]
pub struct FilterDuplicatesResponse {
    pub files: Vec<FilteredFile>,
}

#[derive(Debug, Serialize)]
pub struct FilteredFile {
    pub source_path: String,
    pub checksum: String,
}

/// Filter files based on duplicate action (skip, reupload, abort)
#[tauri::command]
pub async fn filter_duplicates_action(
    state: State<'_, AppState>,
    request: FilterDuplicatesRequest,
) -> Result<FilterDuplicatesResponse, String> {
    let files: Vec<(String, String)> = request
        .files
        .iter()
        .map(|f| (f.source_path.clone(), f.checksum.clone()))
        .collect();

    // First check for duplicates
    let duplicates = check_for_duplicates(&state.db, &files).map_err(|e| e.to_string())?;

    // Filter based on action
    let filtered = filter_duplicates(files, &duplicates, request.action)
        .map_err(|e| e.to_string())?;

    Ok(FilterDuplicatesResponse {
        files: filtered
            .into_iter()
            .map(|(source_path, checksum)| FilteredFile {
                source_path,
                checksum,
            })
            .collect(),
    })
}

/// Check if a single file is a duplicate
#[tauri::command]
pub async fn is_file_duplicate(
    state: State<'_, AppState>,
    source_path: String,
    checksum: String,
) -> Result<bool, String> {
    Ok(crate::core::duplicates::is_duplicate(
        &state.db,
        &source_path,
        &checksum,
    ))
}
