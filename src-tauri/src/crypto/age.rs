//! Age encryption and decryption with passphrase mode.
//!
//! # Security
//!
//! - All encryption/decryption uses streaming I/O to avoid loading entire
//!   files into memory. This is critical for large media files.
//! - Atomic write pattern: write to temp file, rename on success
//! - Cleanup on failure: partial files are removed

use crate::constants::CRYPTO_BUFFER_SIZE;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;
use thiserror::Error;

/// Temp file suffix for atomic operations
const TEMP_SUFFIX: &str = ".age_tmp";

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Encryption error: {0}")]
    Encryption(String),
    #[error("Decryption error: {0}")]
    Decryption(String),
    #[error("Invalid passphrase")]
    InvalidPassphrase,
    #[error("Keychain error: {0}")]
    Keychain(String),
}

/// Generate temp path for atomic operations
fn temp_path(dest: &Path) -> std::path::PathBuf {
    let filename = dest
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    dest.with_file_name(format!("{}{}", filename, TEMP_SUFFIX))
}

/// Encrypt a file with Age passphrase mode using streaming I/O.
///
/// This function streams data through the encryptor without loading the
/// entire file into memory, making it safe for large files.
///
/// Uses atomic write pattern: writes to temp file first, then renames on success.
/// On failure, the temp file is cleaned up automatically.
pub fn encrypt_file(
    source: impl AsRef<Path>,
    dest: impl AsRef<Path>,
    passphrase: &str,
) -> Result<(), CryptoError> {
    let source = source.as_ref();
    let dest = dest.as_ref();
    let temp = temp_path(dest);

    // Ensure parent directory exists
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }

    // Perform encryption to temp file
    let result = encrypt_to_file(source, &temp, passphrase);

    // On success, atomic rename; on failure, cleanup
    match result {
        Ok(()) => {
            fs::rename(&temp, dest).map_err(|e| {
                let _ = fs::remove_file(&temp); // Best effort cleanup
                CryptoError::Io(e)
            })
        }
        Err(e) => {
            let _ = fs::remove_file(&temp); // Best effort cleanup
            Err(e)
        }
    }
}

/// Internal: encrypt to a specific file (used by encrypt_file for atomic pattern)
fn encrypt_to_file(source: &Path, dest: &Path, passphrase: &str) -> Result<(), CryptoError> {
    // Open source file with buffered reader
    let input = File::open(source)?;
    let mut reader = BufReader::with_capacity(CRYPTO_BUFFER_SIZE, input);

    // Create output file with buffered writer
    let output = File::create(dest)?;
    let buffered_output = BufWriter::with_capacity(CRYPTO_BUFFER_SIZE, output);

    // Create encryptor
    let encryptor =
        age::Encryptor::with_user_passphrase(age::secrecy::SecretString::from(passphrase.to_owned()));

    // Wrap output with Age encryption
    let mut writer = encryptor
        .wrap_output(buffered_output)
        .map_err(|e| CryptoError::Encryption(e.to_string()))?;

    // Stream data through encryptor
    std::io::copy(&mut reader, &mut writer)?;

    // Finalize encryption and flush all buffers
    let inner = writer
        .finish()
        .map_err(|e| CryptoError::Encryption(e.to_string()))?;

    // Sync to disk before rename
    inner.into_inner().map_err(|e| CryptoError::Io(e.into_error()))?.sync_all()?;

    Ok(())
}

/// Decrypt a file with Age passphrase mode using streaming I/O.
///
/// This function streams data through the decryptor without loading the
/// entire file into memory, making it safe for large files.
///
/// Uses atomic write pattern: writes to temp file first, then renames on success.
/// On failure, the temp file is cleaned up automatically.
pub fn decrypt_file(
    source: impl AsRef<Path>,
    dest: impl AsRef<Path>,
    passphrase: &str,
) -> Result<(), CryptoError> {
    let source = source.as_ref();
    let dest = dest.as_ref();
    let temp = temp_path(dest);

    // Ensure parent directory exists
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }

    // Perform decryption to temp file
    let result = decrypt_to_file(source, &temp, passphrase);

    // On success, atomic rename; on failure, cleanup
    match result {
        Ok(()) => {
            fs::rename(&temp, dest).map_err(|e| {
                let _ = fs::remove_file(&temp); // Best effort cleanup
                CryptoError::Io(e)
            })
        }
        Err(e) => {
            let _ = fs::remove_file(&temp); // Best effort cleanup
            Err(e)
        }
    }
}

/// Internal: decrypt to a specific file (used by decrypt_file for atomic pattern)
fn decrypt_to_file(source: &Path, dest: &Path, passphrase: &str) -> Result<(), CryptoError> {
    // Open encrypted file with buffered reader
    let input = File::open(source)?;
    let buffered_input = BufReader::with_capacity(CRYPTO_BUFFER_SIZE, input);

    // Create decryptor from the input stream
    let decryptor = age::Decryptor::new(buffered_input)
        .map_err(|e| CryptoError::Decryption(e.to_string()))?;
    if !decryptor.is_scrypt() {
        return Err(CryptoError::Decryption(
            "Not passphrase-encrypted".to_string(),
        ));
    }

    // Decrypt with passphrase
    let identity =
        age::scrypt::Identity::new(age::secrecy::SecretString::from(passphrase.to_owned()));
    let mut reader = decryptor
        .decrypt(std::iter::once(&identity as &dyn age::Identity))
        .map_err(|_| CryptoError::InvalidPassphrase)?;

    // Create output file with buffered writer
    let output = File::create(dest)?;
    let mut writer = BufWriter::with_capacity(CRYPTO_BUFFER_SIZE, output);

    // Stream decrypted data to output
    std::io::copy(&mut reader, &mut writer)?;

    // Ensure all data is flushed and synced
    writer.flush()?;
    writer.into_inner().map_err(|e| CryptoError::Io(e.into_error()))?.sync_all()?;

    Ok(())
}

/// macOS Keychain integration for passphrase storage
#[cfg(target_os = "macos")]
pub mod keychain {
    use super::CryptoError;
    use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

    const SERVICE_NAME: &str = "com.turnstile.app";

    /// Store passphrase in Keychain
    pub fn store_passphrase(label: &str, passphrase: &str) -> Result<(), CryptoError> {
        set_generic_password(SERVICE_NAME, label, passphrase.as_bytes())
            .map_err(|e| CryptoError::Keychain(e.to_string()))
    }

    /// Retrieve passphrase from Keychain
    pub fn get_passphrase(label: &str) -> Result<String, CryptoError> {
        let data = get_generic_password(SERVICE_NAME, label)
            .map_err(|e| CryptoError::Keychain(e.to_string()))?;
        String::from_utf8(data)
            .map_err(|e| CryptoError::Keychain(e.to_string()))
    }

    /// Delete passphrase from Keychain
    pub fn delete_passphrase(label: &str) -> Result<(), CryptoError> {
        delete_generic_password(SERVICE_NAME, label)
            .map_err(|e| CryptoError::Keychain(e.to_string()))
    }
}

#[cfg(not(target_os = "macos"))]
pub mod keychain {
    use super::CryptoError;

    pub fn store_passphrase(_label: &str, _passphrase: &str) -> Result<(), CryptoError> {
        Err(CryptoError::Keychain("Keychain not available on this platform".to_string()))
    }

    pub fn get_passphrase(_label: &str) -> Result<String, CryptoError> {
        Err(CryptoError::Keychain("Keychain not available on this platform".to_string()))
    }

    pub fn delete_passphrase(_label: &str) -> Result<(), CryptoError> {
        Err(CryptoError::Keychain("Keychain not available on this platform".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let temp_dir = TempDir::new().unwrap();
        let source = temp_dir.path().join("plaintext.txt");
        let encrypted = temp_dir.path().join("encrypted.age");
        let decrypted = temp_dir.path().join("decrypted.txt");

        let original = b"Hello, this is secret content!";
        std::fs::write(&source, original).unwrap();

        let passphrase = "test-passphrase-123";

        // Encrypt
        encrypt_file(&source, &encrypted, passphrase).unwrap();

        // Verify encrypted file exists and is different from source
        assert!(encrypted.exists());
        let encrypted_content = std::fs::read(&encrypted).unwrap();
        assert_ne!(encrypted_content, original);

        // Decrypt
        decrypt_file(&encrypted, &decrypted, passphrase).unwrap();

        // Verify decrypted content matches original
        let decrypted_content = std::fs::read(&decrypted).unwrap();
        assert_eq!(decrypted_content, original);
    }

    #[test]
    fn test_wrong_passphrase() {
        let temp_dir = TempDir::new().unwrap();
        let source = temp_dir.path().join("plaintext.txt");
        let encrypted = temp_dir.path().join("encrypted.age");
        let decrypted = temp_dir.path().join("decrypted.txt");

        std::fs::write(&source, b"Secret content").unwrap();

        encrypt_file(&source, &encrypted, "correct-password").unwrap();

        let result = decrypt_file(&encrypted, &decrypted, "wrong-password");
        assert!(matches!(result, Err(CryptoError::InvalidPassphrase)));
    }
}
