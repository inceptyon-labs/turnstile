use super::crypto::EncryptionConfig;
use super::validation::{validate_dest_template, validate_source_paths, validate_uuid};
use crate::commands::app_info::get_device_id;
use crate::core::executor::{execute_job, JobSettings};
use crate::core::hash::HashAlgorithm;
use crate::core::paths::{expand_template, TemplateVars};
use crate::core::queue::{
    BackendPreference as QueueBackendPref, CreateJobRequest as QueueCreateRequest, Job, JobState,
    NewJobItem, TransferMode,
};
use crate::events::EventEmitter;
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::State;
use walkdir::WalkDir;

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateJobRequest {
    pub source_paths: Vec<String>,
    pub dest_template: String,
    pub mode: JobMode,
    pub backend_pref: BackendPreference,
    pub encrypt: bool,
    /// Keychain label for the encryption passphrase
    /// The passphrase is retrieved from Keychain and never exposed to frontend
    pub keychain_label: Option<String>,
    /// Obfuscate filenames with hash-based names
    #[serde(default)]
    pub obfuscate_filenames: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum JobMode {
    Copy,
    Move,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendPreference {
    Auto,
    Smb,
    Http,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Active,
    Paused,
    Complete,
    Failed,
    Canceled,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JobInfo {
    pub job_id: String,
    pub created_at: i64,
    pub mode: JobMode,
    pub backend_pref: BackendPreference,
    pub status: JobStatus,
    pub dest_template: String,
    pub total_files: u64,
    pub completed_files: u64,
    pub total_bytes: u64,
    pub transferred_bytes: u64,
    pub error_message: Option<String>,
}

/// Convert queue Job to frontend JobInfo
fn job_to_info(job: &Job) -> JobInfo {
    JobInfo {
        job_id: job.job_id.clone(),
        created_at: job.created_at,
        mode: match job.mode {
            TransferMode::Copy => JobMode::Copy,
            TransferMode::Move => JobMode::Move,
        },
        backend_pref: match job.backend_pref {
            QueueBackendPref::Auto => BackendPreference::Auto,
            QueueBackendPref::Smb => BackendPreference::Smb,
            QueueBackendPref::Http => BackendPreference::Http,
        },
        status: match job.state {
            JobState::Queued => JobStatus::Queued,
            JobState::Active => JobStatus::Active,
            JobState::Paused => JobStatus::Paused,
            JobState::Complete => JobStatus::Complete,
            JobState::Failed => JobStatus::Failed,
            JobState::Canceled => JobStatus::Canceled,
        },
        dest_template: job.dest_template.clone(),
        total_files: job.items.len() as u64,
        completed_files: job.completed_items() as u64,
        total_bytes: job.total_bytes(),
        transferred_bytes: job.transferred_bytes(),
        error_message: job.error_message.clone(),
    }
}

/// Helper to expand directories into file items
fn expand_source_paths(
    paths: &[String],
    dest_template: &str,
    smb_mount_path: &str,
    device_id: &str,
) -> Result<Vec<NewJobItem>, String> {
    let mut items = Vec::new();

    for path_str in paths {
        let path = Path::new(path_str);
        if !path.exists() {
            return Err(format!("Path not found: {}", path_str));
        }

        if path.is_file() {
            items.push(NewJobItem {
                source_path: path_str.clone(),
                dest_path: None,
            });
        } else if path.is_dir() {
            // Recursive walk
            let parent_dir = path.parent().unwrap_or_else(|| Path::new("/"));

            for entry in WalkDir::new(path).into_iter().filter_map(|e| e.ok()) {
                if entry.file_type().is_file() {
                    let entry_path = entry.path();
                    let entry_path_str = entry_path.to_string_lossy().to_string();

                    // Calculate relative path from parent of the dropped dir
                    let rel_path = entry_path
                        .strip_prefix(parent_dir)
                        .map_err(|e| format!("Failed to strip prefix: {}", e))?;

                    let rel_path_str = rel_path.to_string_lossy().to_string();

                    // Expand template
                    let vars = TemplateVars::new(
                        smb_mount_path,
                        device_id,
                        &rel_path_str,
                    );

                    let dest_path = expand_template(dest_template, &vars);

                    items.push(NewJobItem {
                        source_path: entry_path_str,
                        dest_path: Some(dest_path),
                    });
                }
            }
        }
    }

    Ok(items)
}

#[tauri::command]
pub async fn create_job(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    request: CreateJobRequest,
) -> Result<JobInfo, String> {
    // Validate all inputs before processing
    validate_source_paths(&request.source_paths).map_err(|e| e.to_string())?;
    validate_dest_template(&request.dest_template).map_err(|e| e.to_string())?;

    // Pre-flight check: Verify at least one storage backend is available
    let smb_mount_path = state
        .db
        .get_setting("smb_mount_path")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "/Volumes/Turnstile".to_string());

    let http_endpoint = state
        .db
        .get_setting("http_endpoint")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "".to_string());

    let smb_available = std::path::Path::new(&smb_mount_path).exists();
    let http_available = !http_endpoint.is_empty();

    if !smb_available && !http_available {
        return Err(format!(
            "No storage backend available. Please mount the SMB share at {} or configure an HTTP endpoint.",
            smb_mount_path
        ));
    }

    if !smb_available {
        tracing::info!("SMB mount not available at {}, will use HTTP fallback", smb_mount_path);
    }

    // Expand directories into file items
    let device_id = get_device_id();
    let expanded_items = expand_source_paths(
        &request.source_paths,
        &request.dest_template,
        &smb_mount_path,
        &device_id,
    )?;

    if expanded_items.is_empty() {
        return Err("No files found to transfer".to_string());
    }

    // Convert command types to queue types
    let queue_request = QueueCreateRequest {
        items: expanded_items,
        dest_template: request.dest_template,
        mode: match request.mode {
            JobMode::Copy => TransferMode::Copy,
            JobMode::Move => TransferMode::Move,
        },
        backend_pref: match request.backend_pref {
            BackendPreference::Auto => QueueBackendPref::Auto,
            BackendPreference::Smb => QueueBackendPref::Smb,
            BackendPreference::Http => QueueBackendPref::Http,
        },
        encrypt: request.encrypt,
        obfuscate_filenames: request.obfuscate_filenames,
    };

    // Create job in queue
    let job = state
        .queue
        .create_job(queue_request)
        .await
        .map_err(|e| e.to_string())?;

    // Persist to database
    state
        .db
        .save_job(&job)
        .map_err(|e| format!("Failed to save job: {}", e))?;

    let job_id = job.job_id.clone();
    tracing::info!("Created job: {}", job_id);

    // Auto-start the job
    state
        .queue
        .start_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;

    // Get updated job with Active state
    let job = state
        .queue
        .get_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;

    // Persist started state
    state
        .db
        .save_job(&job)
        .map_err(|e| format!("Failed to save job: {}", e))?;

    // Get settings
    let smb_mount_path = state
        .db
        .get_setting("smb_mount_path")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "/Volumes/Turnstile".to_string());

    let http_endpoint = state
        .db
        .get_setting("http_endpoint")
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| "http://unraid.local:1080/files".to_string());

    // Get hash algorithm setting (xxhash64 is fastest for integrity checks)
    let hash_algorithm = state
        .db
        .get_setting("hash_algorithm")
        .map_err(|e| e.to_string())?
        .map(|s| match s.as_str() {
            "sha256" => HashAlgorithm::Sha256,
            "blake3" => HashAlgorithm::Blake3,
            _ => HashAlgorithm::XxHash64, // Default to xxHash64 for speed (10+ GB/s)
        })
        .unwrap_or(HashAlgorithm::XxHash64);

    tracing::info!(algorithm = ?hash_algorithm, "Using hash algorithm");

    // Get verify_moves_fully setting (full hash verification for Move operations)
    let verify_moves_fully = state
        .db
        .get_setting("verify_moves_fully")
        .map_err(|e| e.to_string())?
        .map(|s| s == "true")
        .unwrap_or(false);

    tracing::info!(verify_moves_fully, "Move verification mode");

    // Retrieve passphrase from Keychain if encryption is enabled
    // The passphrase never leaves the Rust backend
    let passphrase = if request.encrypt {
        let keychain_label = request.keychain_label.as_ref()
            .ok_or_else(|| "Encryption enabled but no keychain label provided".to_string())?;

        // Validate the label format
        let encryption_config = EncryptionConfig {
            enabled: true,
            keychain_label: keychain_label.clone(),
        };
        encryption_config.validate()?;

        // Retrieve passphrase from Keychain (stays in Rust)
        Some(encryption_config.get_passphrase()
            .map_err(|e| format!("Failed to retrieve passphrase from Keychain: {}", e))?)
    } else {
        None
    };

    // Spawn executor task
    let queue = state.queue.clone();
    let db = state.db.clone();
    let emitter = EventEmitter::new(Some(app));
    let job_clone = job.clone();
    let settings = JobSettings { smb_mount_path, http_endpoint, passphrase, hash_algorithm, verify_moves_fully };

    tracing::info!(job_id = %job_id, "Spawning executor task...");
    tokio::spawn(async move {
        tracing::info!(job_id = %job_clone.job_id, "Executor task started");
        execute_job(job_clone, queue, db, emitter, settings).await;
        tracing::info!("Executor task finished");
    });

    // Log job creation event
    let file_count = job.items.len();
    let total_bytes = job.total_bytes();
    let mode_str = match job.mode {
        TransferMode::Copy => "copy",
        TransferMode::Move => "move",
    };
    let _ = state.db.log_event(
        "info",
        "job",
        &format!(
            "Inversion initiated: {} files ({} bytes) in {} mode",
            file_count, total_bytes, mode_str
        ),
        Some(&job_id),
        None,
    );

    tracing::info!("Started job execution: {}", job_id);
    Ok(job_to_info(&job))
}

#[tauri::command]
pub async fn start_job(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    // Validate job_id is a valid UUID
    let _uuid = validate_uuid(&job_id, "job_id").map_err(|e| e.to_string())?;

    // Start job in queue
    state
        .queue
        .start_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;

    // Persist state change
    let job = state
        .queue
        .get_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;
    state
        .db
        .save_job(&job)
        .map_err(|e| format!("Failed to save job: {}", e))?;

    tracing::info!("Started job: {}", job_id);
    Ok(())
}

#[tauri::command]
pub async fn pause_job(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    // Validate job_id is a valid UUID
    let _uuid = validate_uuid(&job_id, "job_id").map_err(|e| e.to_string())?;

    // Pause job in queue
    state
        .queue
        .pause_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;

    // Persist state change
    let job = state
        .queue
        .get_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;
    state
        .db
        .save_job(&job)
        .map_err(|e| format!("Failed to save job: {}", e))?;

    tracing::info!("Paused job: {}", job_id);
    Ok(())
}

#[tauri::command]
pub async fn resume_job(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    // Validate job_id is a valid UUID
    let _uuid = validate_uuid(&job_id, "job_id").map_err(|e| e.to_string())?;

    // Resume job in queue
    state
        .queue
        .resume_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;

    // Persist state change
    let job = state
        .queue
        .get_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;
    state
        .db
        .save_job(&job)
        .map_err(|e| format!("Failed to save job: {}", e))?;

    tracing::info!("Resumed job: {}", job_id);
    Ok(())
}

#[tauri::command]
pub async fn cancel_job(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    // Validate job_id is a valid UUID
    let _uuid = validate_uuid(&job_id, "job_id").map_err(|e| e.to_string())?;

    // Cancel job in queue
    state
        .queue
        .cancel_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;

    // Persist state change
    let job = state
        .queue
        .get_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;
    state
        .db
        .save_job(&job)
        .map_err(|e| format!("Failed to save job: {}", e))?;

    tracing::info!("Canceled job: {}", job_id);
    Ok(())
}

#[tauri::command]
pub async fn get_job_status(state: State<'_, AppState>, job_id: String) -> Result<JobInfo, String> {
    // Validate job_id is a valid UUID
    let _uuid = validate_uuid(&job_id, "job_id").map_err(|e| e.to_string())?;

    // Get job from queue
    let job = state
        .queue
        .get_job(&job_id)
        .await
        .map_err(|e| e.to_string())?;

    Ok(job_to_info(&job))
}

#[tauri::command]
pub async fn get_all_jobs(state: State<'_, AppState>) -> Result<Vec<JobInfo>, String> {
    let jobs = state.queue.get_all_jobs().await;
    Ok(jobs.iter().map(job_to_info).collect())
}
