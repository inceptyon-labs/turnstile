//! Directory walking and file manifest creation with exclusion patterns.

use std::path::{Path, PathBuf};
use thiserror::Error;
use walkdir::WalkDir;

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Walk error: {0}")]
    Walk(#[from] walkdir::Error),
    #[error("Glob pattern error: {0}")]
    GlobPattern(#[from] glob::PatternError),
}

/// File entry in a manifest
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: PathBuf,
    pub relative_path: PathBuf,
    pub size: u64,
    pub modified: i64,
}

/// Default exclusion patterns
pub const DEFAULT_EXCLUSIONS: &[&str] = &[
    "**/.DS_Store",
    "**/._*",
    "**/.Spotlight-V100/**",
    "**/.Trashes/**",
    "**/node_modules/**",
    "**/.git/**",
    "**/__pycache__/**",
    "**/.venv/**",
    "**/target/**",
];

/// Check if a path matches any exclusion pattern
pub fn matches_exclusion(path: &Path, patterns: &[glob::Pattern]) -> bool {
    let path_str = path.to_string_lossy();
    patterns.iter().any(|p| p.matches(&path_str))
}

/// Compile exclusion patterns
pub fn compile_patterns(patterns: &[&str]) -> Result<Vec<glob::Pattern>, ManifestError> {
    patterns
        .iter()
        .map(|p| glob::Pattern::new(p).map_err(ManifestError::from))
        .collect()
}

/// Walk a directory and build a file manifest
pub fn walk_directory(
    root: impl AsRef<Path>,
    exclusions: &[glob::Pattern],
) -> Result<Vec<FileEntry>, ManifestError> {
    let root = root.as_ref();
    let mut entries = Vec::new();

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !matches_exclusion(e.path(), exclusions))
    {
        let entry = entry?;
        if entry.file_type().is_file() {
            let metadata = entry.metadata()?;
            let relative_path = entry
                .path()
                .strip_prefix(root)
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|_| entry.path().to_path_buf());

            let modified = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);

            entries.push(FileEntry {
                path: entry.path().to_path_buf(),
                relative_path,
                size: metadata.len(),
                modified,
            });
        }
    }

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compile_patterns() {
        let patterns = compile_patterns(&["**/.DS_Store", "**/node_modules/**"]).unwrap();
        assert_eq!(patterns.len(), 2);
    }

    #[test]
    fn test_matches_exclusion() {
        let patterns = compile_patterns(&["**/.DS_Store"]).unwrap();
        assert!(matches_exclusion(Path::new("/foo/.DS_Store"), &patterns));
        assert!(!matches_exclusion(Path::new("/foo/bar.txt"), &patterns));
    }
}
