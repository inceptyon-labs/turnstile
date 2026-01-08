//! Path normalization, template expansion, and safety validation.
//!
//! # Security
//!
//! All path validation functions in this module are designed to prevent
//! directory traversal attacks, including those using symlinks. The key
//! principle is to always canonicalize paths BEFORE checking containment.

use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PathError {
    #[error("Path escapes base directory: {path} resolved to {resolved}")]
    EscapesBase { path: String, resolved: String },
    #[error("Path contains directory traversal: {0}")]
    DirectoryTraversal(String),
    #[error("Path is not absolute: {0}")]
    NotAbsolute(String),
    #[error("Invalid path: {0}")]
    Invalid(String),
    #[error("Path not found: {0}")]
    NotFound(String),
    #[error("Base directory does not exist: {0}")]
    BaseNotFound(String),
}

/// Check if path contains directory traversal sequences (.. components)
fn contains_traversal(path: &Path) -> bool {
    path.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Normalize and canonicalize a path, ensuring it stays within a base directory.
///
/// This is the SAFE way to normalize paths - it resolves symlinks first,
/// then verifies the resolved path is within the expected base directory.
///
/// # Security
///
/// This function prevents symlink-based directory traversal attacks by:
/// 1. Canonicalizing the base directory first
/// 2. Canonicalizing the target path (resolving all symlinks)
/// 3. Verifying the resolved path starts with the base directory
///
/// # Arguments
///
/// * `path` - The path to normalize (can be relative to base or absolute)
/// * `base` - The base directory that the path must stay within
///
/// # Returns
///
/// The canonicalized absolute path if valid, or an error if:
/// - The base directory doesn't exist
/// - The path doesn't exist
/// - The resolved path escapes the base directory
pub fn normalize_within_base(
    path: impl AsRef<Path>,
    base: impl AsRef<Path>,
) -> Result<PathBuf, PathError> {
    let path = path.as_ref();
    let base = base.as_ref();

    // Canonicalize base directory first
    let canonical_base = base
        .canonicalize()
        .map_err(|_| PathError::BaseNotFound(base.display().to_string()))?;

    // Build the full path if relative
    let full_path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        canonical_base.join(path)
    };

    // Check for obvious traversal in the input (defense in depth)
    if contains_traversal(path) {
        return Err(PathError::DirectoryTraversal(path.display().to_string()));
    }

    // Canonicalize the full path (resolves symlinks)
    let canonical_path = full_path
        .canonicalize()
        .map_err(|_| PathError::NotFound(full_path.display().to_string()))?;

    // CRITICAL: Verify the resolved path is within the base directory
    if !canonical_path.starts_with(&canonical_base) {
        return Err(PathError::EscapesBase {
            path: path.display().to_string(),
            resolved: canonical_path.display().to_string(),
        });
    }

    Ok(canonical_path)
}

/// Normalize a path for non-existent destinations (e.g., creating new files).
///
/// This validates the path structure without requiring the file to exist.
/// It checks:
/// 1. No traversal sequences in the path
/// 2. The parent directory exists and is within the base
/// 3. The final path would be within the base directory
///
/// # Security
///
/// For paths where the file doesn't exist yet, we can't fully canonicalize.
/// Instead, we canonicalize the parent and verify containment.
pub fn normalize_new_path_within_base(
    path: impl AsRef<Path>,
    base: impl AsRef<Path>,
) -> Result<PathBuf, PathError> {
    let path = path.as_ref();
    let base = base.as_ref();

    // Canonicalize base directory first
    let canonical_base = base
        .canonicalize()
        .map_err(|_| PathError::BaseNotFound(base.display().to_string()))?;

    // Reject any traversal sequences
    if contains_traversal(path) {
        return Err(PathError::DirectoryTraversal(path.display().to_string()));
    }

    // Build the full path
    let full_path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        canonical_base.join(path)
    };

    // Get the parent directory (which should exist)
    let parent = full_path
        .parent()
        .ok_or_else(|| PathError::Invalid(full_path.display().to_string()))?;

    // Canonicalize parent (this resolves any symlinks in the path to the parent)
    let canonical_parent = if parent.exists() {
        parent
            .canonicalize()
            .map_err(|_| PathError::Invalid(parent.display().to_string()))?
    } else {
        // If parent doesn't exist, do a simple lexical check
        // This is less secure but necessary for creating nested directories
        let normalized = lexically_normalize(&full_path);
        if !normalized.starts_with(&canonical_base) {
            return Err(PathError::EscapesBase {
                path: path.display().to_string(),
                resolved: normalized.display().to_string(),
            });
        }
        return Ok(normalized);
    };

    // Verify parent is within base
    if !canonical_parent.starts_with(&canonical_base) {
        return Err(PathError::EscapesBase {
            path: path.display().to_string(),
            resolved: canonical_parent.display().to_string(),
        });
    }

    // Construct final path with canonical parent + filename
    let filename = full_path
        .file_name()
        .ok_or_else(|| PathError::Invalid(full_path.display().to_string()))?;

    Ok(canonical_parent.join(filename))
}

/// Lexically normalize a path (resolve . and .. without touching filesystem).
///
/// This is used as a fallback when parent directories don't exist yet.
/// NOTE: This does NOT resolve symlinks and should only be used when
/// the parent path has already been verified.
fn lexically_normalize(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            other => result.push(other),
        }
    }
    result
}

/// Validate that a source path is safe to read from.
///
/// This is a simpler validation for source files that just checks
/// the path exists and is absolute. Use `normalize_within_base` for
/// stricter validation when writing to controlled directories.
pub fn validate_source_path(path: impl AsRef<Path>) -> Result<PathBuf, PathError> {
    let path = path.as_ref();

    if !path.is_absolute() {
        return Err(PathError::NotAbsolute(path.display().to_string()));
    }

    // Reject obvious traversal (defense in depth)
    if contains_traversal(path) {
        return Err(PathError::DirectoryTraversal(path.display().to_string()));
    }

    // Canonicalize to resolve symlinks and verify existence
    path.canonicalize()
        .map_err(|_| PathError::NotFound(path.display().to_string()))
}

/// Legacy function - validates path structure without base directory check.
///
/// # Warning
///
/// This function does NOT protect against symlink attacks. Use
/// `normalize_within_base` when writing to controlled directories.
#[deprecated(
    since = "0.1.0",
    note = "Use normalize_within_base for secure path validation"
)]
pub fn validate_safe(path: impl AsRef<Path>) -> Result<PathBuf, PathError> {
    let path = path.as_ref();

    if !path.is_absolute() {
        return Err(PathError::NotAbsolute(path.display().to_string()));
    }

    if contains_traversal(path) {
        return Err(PathError::DirectoryTraversal(path.display().to_string()));
    }

    Ok(path.to_path_buf())
}

/// Template variables for destination path expansion
#[derive(Debug, Clone)]
pub struct TemplateVars {
    pub root: String,
    pub device: String,
    pub yyyy: String,
    pub mm: String,
    pub dd: String,
    pub source_relpath: String,
}

impl TemplateVars {
    pub fn new(root: &str, device: &str, source_relpath: &str) -> Self {
        let now = chrono::Utc::now();
        Self {
            root: root.to_string(),
            device: device.to_string(),
            yyyy: now.format("%Y").to_string(),
            mm: now.format("%m").to_string(),
            dd: now.format("%d").to_string(),
            source_relpath: source_relpath.to_string(),
        }
    }
}

/// Expand template variables in a path string
pub fn expand_template(template: &str, vars: &TemplateVars) -> String {
    template
        .replace("{root}", &vars.root)
        .replace("{device}", &vars.device)
        .replace("{yyyy}", &vars.yyyy)
        .replace("{mm}", &vars.mm)
        .replace("{dd}", &vars.dd)
        .replace("{source_relpath}", &vars.source_relpath)
}

/// Expand template and validate the result stays within the root directory.
///
/// This is the recommended way to expand destination templates securely.
pub fn expand_and_validate_template(
    template: &str,
    vars: &TemplateVars,
) -> Result<PathBuf, PathError> {
    let expanded = expand_template(template, vars);
    let expanded_path = PathBuf::from(&expanded);

    // The root from vars should be our base directory
    let base = PathBuf::from(&vars.root);

    // Use the new path validation since dest likely doesn't exist yet
    normalize_new_path_within_base(&expanded_path, &base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn test_contains_traversal() {
        assert!(contains_traversal(Path::new("/foo/../bar")));
        assert!(contains_traversal(Path::new("../bar")));
        assert!(!contains_traversal(Path::new("/foo/bar")));
        assert!(!contains_traversal(Path::new("foo/bar")));
    }

    #[test]
    fn test_normalize_within_base_valid() {
        let temp = TempDir::new().unwrap();
        let base = temp.path();

        // Create a subdirectory and file
        let subdir = base.join("subdir");
        fs::create_dir(&subdir).unwrap();
        let file = subdir.join("test.txt");
        fs::write(&file, "test").unwrap();

        // Valid path within base
        let result = normalize_within_base(&file, base);
        assert!(result.is_ok());
        assert!(result.unwrap().starts_with(base.canonicalize().unwrap()));
    }

    #[test]
    fn test_normalize_within_base_rejects_traversal() {
        let temp = TempDir::new().unwrap();
        let base = temp.path();

        // Create subdir
        let subdir = base.join("subdir");
        fs::create_dir(&subdir).unwrap();

        // Path with traversal should fail
        let bad_path = subdir.join("../../../etc/passwd");
        let result = normalize_within_base(&bad_path, base);
        assert!(result.is_err());
    }

    #[test]
    fn test_normalize_within_base_rejects_symlink_escape() {
        let temp = TempDir::new().unwrap();
        let base = temp.path();

        // Create a symlink pointing outside base
        let link_path = base.join("escape_link");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            // Create symlink to /tmp (outside our base)
            let _ = symlink("/tmp", &link_path);

            if link_path.exists() {
                let result = normalize_within_base(&link_path, base);
                assert!(result.is_err(), "Symlink escape should be rejected");
            }
        }
    }

    #[test]
    fn test_validate_source_path() {
        let temp = TempDir::new().unwrap();
        let file = temp.path().join("test.txt");
        fs::write(&file, "test").unwrap();

        // Valid absolute path
        let result = validate_source_path(&file);
        assert!(result.is_ok());

        // Relative path should fail
        let result = validate_source_path("relative/path");
        assert!(result.is_err());

        // Non-existent path should fail
        let result = validate_source_path("/nonexistent/path/file.txt");
        assert!(result.is_err());
    }

    #[test]
    fn test_lexically_normalize() {
        assert_eq!(
            lexically_normalize(Path::new("/foo/bar/../baz")),
            PathBuf::from("/foo/baz")
        );
        assert_eq!(
            lexically_normalize(Path::new("/foo/./bar")),
            PathBuf::from("/foo/bar")
        );
        assert_eq!(
            lexically_normalize(Path::new("/foo/bar/../../baz")),
            PathBuf::from("/baz")
        );
    }

    #[test]
    #[allow(deprecated)]
    fn test_validate_safe_deprecated() {
        // Test the deprecated function still works
        assert!(validate_safe("/foo/bar").is_ok());
        assert!(validate_safe("foo/bar").is_err());
        assert!(validate_safe("/foo/../bar").is_err());
    }

    #[test]
    fn test_expand_template() {
        let vars = TemplateVars {
            root: "/mnt/storage".to_string(),
            device: "macbook".to_string(),
            yyyy: "2026".to_string(),
            mm: "01".to_string(),
            dd: "06".to_string(),
            source_relpath: "Photos/vacation.jpg".to_string(),
        };

        let result = expand_template("{root}/{device}/{yyyy}/{mm}/{source_relpath}", &vars);
        assert_eq!(result, "/mnt/storage/macbook/2026/01/Photos/vacation.jpg");
    }

    #[test]
    fn test_expand_and_validate_template() {
        let temp = TempDir::new().unwrap();
        let base = temp.path();

        // Create the device/date directories
        let dest_dir = base.join("macbook/2026/01/Photos");
        fs::create_dir_all(&dest_dir).unwrap();

        let vars = TemplateVars {
            root: base.to_string_lossy().to_string(),
            device: "macbook".to_string(),
            yyyy: "2026".to_string(),
            mm: "01".to_string(),
            dd: "06".to_string(),
            source_relpath: "Photos/vacation.jpg".to_string(),
        };

        let result =
            expand_and_validate_template("{root}/{device}/{yyyy}/{mm}/{source_relpath}", &vars);
        assert!(result.is_ok());

        // Template with traversal should fail
        let bad_vars = TemplateVars {
            source_relpath: "../../../escape.txt".to_string(),
            ..vars
        };
        let result =
            expand_and_validate_template("{root}/{device}/{yyyy}/{mm}/{source_relpath}", &bad_vars);
        assert!(result.is_err());
    }
}
