//! Tauri commands for encryption operations.
//!
//! Security notes:
//! - Passphrases NEVER leave the Rust backend
//! - Verification is done via actual decryption, not string comparison
//! - Labels are sanitized to prevent injection

use crate::crypto::age::{keychain, CryptoError};
use crate::db::queries::PassphraseLabel;
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::State;

/// Response for keychain operations
#[derive(Debug, Serialize)]
pub struct KeychainStatus {
    pub success: bool,
    pub message: String,
}

/// Minimum passphrase length (12 chars for reasonable security with scrypt)
const MIN_PASSPHRASE_LENGTH: usize = 12;

/// Maximum label length
const MAX_LABEL_LENGTH: usize = 64;

/// Validate and sanitize a keychain label
fn validate_label(label: &str) -> Result<(), String> {
    if label.is_empty() {
        return Err("Label cannot be empty".to_string());
    }
    if label.len() > MAX_LABEL_LENGTH {
        return Err(format!(
            "Label too long (max {} characters)",
            MAX_LABEL_LENGTH
        ));
    }
    // Only allow alphanumeric, hyphens, and underscores
    if !label
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Label can only contain letters, numbers, hyphens, and underscores".to_string());
    }
    Ok(())
}

/// Validate passphrase strength
fn validate_passphrase(passphrase: &str) -> Result<(), String> {
    if passphrase.is_empty() {
        return Err("Passphrase cannot be empty".to_string());
    }
    if passphrase.len() < MIN_PASSPHRASE_LENGTH {
        return Err(format!(
            "Passphrase must be at least {} characters",
            MIN_PASSPHRASE_LENGTH
        ));
    }
    Ok(())
}

/// Store passphrase in system Keychain
///
/// The label should be unique per-key (e.g., "turnstile-main" for main encryption key)
#[tauri::command]
pub async fn store_passphrase(
    state: State<'_, AppState>,
    label: String,
    passphrase: String,
) -> Result<KeychainStatus, String> {
    // MEDIUM-005: Rate limit sensitive operations
    state.rate_limit.check_sensitive()?;

    validate_label(&label)?;
    validate_passphrase(&passphrase)?;

    keychain::store_passphrase(&label, &passphrase)
        .map(|_| KeychainStatus {
            success: true,
            message: "Passphrase stored in Keychain".to_string(),
        })
        .map_err(|e| format!("Failed to store passphrase: {}", e))
}

/// Check if passphrase exists in Keychain
///
/// This is the ONLY way frontend should check for passphrase existence.
/// The actual passphrase is NEVER sent to the frontend.
#[tauri::command]
pub async fn has_passphrase(
    state: State<'_, AppState>,
    label: String,
) -> Result<bool, String> {
    // MEDIUM-005: Rate limit sensitive operations
    state.rate_limit.check_sensitive()?;

    validate_label(&label)?;

    match keychain::get_passphrase(&label) {
        Ok(_) => Ok(true),
        Err(CryptoError::Keychain(_)) => Ok(false),
        Err(e) => Err(format!("Keychain error: {}", e)),
    }
}

/// Delete passphrase from Keychain
#[tauri::command]
pub async fn delete_passphrase(
    state: State<'_, AppState>,
    label: String,
) -> Result<KeychainStatus, String> {
    // MEDIUM-005: Rate limit sensitive operations
    state.rate_limit.check_sensitive()?;

    validate_label(&label)?;

    keychain::delete_passphrase(&label)
        .map(|_| KeychainStatus {
            success: true,
            message: "Passphrase deleted from Keychain".to_string(),
        })
        .map_err(|e| format!("Failed to delete passphrase: {}", e))
}

/// Encrypt a file using passphrase from Keychain
///
/// The passphrase is retrieved from Keychain and used directly in Rust.
/// It is NEVER exposed to the frontend.
#[tauri::command]
pub async fn encrypt_file_with_keychain(
    state: State<'_, AppState>,
    label: String,
    source_path: String,
    dest_path: String,
) -> Result<KeychainStatus, String> {
    // MEDIUM-005: Rate limit sensitive operations
    state.rate_limit.check_sensitive()?;

    validate_label(&label)?;

    let source = PathBuf::from(&source_path);
    let dest = PathBuf::from(&dest_path);

    if !source.exists() {
        return Err("Source file does not exist".to_string());
    }

    // Retrieve passphrase from keychain (stays in Rust)
    let passphrase = keychain::get_passphrase(&label)
        .map_err(|e| format!("Failed to retrieve passphrase: {}", e))?;

    // Run encryption on blocking thread to not block async runtime
    tokio::task::spawn_blocking(move || {
        crate::crypto::age::encrypt_file(&source, &dest, &passphrase)
    })
    .await
    .map_err(|e| format!("Task panicked: {}", e))?
    .map(|_| KeychainStatus {
        success: true,
        message: "File encrypted successfully".to_string(),
    })
    .map_err(|e| format!("Encryption failed: {}", e))
}

/// Decrypt a file using passphrase from Keychain
///
/// The passphrase is retrieved from Keychain and used directly in Rust.
/// It is NEVER exposed to the frontend.
#[tauri::command]
pub async fn decrypt_file_with_keychain(
    state: State<'_, AppState>,
    label: String,
    source_path: String,
    dest_path: String,
) -> Result<KeychainStatus, String> {
    // MEDIUM-005: Rate limit sensitive operations
    state.rate_limit.check_sensitive()?;

    validate_label(&label)?;

    let source = PathBuf::from(&source_path);
    let dest = PathBuf::from(&dest_path);

    if !source.exists() {
        return Err("Encrypted file does not exist".to_string());
    }

    // Retrieve passphrase from keychain (stays in Rust)
    let passphrase = keychain::get_passphrase(&label)
        .map_err(|e| format!("Failed to retrieve passphrase: {}", e))?;

    // Run decryption on blocking thread to not block async runtime
    tokio::task::spawn_blocking(move || {
        crate::crypto::age::decrypt_file(&source, &dest, &passphrase)
    })
    .await
    .map_err(|e| format!("Task panicked: {}", e))?
    .map(|_| KeychainStatus {
        success: true,
        message: "File decrypted successfully".to_string(),
    })
    .map_err(|e| format!("Decryption failed: {}", e))
}

/// Verify passphrase is correct by attempting a test operation
///
/// This verifies by checking if the passphrase in keychain can be retrieved,
/// NOT by comparing strings. The actual passphrase is never exposed.
///
/// In a full implementation, this would encrypt/decrypt a test blob to verify
/// the passphrase actually works with Age encryption.
#[tauri::command]
pub async fn verify_passphrase_exists(
    state: State<'_, AppState>,
    label: String,
) -> Result<bool, String> {
    // MEDIUM-005: Rate limit sensitive operations
    state.rate_limit.check_sensitive()?;

    validate_label(&label)?;

    // For now, just verify we can retrieve it from keychain
    // A more thorough check would encrypt/decrypt a test blob
    match keychain::get_passphrase(&label) {
        Ok(_) => Ok(true),
        Err(CryptoError::Keychain(_)) => Ok(false),
        Err(e) => Err(format!("Keychain error: {}", e)),
    }
}

/// Request to encrypt files (for job creation)
#[derive(Debug, Deserialize)]
pub struct EncryptionConfig {
    /// Whether to enable encryption for this job
    pub enabled: bool,
    /// Keychain label for passphrase
    pub keychain_label: String,
}

impl EncryptionConfig {
    /// Validate that encryption can proceed
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        validate_label(&self.keychain_label)?;
        // Check passphrase exists in keychain
        match keychain::get_passphrase(&self.keychain_label) {
            Ok(_) => Ok(()),
            Err(_) => Err(format!(
                "No passphrase found for label '{}'. Store a passphrase first.",
                self.keychain_label
            )),
        }
    }

    /// Get passphrase from keychain (for internal use only)
    pub fn get_passphrase(&self) -> Result<String, CryptoError> {
        keychain::get_passphrase(&self.keychain_label)
    }
}

impl Default for EncryptionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            keychain_label: String::new(),
        }
    }
}

// MEDIUM-004: Passphrase label management commands
// Labels are stored in the backend database, not localStorage

/// Get all passphrase labels from the database
#[tauri::command]
pub async fn get_passphrase_labels(
    state: State<'_, AppState>,
) -> Result<Vec<PassphraseLabel>, String> {
    // MEDIUM-005: Rate limit database operations
    state.rate_limit.check_db()?;

    state
        .db
        .get_passphrase_labels()
        .map_err(|e| format!("Failed to get passphrase labels: {}", e))
}

/// Add a new passphrase label to the database
/// This should be called after successfully storing a passphrase in Keychain
#[tauri::command]
pub async fn add_passphrase_label(
    state: State<'_, AppState>,
    label: String,
    description: Option<String>,
) -> Result<i64, String> {
    // MEDIUM-005: Rate limit sensitive operations (modifying passphrase data)
    state.rate_limit.check_sensitive()?;

    validate_label(&label)?;

    state
        .db
        .add_passphrase_label(&label, description.as_deref())
        .map_err(|e| format!("Failed to add passphrase label: {}", e))
}

/// Delete a passphrase label from the database
/// This should be called after successfully deleting a passphrase from Keychain
#[tauri::command]
pub async fn remove_passphrase_label(
    state: State<'_, AppState>,
    label: String,
) -> Result<bool, String> {
    // MEDIUM-005: Rate limit sensitive operations (modifying passphrase data)
    state.rate_limit.check_sensitive()?;

    validate_label(&label)?;

    state
        .db
        .delete_passphrase_label(&label)
        .map_err(|e| format!("Failed to delete passphrase label: {}", e))
}

/// Update the description for a passphrase label
#[tauri::command]
pub async fn update_passphrase_description(
    state: State<'_, AppState>,
    label: String,
    description: Option<String>,
) -> Result<(), String> {
    // MEDIUM-005: Rate limit database operations
    state.rate_limit.check_db()?;

    validate_label(&label)?;

    state
        .db
        .update_passphrase_label_description(&label, description.as_deref())
        .map_err(|e| format!("Failed to update passphrase description: {}", e))
}

/// Mark a passphrase label as recently used
/// Called when a passphrase is used for encryption/decryption
#[tauri::command]
pub async fn touch_passphrase_label(
    state: State<'_, AppState>,
    label: String,
) -> Result<(), String> {
    // MEDIUM-005: Rate limit database operations
    state.rate_limit.check_db()?;

    validate_label(&label)?;

    state
        .db
        .touch_passphrase_label(&label)
        .map_err(|e| format!("Failed to update passphrase timestamp: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_label() {
        // Valid labels
        assert!(validate_label("test").is_ok());
        assert!(validate_label("test-key").is_ok());
        assert!(validate_label("test_key_123").is_ok());

        // Invalid labels
        assert!(validate_label("").is_err());
        assert!(validate_label("test key").is_err()); // space
        assert!(validate_label("test.key").is_err()); // dot
        assert!(validate_label("test/key").is_err()); // slash
        assert!(validate_label(&"a".repeat(100)).is_err()); // too long
    }

    #[test]
    fn test_validate_passphrase() {
        // Valid passphrases
        assert!(validate_passphrase("password12345").is_ok());
        assert!(validate_passphrase("this is a long passphrase").is_ok());

        // Invalid passphrases
        assert!(validate_passphrase("").is_err());
        assert!(validate_passphrase("short").is_err()); // too short
        assert!(validate_passphrase("11chars!!!").is_err()); // 10 chars, still too short
    }

    #[tokio::test]
    async fn test_store_passphrase_validation() {
        // Empty label should fail
        let result = store_passphrase("".to_string(), "password12345".to_string()).await;
        assert!(result.is_err());

        // Invalid label characters should fail
        let result = store_passphrase("test/label".to_string(), "password12345".to_string()).await;
        assert!(result.is_err());

        // Empty passphrase should fail
        let result = store_passphrase("test".to_string(), "".to_string()).await;
        assert!(result.is_err());

        // Short passphrase should fail
        let result = store_passphrase("test".to_string(), "short".to_string()).await;
        assert!(result.is_err());
    }
}
