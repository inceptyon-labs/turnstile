pub mod commands;
pub mod constants;
pub mod core;
pub mod crypto;
pub mod db;
pub mod events;
pub mod finder;
pub mod rate_limit;
pub mod restore;
pub mod transport;
pub mod tray;

use commands::{catalog, duplicates, jobs, settings};
use core::queue::JobQueue;
use db::Database;
use directories::BaseDirs;
use rate_limit::RateLimitConfig;
use std::sync::Arc;

/// Application state shared across commands
pub struct AppState {
    pub db: Database,
    pub queue: Arc<JobQueue>,
    /// Rate limiting for commands
    pub rate_limit: RateLimitConfig,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(tracing::Level::INFO.into()),
        )
        .init();

    // Initialize database
    let base_dirs = BaseDirs::new().expect("Failed to get base directories");
    let app_dir = base_dirs
        .data_local_dir()
        .join("com.turnstile.app");

    std::fs::create_dir_all(&app_dir).expect("Failed to create app directory");

    // Pin the device ID before opening the database: the database key derives from it
    commands::app_info::init_device_id(&app_dir);

    let db_path = app_dir.join(constants::DATABASE_FILENAME);
    let db = Database::open(&db_path).expect("Failed to open database");

    // Log app startup event
    if let Err(e) = db.log_event("info", "system", "Turnstile initialized - temporal gateway active", None, None) {
        tracing::warn!("Failed to log startup event: {}", e);
    }

    // Initialize job queue
    let queue = Arc::new(JobQueue::new());

    // Create app state with rate limiting
    let app_state = AppState {
        db,
        queue,
        rate_limit: RateLimitConfig::new(),
    };

    // Clone db for use in setup closure
    let db_for_setup = Database::open(&db_path).expect("Failed to open database for setup");

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(app_state)
        .setup(move |app| {
            // Initialize system tray
            if let Err(e) = tray::init_tray(app.handle()) {
                tracing::error!("Failed to initialize system tray: {}", e);
            }

            // Apply saved app mode preference
            let app_mode = db_for_setup
                .get_setting("app_mode")
                .unwrap_or(None)
                .unwrap_or_else(|| "dock".to_string());

            if let Err(e) = tray::set_app_mode(app.handle(), &app_mode) {
                tracing::error!("Failed to set app mode: {}", e);
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            jobs::create_job,
            jobs::start_job,
            jobs::pause_job,
            jobs::resume_job,
            jobs::cancel_job,
            jobs::get_job_status,
            jobs::get_all_jobs,
            catalog::search_catalog,
            catalog::restore_files,
            catalog::get_catalog_stats,
            catalog::list_catalog_files,
            catalog::get_catalog_entries_by_dest_paths,
            catalog::delete_catalog_entry,
            catalog::delete_catalog_entries,
            catalog::clear_catalog,
            catalog::sync_catalog,
            duplicates::check_duplicates,
            duplicates::filter_duplicates_action,
            duplicates::is_file_duplicate,
            settings::get_settings,
            settings::update_settings,
            settings::export_settings,
            settings::import_settings,
            settings::set_app_mode,
            settings::get_app_mode,
            commands::crypto::store_passphrase,
            commands::crypto::has_passphrase,
            commands::crypto::delete_passphrase,
            commands::crypto::encrypt_file_with_keychain,
            commands::crypto::decrypt_file_with_keychain,
            commands::crypto::verify_passphrase_exists,
            commands::crypto::get_passphrase_labels,
            commands::crypto::add_passphrase_label,
            commands::crypto::remove_passphrase_label,
            commands::crypto::update_passphrase_description,
            commands::crypto::touch_passphrase_label,
            commands::finder::reveal_in_finder,
            commands::finder::open_file,
            commands::finder::open_with_app,
            commands::finder::get_file_info,
            commands::finder::get_files_info,
            commands::finder::is_path_within,
            commands::finder::format_file_size,
            commands::finder::validate_dropped_paths,
            commands::app_info::get_app_version,
            commands::app_info::health_check,
            commands::app_info::get_system_info,
            commands::events::get_events,
            commands::events::log_event,
            commands::events::clear_old_events,
            commands::storage::get_storage_status,
            commands::storage::mount_smb_share,
            commands::storage::unmount_smb_share,
            commands::storage::list_remote_directory,
            commands::storage::create_remote_directory,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
