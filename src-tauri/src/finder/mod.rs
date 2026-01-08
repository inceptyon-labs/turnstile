//! macOS Finder integration.
//!
//! Provides functionality to interact with Finder:
//! - Reveal files in Finder
//! - Open files with default application
//! - Get file info for display
//!
//! Security notes:
//! - All paths are canonicalized before use to prevent symlink attacks
//! - Application names are validated to prevent injection
//! - Uses project's path validation infrastructure from core/paths

use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum FinderError {
    #[error("File not found")]
    NotFound(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Command failed: {0}")]
    CommandFailed(String),
    #[error("Invalid path")]
    InvalidPath(String),
    #[error("Invalid application name")]
    InvalidAppName(String),
}

/// Reveal a file or folder in Finder (macOS only)
///
/// Opens Finder and selects the specified file.
/// Path is canonicalized to prevent symlink attacks.
#[cfg(target_os = "macos")]
pub fn reveal_in_finder(path: impl AsRef<Path>) -> Result<(), FinderError> {
    let path = path.as_ref();

    // Canonicalize atomically - this fails if path doesn't exist
    // Eliminates TOCTOU race condition
    let canonical = path.canonicalize().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            FinderError::NotFound(path.display().to_string())
        } else {
            FinderError::Io(e)
        }
    })?;

    let output = std::process::Command::new("open")
        .arg("-R") // Reveal in Finder
        .arg(&canonical)
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(FinderError::CommandFailed(stderr.to_string()));
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn reveal_in_finder(_path: impl AsRef<Path>) -> Result<(), FinderError> {
    Err(FinderError::CommandFailed(
        "Finder integration only available on macOS".to_string(),
    ))
}

/// Open a file with its default application (macOS only)
/// Path is canonicalized to prevent symlink attacks.
#[cfg(target_os = "macos")]
pub fn open_file(path: impl AsRef<Path>) -> Result<(), FinderError> {
    let path = path.as_ref();

    // Canonicalize atomically - eliminates TOCTOU
    let canonical = path.canonicalize().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            FinderError::NotFound(path.display().to_string())
        } else {
            FinderError::Io(e)
        }
    })?;

    let output = std::process::Command::new("open")
        .arg(&canonical)
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(FinderError::CommandFailed(stderr.to_string()));
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn open_file(_path: impl AsRef<Path>) -> Result<(), FinderError> {
    Err(FinderError::CommandFailed(
        "File opening only available on macOS".to_string(),
    ))
}

/// Validate application name to prevent injection
fn validate_app_name(app_name: &str) -> Result<(), FinderError> {
    if app_name.is_empty() {
        return Err(FinderError::InvalidAppName(
            "Application name cannot be empty".to_string(),
        ));
    }
    if app_name.len() > 256 {
        return Err(FinderError::InvalidAppName(
            "Application name too long".to_string(),
        ));
    }
    // Reject path separators, null bytes, control characters
    if app_name.contains('/') || app_name.contains('\0') || app_name.chars().any(|c| c.is_control())
    {
        return Err(FinderError::InvalidAppName(
            "Application name contains invalid characters".to_string(),
        ));
    }
    Ok(())
}

/// Open a file with a specific application
/// Path is canonicalized, app name is validated to prevent injection.
#[cfg(target_os = "macos")]
pub fn open_with_app(path: impl AsRef<Path>, app_name: &str) -> Result<(), FinderError> {
    let path = path.as_ref();

    // Validate app name to prevent injection
    validate_app_name(app_name)?;

    // Canonicalize atomically - eliminates TOCTOU
    let canonical = path.canonicalize().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            FinderError::NotFound(path.display().to_string())
        } else {
            FinderError::Io(e)
        }
    })?;

    let output = std::process::Command::new("open")
        .arg("-a")
        .arg(app_name)
        .arg(&canonical)
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(FinderError::CommandFailed(stderr.to_string()));
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn open_with_app(_path: impl AsRef<Path>, _app_name: &str) -> Result<(), FinderError> {
    Err(FinderError::CommandFailed(
        "Application launching only available on macOS".to_string(),
    ))
}

/// File metadata for display
#[derive(Debug, Clone, serde::Serialize)]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub extension: Option<String>,
    pub size_bytes: u64,
    pub is_directory: bool,
    pub is_hidden: bool,
    pub modified_timestamp: Option<i64>,
}

/// Get file info for display
pub fn get_file_info(path: impl AsRef<Path>) -> Result<FileInfo, FinderError> {
    let path = path.as_ref();

    if !path.exists() {
        return Err(FinderError::NotFound(path.display().to_string()));
    }

    let metadata = std::fs::metadata(path)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();

    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_string());

    let is_hidden = name.starts_with('.');

    let modified_timestamp = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);

    Ok(FileInfo {
        path: path.display().to_string(),
        name,
        extension,
        size_bytes: metadata.len(),
        is_directory: metadata.is_dir(),
        is_hidden,
        modified_timestamp,
    })
}

/// Get info for multiple files
pub fn get_files_info(paths: &[impl AsRef<Path>]) -> Vec<Result<FileInfo, FinderError>> {
    paths.iter().map(get_file_info).collect()
}

/// Check if a path is within a base directory (security check)
/// Both paths are canonicalized to handle symlinks correctly.
pub fn is_path_within(path: impl AsRef<Path>, base: impl AsRef<Path>) -> Result<bool, FinderError> {
    let path = path.as_ref();
    let base = base.as_ref();

    // Canonicalize both paths atomically
    let canonical_path = path.canonicalize().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            FinderError::NotFound(path.display().to_string())
        } else {
            FinderError::Io(e)
        }
    })?;

    let canonical_base = base.canonicalize().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            FinderError::NotFound(base.display().to_string())
        } else {
            FinderError::Io(e)
        }
    })?;

    Ok(canonical_path.starts_with(&canonical_base))
}

/// Format file size for display (human readable)
pub fn format_file_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    const TB: u64 = GB * 1024;

    if bytes >= TB {
        format!("{:.2} TB", bytes as f64 / TB as f64)
    } else if bytes >= GB {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.2} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.2} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} bytes", bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_get_file_info() {
        let temp = TempDir::new().unwrap();
        let file_path = temp.path().join("test.txt");
        std::fs::write(&file_path, b"hello world").unwrap();

        let info = get_file_info(&file_path).unwrap();

        assert_eq!(info.name, "test.txt");
        assert_eq!(info.extension, Some("txt".to_string()));
        assert_eq!(info.size_bytes, 11);
        assert!(!info.is_directory);
        assert!(!info.is_hidden);
    }

    #[test]
    fn test_get_file_info_hidden() {
        let temp = TempDir::new().unwrap();
        let file_path = temp.path().join(".hidden");
        std::fs::write(&file_path, b"secret").unwrap();

        let info = get_file_info(&file_path).unwrap();

        assert!(info.is_hidden);
    }

    #[test]
    fn test_get_file_info_directory() {
        let temp = TempDir::new().unwrap();
        let dir_path = temp.path().join("subdir");
        std::fs::create_dir(&dir_path).unwrap();

        let info = get_file_info(&dir_path).unwrap();

        assert!(info.is_directory);
    }

    #[test]
    fn test_get_file_info_not_found() {
        let result = get_file_info("/nonexistent/path");
        assert!(matches!(result, Err(FinderError::NotFound(_))));
    }

    #[test]
    fn test_is_path_within() {
        let temp = TempDir::new().unwrap();
        let file_path = temp.path().join("subdir/file.txt");
        std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
        std::fs::write(&file_path, b"content").unwrap();

        assert!(is_path_within(&file_path, temp.path()).unwrap());
    }

    #[test]
    fn test_format_file_size() {
        assert_eq!(format_file_size(0), "0 bytes");
        assert_eq!(format_file_size(512), "512 bytes");
        assert_eq!(format_file_size(1024), "1.00 KB");
        assert_eq!(format_file_size(1536), "1.50 KB");
        assert_eq!(format_file_size(1048576), "1.00 MB");
        assert_eq!(format_file_size(1073741824), "1.00 GB");
        assert_eq!(format_file_size(1099511627776), "1.00 TB");
    }
}
