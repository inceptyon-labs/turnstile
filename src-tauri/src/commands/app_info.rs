//! Tauri commands for application info and health checks.

use crate::constants;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::OnceLock;

/// This install's device ID, fixed for the life of the install
static DEVICE_ID: OnceLock<String> = OnceLock::new();

/// File beside the database that pins the device ID
const DEVICE_ID_FILE: &str = "device_id";

/// Load this install's device ID from `app_dir`, creating it on first run.
///
/// The ID keys the database (`db::derive_db_key`) and fills the `{device}` path
/// template, so it must not change once an install has data. It is derived once,
/// written to `device_id` beside the database, and read back on every later launch,
/// so a hostname change can no longer lock the database.
///
/// Call this before opening the database.
pub fn init_device_id(app_dir: &Path) -> String {
    DEVICE_ID.get_or_init(|| load_or_create_device_id(app_dir)).clone()
}

fn load_or_create_device_id(app_dir: &Path) -> String {
    let file = app_dir.join(DEVICE_ID_FILE);
    if let Ok(stored) = std::fs::read_to_string(&file) {
        let stored = stored.trim();
        if is_device_id(stored) {
            return stored.to_string();
        }
    }

    // Databases created before the ID was pinned are keyed by the hostname:
    // the old IOPlatformUUID parse never matched, so the hostname fallback
    // always ran. Keep that ID for them; new installs use the hardware UUID.
    let raw = if app_dir.join(constants::DATABASE_FILENAME).exists() {
        hostname_fallback()
    } else {
        get_raw_device_id()
    };
    let id = hash_device_id(&raw);
    if let Err(e) = std::fs::write(&file, &id) {
        tracing::warn!("Failed to save device ID to {}: {}", file.display(), e);
    }
    id
}

/// Get this install's device identifier.
///
/// Returns the ID loaded by `init_device_id`. Before that runs (unit tests), it
/// derives one from the hardware UUID without saving it.
///
/// Returns a 16-character hex string (64-bit identifier).
pub fn get_device_id() -> String {
    DEVICE_ID
        .get_or_init(|| hash_device_id(&get_raw_device_id()))
        .clone()
}

/// Hash a raw identifier into a device ID: SHA-256 with a salt, truncated for privacy.
fn hash_device_id(raw_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_id.as_bytes());
    hasher.update(b"turnstile_device_salt");
    let hash = hasher.finalize();

    // First 16 hex chars (8 bytes = 64 bits)
    hex::encode(&hash[..8])
}

fn is_device_id(s: &str) -> bool {
    s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Get raw device identifier from the OS: the hardware UUID on macOS, the hostname elsewhere
fn get_raw_device_id() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("ioreg")
            .args(["-rd1", "-c", "IOPlatformExpertDevice"])
            .output()
        {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(uuid) = parse_platform_uuid(&stdout) {
                return uuid;
            }
        }

        hostname_fallback()
    }

    #[cfg(not(target_os = "macos"))]
    {
        hostname_fallback()
    }
}

/// Extract the value from ioreg's `"IOPlatformUUID" = "XXXXXXXX-...."` line
fn parse_platform_uuid(ioreg_output: &str) -> Option<String> {
    let line = ioreg_output
        .lines()
        .find(|line| line.contains("\"IOPlatformUUID\""))?;
    // Fields split on quotes: indent, key, " = ", value
    let uuid = line.split('"').nth(3)?;
    (uuid.len() == 36 && uuid.contains('-')).then(|| uuid.to_string())
}

/// Fallback: use hostname as device identifier
fn hostname_fallback() -> String {
    // Try to get hostname via command
    if let Ok(output) = std::process::Command::new("hostname").output() {
        let hostname = String::from_utf8_lossy(&output.stdout);
        let hostname = hostname.trim();
        if !hostname.is_empty() {
            return hostname.to_string();
        }
    }
    "unknown_device".to_string()
}

/// Application version information
#[derive(Debug, Serialize)]
pub struct AppVersion {
    pub name: String,
    pub version: String,
    pub rust_version: Option<String>,
    pub target: String,
}

/// Get application version information
#[tauri::command]
pub fn get_app_version() -> AppVersion {
    AppVersion {
        name: constants::APP_NAME.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        rust_version: option_env!("CARGO_PKG_RUST_VERSION").map(String::from),
        target: std::env::consts::OS.to_string(),
    }
}

/// Health check result
#[derive(Debug, Serialize)]
pub struct HealthCheck {
    pub healthy: bool,
    pub database: HealthStatus,
    pub keychain: HealthStatus,
    pub disk_space: HealthStatus,
    pub message: String,
}

/// Individual health status
#[derive(Debug, Serialize)]
pub struct HealthStatus {
    pub ok: bool,
    pub message: String,
}

/// Perform application health check
#[tauri::command]
pub async fn health_check(
    state: tauri::State<'_, crate::AppState>,
) -> Result<HealthCheck, String> {
    let mut healthy = true;
    let mut messages = Vec::new();

    // Check database
    let database = match state.db.health_check() {
        Ok(()) => HealthStatus {
            ok: true,
            message: "Database accessible".to_string(),
        },
        Err(e) => {
            healthy = false;
            messages.push(format!("Database: {}", e));
            HealthStatus {
                ok: false,
                message: e.to_string(),
            }
        }
    };

    // Check keychain availability
    let keychain = check_keychain_health();
    if !keychain.ok {
        healthy = false;
        messages.push(format!("Keychain: {}", keychain.message));
    }

    // Check disk space (basic check)
    let disk_space = check_disk_space();
    if !disk_space.ok {
        healthy = false;
        messages.push(format!("Disk: {}", disk_space.message));
    }

    let message = if healthy {
        "All systems operational".to_string()
    } else {
        messages.join("; ")
    };

    Ok(HealthCheck {
        healthy,
        database,
        keychain,
        disk_space,
        message,
    })
}

/// Check keychain availability
fn check_keychain_health() -> HealthStatus {
    #[cfg(target_os = "macos")]
    {
        // Try a simple keychain operation
        use crate::crypto::age::keychain;
        match keychain::get_passphrase("__health_check_nonexistent__") {
            Ok(_) => HealthStatus {
                ok: true,
                message: "Keychain accessible".to_string(),
            },
            Err(crate::crypto::age::CryptoError::Keychain(msg)) => {
                // "not found" is expected and means keychain is working
                if msg.contains("not found") || msg.contains("specified item could not be found") {
                    HealthStatus {
                        ok: true,
                        message: "Keychain accessible".to_string(),
                    }
                } else {
                    HealthStatus {
                        ok: false,
                        message: msg,
                    }
                }
            }
            Err(e) => HealthStatus {
                ok: false,
                message: e.to_string(),
            },
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        HealthStatus {
            ok: false,
            message: "Keychain not available on this platform".to_string(),
        }
    }
}

/// Check available disk space
fn check_disk_space() -> HealthStatus {
    use directories::BaseDirs;

    // Basic check using home directory
    match BaseDirs::new() {
        Some(base_dirs) => {
            let home = base_dirs.home_dir();
            // On Unix, we could use statvfs, but for simplicity just check path exists
            if home.exists() {
                HealthStatus {
                    ok: true,
                    message: "Disk accessible".to_string(),
                }
            } else {
                HealthStatus {
                    ok: false,
                    message: "Home directory not accessible".to_string(),
                }
            }
        }
        None => HealthStatus {
            ok: false,
            message: "Could not determine home directory".to_string(),
        },
    }
}

/// Get system information for diagnostics
#[derive(Debug, Serialize)]
pub struct SystemInfo {
    pub os: String,
    pub arch: String,
    pub app_data_dir: Option<String>,
}

/// Get system information
#[tauri::command]
pub fn get_system_info() -> SystemInfo {
    use directories::BaseDirs;

    let app_data_dir = BaseDirs::new()
        .map(|bd| bd.data_local_dir().join(constants::APP_IDENTIFIER))
        .map(|p| p.display().to_string());

    SystemInfo {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        app_data_dir,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_platform_uuid() {
        let out = "+-o Mac  <class IOPlatformExpertDevice>\n    \"IOPlatformSerialNumber\" = \"X\"\n    \"IOPlatformUUID\" = \"12345678-ABCD-4EF0-9876-0123456789AB\"\n";
        assert_eq!(
            parse_platform_uuid(out).as_deref(),
            Some("12345678-ABCD-4EF0-9876-0123456789AB")
        );
        assert_eq!(parse_platform_uuid("no uuid here"), None);
    }

    #[test]
    fn test_device_id_is_pinned_once_created() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(DEVICE_ID_FILE), "0123456789abcdef\n").unwrap();
        assert_eq!(load_or_create_device_id(dir.path()), "0123456789abcdef");

        // An existing database without a pinned ID keeps the hostname-derived ID it was keyed with
        let legacy = tempfile::tempdir().unwrap();
        std::fs::write(legacy.path().join(constants::DATABASE_FILENAME), b"").unwrap();
        let id = load_or_create_device_id(legacy.path());
        assert_eq!(id, hash_device_id(&hostname_fallback()));
        assert_eq!(std::fs::read_to_string(legacy.path().join(DEVICE_ID_FILE)).unwrap(), id);
    }

    #[test]
    fn test_get_app_version() {
        let version = get_app_version();
        assert!(!version.name.is_empty());
        assert!(!version.version.is_empty());
    }

    #[test]
    fn test_get_system_info() {
        let info = get_system_info();
        assert!(!info.os.is_empty());
        assert!(!info.arch.is_empty());
    }

    #[test]
    fn test_check_disk_space() {
        let status = check_disk_space();
        // Should pass on any normal system
        assert!(status.ok);
    }
}
