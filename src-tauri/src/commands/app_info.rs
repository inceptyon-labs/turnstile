//! Tauri commands for application info and health checks.

use crate::constants;
use serde::Serialize;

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
