//! Duplicate detection for offload operations.
//!
//! Detects files that have already been offloaded based on path+checksum match.
//! Provides options: skip, re-upload, abort.

use crate::db::queries::CatalogFile;
use crate::db::Database;
use serde::{Deserialize, Serialize};

/// Result of duplicate detection for a single file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateInfo {
    /// Source path being checked
    pub source_path: String,
    /// Checksum of the source file
    pub checksum: String,
    /// The existing catalog entry if found
    pub existing: CatalogEntry,
}

/// Simplified catalog entry for frontend display
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub file_id: String,
    pub dest_path: String,
    pub offloaded_at: i64,
    pub size_bytes: u64,
}

impl From<CatalogFile> for CatalogEntry {
    fn from(cf: CatalogFile) -> Self {
        Self {
            file_id: cf.file_id,
            dest_path: cf.dest_path,
            offloaded_at: cf.offloaded_at,
            size_bytes: cf.size_bytes,
        }
    }
}

/// User's choice for how to handle duplicates
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateAction {
    /// Skip the duplicate file, don't re-upload
    Skip,
    /// Re-upload the file (creates new catalog entry)
    ReUpload,
    /// Abort the entire job
    Abort,
}

/// Result of checking multiple files for duplicates
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateCheckResult {
    /// Files that are duplicates
    pub duplicates: Vec<DuplicateInfo>,
    /// Number of files checked
    pub files_checked: usize,
    /// Number of unique files (not duplicates)
    pub unique_count: usize,
}

impl DuplicateCheckResult {
    pub fn has_duplicates(&self) -> bool {
        !self.duplicates.is_empty()
    }
}

/// Check a list of files for duplicates in the catalog
///
/// # Arguments
/// * `db` - Database reference
/// * `files` - List of (source_path, checksum) tuples
///
/// # Returns
/// DuplicateCheckResult with all duplicates found
pub fn check_for_duplicates(
    db: &Database,
    files: &[(String, String)],
) -> Result<DuplicateCheckResult, String> {
    let mut duplicates = Vec::new();
    let files_checked = files.len();

    for (source_path, checksum) in files {
        match db.find_duplicate(source_path, checksum) {
            Ok(Some(catalog_file)) => {
                duplicates.push(DuplicateInfo {
                    source_path: source_path.clone(),
                    checksum: checksum.clone(),
                    existing: catalog_file.into(),
                });
            }
            Ok(None) => {
                // Not a duplicate, continue
            }
            Err(e) => {
                tracing::warn!(
                    source_path = %source_path,
                    error = %e,
                    "Failed to check for duplicate"
                );
                // Continue checking other files
            }
        }
    }

    let unique_count = files_checked - duplicates.len();

    Ok(DuplicateCheckResult {
        duplicates,
        files_checked,
        unique_count,
    })
}

/// Filter a list of files based on duplicate action
///
/// Returns the list of files that should be processed (excluding skipped duplicates)
pub fn filter_duplicates(
    files: Vec<(String, String)>,
    duplicates: &DuplicateCheckResult,
    action: DuplicateAction,
) -> Result<Vec<(String, String)>, &'static str> {
    match action {
        DuplicateAction::Abort => Err("Job aborted due to duplicates"),
        DuplicateAction::Skip => {
            // Filter out duplicates
            let duplicate_paths: std::collections::HashSet<_> = duplicates
                .duplicates
                .iter()
                .map(|d| &d.source_path)
                .collect();

            Ok(files
                .into_iter()
                .filter(|(path, _)| !duplicate_paths.contains(path))
                .collect())
        }
        DuplicateAction::ReUpload => {
            // Keep all files
            Ok(files)
        }
    }
}

/// Check if a single file is a duplicate
pub fn is_duplicate(db: &Database, source_path: &str, checksum: &str) -> bool {
    db.find_duplicate(source_path, checksum)
        .map(|opt| opt.is_some())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::queries::NewCatalogEntry;
    use crate::db::Database;

    fn setup_db_with_catalog() -> Database {
        let db = Database::open_memory().unwrap();

        // Add a file to the catalog
        db.insert_catalog_entry(&NewCatalogEntry {
            file_id: "existing-file-1",
            source_path: "/Users/test/photo.jpg",
            dest_path: "/backup/photo.jpg",
            checksum: "sha256:abc123",
            size_bytes: 1024,
            is_encrypted: false,
            original_filename: None,
            device_id: "device-001",
            backend_used: "smb",
        })
        .unwrap();

        db
    }

    #[test]
    fn test_check_for_duplicates_finds_match() {
        let db = setup_db_with_catalog();

        let files = vec![
            ("/Users/test/photo.jpg".to_string(), "sha256:abc123".to_string()),
            ("/Users/test/new_photo.jpg".to_string(), "sha256:xyz789".to_string()),
        ];

        let result = check_for_duplicates(&db, &files).unwrap();

        assert_eq!(result.files_checked, 2);
        assert_eq!(result.duplicates.len(), 1);
        assert_eq!(result.unique_count, 1);
        assert_eq!(result.duplicates[0].source_path, "/Users/test/photo.jpg");
    }

    #[test]
    fn test_check_for_duplicates_different_checksum() {
        let db = setup_db_with_catalog();

        // Same path but different checksum = NOT a duplicate (file changed)
        let files = vec![(
            "/Users/test/photo.jpg".to_string(),
            "sha256:different".to_string(),
        )];

        let result = check_for_duplicates(&db, &files).unwrap();

        assert_eq!(result.duplicates.len(), 0);
        assert_eq!(result.unique_count, 1);
    }

    #[test]
    fn test_filter_duplicates_skip() {
        let db = setup_db_with_catalog();

        let files = vec![
            ("/Users/test/photo.jpg".to_string(), "sha256:abc123".to_string()),
            ("/Users/test/new.jpg".to_string(), "sha256:new".to_string()),
        ];

        let duplicates = check_for_duplicates(&db, &files).unwrap();
        let filtered = filter_duplicates(files, &duplicates, DuplicateAction::Skip).unwrap();

        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].0, "/Users/test/new.jpg");
    }

    #[test]
    fn test_filter_duplicates_reupload() {
        let db = setup_db_with_catalog();

        let files = vec![
            ("/Users/test/photo.jpg".to_string(), "sha256:abc123".to_string()),
            ("/Users/test/new.jpg".to_string(), "sha256:new".to_string()),
        ];

        let duplicates = check_for_duplicates(&db, &files).unwrap();
        let filtered = filter_duplicates(files, &duplicates, DuplicateAction::ReUpload).unwrap();

        assert_eq!(filtered.len(), 2); // All files kept
    }

    #[test]
    fn test_filter_duplicates_abort() {
        let db = setup_db_with_catalog();

        let files = vec![(
            "/Users/test/photo.jpg".to_string(),
            "sha256:abc123".to_string(),
        )];

        let duplicates = check_for_duplicates(&db, &files).unwrap();
        let result = filter_duplicates(files, &duplicates, DuplicateAction::Abort);

        assert!(result.is_err());
    }

    #[test]
    fn test_is_duplicate() {
        let db = setup_db_with_catalog();

        assert!(is_duplicate(&db, "/Users/test/photo.jpg", "sha256:abc123"));
        assert!(!is_duplicate(&db, "/Users/test/photo.jpg", "sha256:different"));
        assert!(!is_duplicate(&db, "/Users/test/other.jpg", "sha256:abc123"));
    }
}
