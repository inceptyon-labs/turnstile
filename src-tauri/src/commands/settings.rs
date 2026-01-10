use crate::AppState;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub smb_mount_path: String,
    /// SMB server URL for auto-connect (e.g., smb://unraid.local/Turnstile)
    pub smb_server_url: String,
    pub http_endpoint: String,
    pub default_mode: String,
    pub concurrent_transfers: u8,
    pub dest_template: String,
    pub encrypt_by_default: bool,
    pub obfuscate_filenames: bool,
    pub hash_algorithm: String,
    /// Full destination hash verification for Move operations (slower but safest)
    /// When false (default), uses fast partial verification (head + tail + size)
    pub verify_moves_fully: bool,
    /// T703/T704: App mode - "dock" or "menu_bar"
    pub app_mode: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            smb_mount_path: "/Volumes/Turnstile".to_string(),
            smb_server_url: "".to_string(),
            http_endpoint: "http://unraid.local:1080/files".to_string(),
            default_mode: "copy".to_string(),
            concurrent_transfers: 2,
            dest_template: "{root}/{device}/{yyyy}/{mm}/{source_relpath}".to_string(),
            encrypt_by_default: false,
            obfuscate_filenames: false,
            hash_algorithm: "xxhash64".to_string(),
            verify_moves_fully: false,
            app_mode: "dock".to_string(),
        }
    }
}

// Settings keys for database storage
const KEY_SMB_MOUNT_PATH: &str = "smb_mount_path";
const KEY_SMB_SERVER_URL: &str = "smb_server_url";
const KEY_HTTP_ENDPOINT: &str = "http_endpoint";
const KEY_DEFAULT_MODE: &str = "default_mode";
const KEY_CONCURRENT_TRANSFERS: &str = "concurrent_transfers";
const KEY_DEST_TEMPLATE: &str = "dest_template";
const KEY_ENCRYPT_BY_DEFAULT: &str = "encrypt_by_default";
const KEY_OBFUSCATE_FILENAMES: &str = "obfuscate_filenames";
const KEY_HASH_ALGORITHM: &str = "hash_algorithm";
const KEY_VERIFY_MOVES_FULLY: &str = "verify_moves_fully";
const KEY_APP_MODE: &str = "app_mode";

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let defaults = AppSettings::default();

    let smb_mount_path = state.db
        .get_setting(KEY_SMB_MOUNT_PATH)
        .map_err(|e| e.to_string())?
        .unwrap_or(defaults.smb_mount_path);

    let smb_server_url = state.db
        .get_setting(KEY_SMB_SERVER_URL)
        .map_err(|e| e.to_string())?
        .unwrap_or(defaults.smb_server_url);

    let http_endpoint = state.db
        .get_setting(KEY_HTTP_ENDPOINT)
        .map_err(|e| e.to_string())?
        .unwrap_or(defaults.http_endpoint);

    let default_mode = state.db
        .get_setting(KEY_DEFAULT_MODE)
        .map_err(|e| e.to_string())?
        .unwrap_or(defaults.default_mode);

    let concurrent_transfers = state.db
        .get_setting(KEY_CONCURRENT_TRANSFERS)
        .map_err(|e| e.to_string())?
        .and_then(|s| s.parse().ok())
        .unwrap_or(defaults.concurrent_transfers);

    let dest_template = state.db
        .get_setting(KEY_DEST_TEMPLATE)
        .map_err(|e| e.to_string())?
        .unwrap_or(defaults.dest_template);

    let encrypt_by_default = state.db
        .get_setting(KEY_ENCRYPT_BY_DEFAULT)
        .map_err(|e| e.to_string())?
        .map(|s| s == "true")
        .unwrap_or(defaults.encrypt_by_default);

    let obfuscate_filenames = state.db
        .get_setting(KEY_OBFUSCATE_FILENAMES)
        .map_err(|e| e.to_string())?
        .map(|s| s == "true")
        .unwrap_or(defaults.obfuscate_filenames);

    let hash_algorithm = state.db
        .get_setting(KEY_HASH_ALGORITHM)
        .map_err(|e| e.to_string())?
        .unwrap_or(defaults.hash_algorithm);

    let verify_moves_fully = state.db
        .get_setting(KEY_VERIFY_MOVES_FULLY)
        .map_err(|e| e.to_string())?
        .map(|s| s == "true")
        .unwrap_or(defaults.verify_moves_fully);

    let app_mode = state.db
        .get_setting(KEY_APP_MODE)
        .map_err(|e| e.to_string())?
        .unwrap_or(defaults.app_mode);

    Ok(AppSettings {
        smb_mount_path,
        smb_server_url,
        http_endpoint,
        default_mode,
        concurrent_transfers,
        dest_template,
        encrypt_by_default,
        obfuscate_filenames,
        hash_algorithm,
        verify_moves_fully,
        app_mode,
    })
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<(), String> {
    tracing::info!("Updating settings");

    // MEDIUM-001: Log security warning if HTTP (non-HTTPS) endpoint is configured
    if !settings.http_endpoint.is_empty() && settings.http_endpoint.starts_with("http://") {
        tracing::warn!(
            "SECURITY WARNING: HTTP endpoint configured without TLS. \
             Data transferred via HTTP fallback will NOT be encrypted in transit. \
             Consider using HTTPS for production use."
        );
        // Log to event system so user can see this warning
        let _ = state.db.log_event(
            "warning",
            "security",
            "HTTP endpoint configured without TLS encryption. Data in transit may be exposed.",
            None,
            None,
        );
    }

    state.db
        .set_setting(KEY_SMB_MOUNT_PATH, &settings.smb_mount_path)
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_SMB_SERVER_URL, &settings.smb_server_url)
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_HTTP_ENDPOINT, &settings.http_endpoint)
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_DEFAULT_MODE, &settings.default_mode)
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_CONCURRENT_TRANSFERS, &settings.concurrent_transfers.to_string())
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_DEST_TEMPLATE, &settings.dest_template)
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_ENCRYPT_BY_DEFAULT, &settings.encrypt_by_default.to_string())
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_OBFUSCATE_FILENAMES, &settings.obfuscate_filenames.to_string())
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_HASH_ALGORITHM, &settings.hash_algorithm)
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_VERIFY_MOVES_FULLY, &settings.verify_moves_fully.to_string())
        .map_err(|e| e.to_string())?;

    state.db
        .set_setting(KEY_APP_MODE, &settings.app_mode)
        .map_err(|e| e.to_string())?;

    Ok(())
}

/// T804: Export settings as JSON string
#[tauri::command]
pub async fn export_settings(state: State<'_, AppState>) -> Result<String, String> {
    let settings = get_settings(state).await?;

    #[derive(Serialize)]
    struct ExportedSettings {
        version: u8,
        settings: AppSettings,
        exported_at: i64,
    }

    let export = ExportedSettings {
        version: 1,
        settings,
        exported_at: chrono::Utc::now().timestamp(),
    };

    serde_json::to_string_pretty(&export).map_err(|e| format!("Failed to serialize settings: {}", e))
}

/// Validate settings values before applying them
/// LOW-004: Prevents malformed settings from causing runtime errors
fn validate_settings(settings: &AppSettings) -> Result<(), String> {
    // Validate SMB mount path is not empty and looks like a path
    if settings.smb_mount_path.is_empty() {
        return Err("SMB mount path cannot be empty".to_string());
    }
    if !settings.smb_mount_path.starts_with('/') {
        return Err("SMB mount path must be an absolute path starting with '/'".to_string());
    }

    // Validate HTTP endpoint format if provided
    if !settings.http_endpoint.is_empty() {
        if !settings.http_endpoint.starts_with("http://")
            && !settings.http_endpoint.starts_with("https://")
        {
            return Err("HTTP endpoint must start with 'http://' or 'https://'".to_string());
        }
    }

    // Validate default mode
    if settings.default_mode != "copy" && settings.default_mode != "move" {
        return Err("Default mode must be 'copy' or 'move'".to_string());
    }

    // Validate concurrent transfers (reasonable range)
    if settings.concurrent_transfers == 0 || settings.concurrent_transfers > 16 {
        return Err("Concurrent transfers must be between 1 and 16".to_string());
    }

    // Validate dest template contains required placeholders
    if !settings.dest_template.contains("{root}") {
        return Err("Destination template must contain {root} placeholder".to_string());
    }

    // Validate hash algorithm
    let valid_algorithms = ["xxhash64", "sha256", "blake3"];
    if !valid_algorithms.contains(&settings.hash_algorithm.as_str()) {
        return Err(format!(
            "Invalid hash algorithm: {}. Must be one of: {}",
            settings.hash_algorithm,
            valid_algorithms.join(", ")
        ));
    }

    // Validate app mode
    if settings.app_mode != "dock" && settings.app_mode != "menu_bar" {
        return Err("App mode must be 'dock' or 'menu_bar'".to_string());
    }

    Ok(())
}

/// T804: Import settings from JSON string
#[tauri::command]
pub async fn import_settings(
    state: State<'_, AppState>,
    json: String,
) -> Result<(), String> {
    #[derive(Deserialize)]
    struct ImportedSettings {
        version: u8,
        settings: AppSettings,
        #[allow(dead_code)]
        exported_at: Option<i64>,
    }

    // Parse and validate
    let imported: ImportedSettings = serde_json::from_str(&json)
        .map_err(|e| format!("Invalid settings file: {}", e))?;

    if imported.version != 1 {
        return Err(format!("Unsupported settings version: {}", imported.version));
    }

    // LOW-004: Validate settings values before applying
    validate_settings(&imported.settings)?;

    // Apply the settings
    update_settings(state, imported.settings).await
}

/// T703: Set app mode (dock or menu_bar)
/// This immediately applies the mode change and persists the preference
#[tauri::command]
pub async fn set_app_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: String,
) -> Result<(), String> {
    // Validate mode
    if mode != "dock" && mode != "menu_bar" {
        return Err(format!("Invalid app mode: {}. Must be 'dock' or 'menu_bar'", mode));
    }

    // Apply the mode change
    crate::tray::set_app_mode(&app, &mode)
        .map_err(|e| format!("Failed to set app mode: {}", e))?;

    // Persist the preference
    state.db
        .set_setting(KEY_APP_MODE, &mode)
        .map_err(|e| format!("Failed to save app mode: {}", e))?;

    tracing::info!("App mode set to: {}", mode);
    Ok(())
}

/// T703: Get current app mode
#[tauri::command]
pub async fn get_app_mode(state: State<'_, AppState>) -> Result<String, String> {
    state.db
        .get_setting(KEY_APP_MODE)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "dock".to_string())
        .or(Ok("dock".to_string()))
}
