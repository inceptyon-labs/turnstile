//! Input validation for Tauri commands.
//!
//! All user input from the frontend must be validated before use.
//! This module provides validation helpers to prevent:
//! - Path traversal attacks
//! - Invalid UUIDs
//! - Malformed queries

use std::path::Path;
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum ValidationError {
    #[error("Invalid UUID format: {0}")]
    InvalidUuid(String),
    #[error("Path contains directory traversal: {0}")]
    PathTraversal(String),
    #[error("Path is not absolute: {0}")]
    NotAbsolute(String),
    #[error("Empty input not allowed for: {0}")]
    Empty(String),
    #[error("Input too long (max {max}): {field}")]
    TooLong { field: String, max: usize },
    #[error("Invalid characters in: {0}")]
    InvalidChars(String),
}

/// Maximum length for search queries
pub const MAX_QUERY_LENGTH: usize = 500;

/// Maximum number of items in a batch request
pub const MAX_BATCH_SIZE: usize = 1000;

/// Validate a UUID string
pub fn validate_uuid(input: &str, field: &str) -> Result<Uuid, ValidationError> {
    if input.is_empty() {
        return Err(ValidationError::Empty(field.to_string()));
    }
    Uuid::parse_str(input).map_err(|_| ValidationError::InvalidUuid(input.to_string()))
}

/// Check if a path contains directory traversal sequences
fn contains_traversal(path: &str) -> bool {
    let path = Path::new(path);
    path.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Validate a source path (must be absolute, no traversal)
pub fn validate_source_path(path: &str) -> Result<(), ValidationError> {
    if path.is_empty() {
        return Err(ValidationError::Empty("source_path".to_string()));
    }
    if contains_traversal(path) {
        return Err(ValidationError::PathTraversal(path.to_string()));
    }
    if !Path::new(path).is_absolute() {
        return Err(ValidationError::NotAbsolute(path.to_string()));
    }
    Ok(())
}

/// Validate a destination path (must be absolute, no traversal)
pub fn validate_dest_path(path: &str) -> Result<(), ValidationError> {
    if path.is_empty() {
        return Err(ValidationError::Empty("dest_path".to_string()));
    }
    if contains_traversal(path) {
        return Err(ValidationError::PathTraversal(path.to_string()));
    }
    // Dest paths can be relative in templates, but if absolute must be valid
    if Path::new(path).is_absolute() && contains_traversal(path) {
        return Err(ValidationError::PathTraversal(path.to_string()));
    }
    Ok(())
}

/// Validate a destination template (no traversal in template placeholders)
pub fn validate_dest_template(template: &str) -> Result<(), ValidationError> {
    if template.is_empty() {
        return Err(ValidationError::Empty("dest_template".to_string()));
    }
    // Check for traversal outside of template placeholders
    // Templates like {root}/{device}/.. are suspicious
    let without_placeholders = template
        .replace("{root}", "")
        .replace("{device}", "")
        .replace("{yyyy}", "")
        .replace("{mm}", "")
        .replace("{dd}", "")
        .replace("{source_relpath}", "");

    if contains_traversal(&without_placeholders) {
        return Err(ValidationError::PathTraversal(template.to_string()));
    }
    Ok(())
}

/// Validate a batch of source paths
pub fn validate_source_paths(paths: &[String]) -> Result<(), ValidationError> {
    if paths.is_empty() {
        return Err(ValidationError::Empty("source_paths".to_string()));
    }
    if paths.len() > MAX_BATCH_SIZE {
        return Err(ValidationError::TooLong {
            field: "source_paths".to_string(),
            max: MAX_BATCH_SIZE,
        });
    }
    for path in paths {
        validate_source_path(path)?;
    }
    Ok(())
}

/// Validate a search query (length limits, no dangerous chars)
pub fn validate_search_query(query: &str) -> Result<String, ValidationError> {
    if query.is_empty() {
        return Err(ValidationError::Empty("query".to_string()));
    }
    if query.len() > MAX_QUERY_LENGTH {
        return Err(ValidationError::TooLong {
            field: "query".to_string(),
            max: MAX_QUERY_LENGTH,
        });
    }
    // Sanitize the query for FTS5 - escape special characters
    // FTS5 special chars: " ' ( ) * : AND OR NOT NEAR
    Ok(sanitize_fts5_query(query))
}

/// Sanitize a string for use in FTS5 queries.
///
/// This escapes special FTS5 syntax to prevent query injection:
/// - Wrap terms in double quotes to treat as literal
/// - Escape internal double quotes
pub fn sanitize_fts5_query(query: &str) -> String {
    // Escape double quotes and wrap in quotes for literal matching
    let escaped = query.replace('"', "\"\"");
    format!("\"{}\"", escaped)
}

/// Validate a batch of file IDs
pub fn validate_file_ids(ids: &[String]) -> Result<Vec<Uuid>, ValidationError> {
    if ids.is_empty() {
        return Err(ValidationError::Empty("file_ids".to_string()));
    }
    if ids.len() > MAX_BATCH_SIZE {
        return Err(ValidationError::TooLong {
            field: "file_ids".to_string(),
            max: MAX_BATCH_SIZE,
        });
    }
    ids.iter()
        .map(|id| validate_uuid(id, "file_id"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_uuid() {
        assert!(validate_uuid("550e8400-e29b-41d4-a716-446655440000", "test").is_ok());
        assert!(validate_uuid("invalid", "test").is_err());
        assert!(validate_uuid("", "test").is_err());
    }

    #[test]
    fn test_validate_source_path() {
        assert!(validate_source_path("/Users/test/file.txt").is_ok());
        assert!(validate_source_path("relative/path").is_err());
        assert!(validate_source_path("/foo/../bar").is_err());
        assert!(validate_source_path("").is_err());
    }

    #[test]
    fn test_validate_dest_template() {
        assert!(validate_dest_template("{root}/{device}/{yyyy}/{mm}").is_ok());
        assert!(validate_dest_template("{root}/../escape").is_err());
        assert!(validate_dest_template("").is_err());
    }

    #[test]
    fn test_sanitize_fts5_query() {
        // Basic query becomes quoted
        assert_eq!(sanitize_fts5_query("hello"), "\"hello\"");
        // Quotes are escaped
        assert_eq!(sanitize_fts5_query("hello\"world"), "\"hello\"\"world\"");
        // Special FTS5 operators are neutralized by quoting
        assert_eq!(sanitize_fts5_query("foo AND bar"), "\"foo AND bar\"");
        assert_eq!(sanitize_fts5_query("foo OR bar"), "\"foo OR bar\"");
    }

    #[test]
    fn test_validate_search_query_length() {
        let long_query = "a".repeat(MAX_QUERY_LENGTH + 1);
        assert!(validate_search_query(&long_query).is_err());
    }
}
