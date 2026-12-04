//! Job executor for processing transfer jobs.
//!
//! Uses the TransferOrchestrator to handle:
//! - SMB/HTTP backend selection with automatic fallback
//! - Move mode (delete source after verified copy)
//! - Checksum verification
//!
//! The executor also:
//! - Checks for pause/cancel between items
//! - Uses semaphore for concurrency control
//! - Persists state to SQLite on every transition
//! - Adds files to catalog after transfer

use crate::commands::app_info::get_device_id;
use crate::core::hash::{hash_file_full_and_partial, HashAlgorithm, PartialHashResult};
use crate::core::paths::{expand_and_validate_template, expand_template, TemplateVars};
use crate::core::queue::{Job, JobItemState, JobQueue, JobState};
use crate::db::Database;
use crate::events::{AppEvent, EventEmitter};
use crate::db::queries::NewCatalogEntry;
use crate::transport::orchestrator::{OrchestratorError, TransferBackend, TransferOrchestrator, TransferRequest};
use crate::transport::selector::BackendConfig;
use crate::transport::TransferHooks;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

/// Settings read when the job starts
pub struct JobSettings {
    pub smb_mount_path: String,
    pub http_endpoint: String,
    /// Encryption passphrase from the Keychain; required if the job encrypts
    pub passphrase: Option<String>,
    /// Algorithm for checksums (xxHash64, SHA-256 or BLAKE3)
    pub hash_algorithm: HashAlgorithm,
    /// Full hash verification for Move operations (slower but safest)
    pub verify_moves_fully: bool,
}

/// Execute a job by processing all its items
///
/// Acquires a concurrency slot from the queue's semaphore before processing.
/// This ensures we don't exceed the configured max_concurrent limit.
///
/// # Verification Strategy
/// - **Copy mode**: Partial verification (head + tail + size) - source still exists as backup
/// - **Move mode**: Partial verification by default, full if verify_moves_fully is true
///
/// Partial verification reads only 64MB (32MB head + 32MB tail) instead of the full file,
/// making it ~1000x faster for 100GB+ files over SMB.
pub async fn execute_job(
    job: Job,
    queue: Arc<JobQueue>,
    db: Database,
    emitter: EventEmitter,
    settings: JobSettings,
) {
    let JobSettings { smb_mount_path, http_endpoint, passphrase, hash_algorithm, verify_moves_fully } = settings;
    let job_id = job.job_id.clone();
    tracing::info!(job_id = %job_id, "execute_job entered");

    // Get the cancellation token for this job
    tracing::debug!(job_id = %job_id, "Getting cancellation token");
    let cancellation_token = queue.get_cancellation_token(&job_id).await;

    // Acquire a concurrency slot - this blocks if all slots are in use
    tracing::info!(job_id = %job_id, available_slots = queue.available_slots(), "Acquiring concurrency slot...");
    let _permit = match queue.acquire_slot().await {
        Ok(permit) => permit,
        Err(e) => {
            tracing::error!(job_id = %job_id, error = %e, "Failed to acquire concurrency slot");
            let _ = queue.fail_job(&job_id, "Failed to acquire concurrency slot").await;
            persist_job_state(&queue, &db, &job_id).await;
            emitter.emit(AppEvent::JobError {
                job_id: job_id.clone(),
                item_id: None,
                error: format!("Failed to acquire concurrency slot: {}", e),
            });
            return;
        }
    };

    tracing::info!(job_id = %job_id, items = job.items.len(), "Starting job execution (slot acquired)");

    // Handle empty job
    if job.items.is_empty() {
        tracing::warn!(job_id = %job_id, "Job has no items, marking complete");
        let _ = queue.complete_job(&job_id).await;
        persist_job_state(&queue, &db, &job_id).await;
        emitter.emit(AppEvent::JobStateChange {
            job_id: job_id.clone(),
            old_status: "active".to_string(),
            new_status: "complete".to_string(),
        });
        return;
    }

    // Create backend config
    let config = BackendConfig {
        smb_mount_path: smb_mount_path.clone(),
        tus_endpoint: http_endpoint.clone(),
        prefer_smb: true,
    };

    tracing::info!(
        job_id = %job_id,
        smb_mount_path = %smb_mount_path,
        http_endpoint = %http_endpoint,
        prefer_smb = true,
        "Created backend config for job"
    );

    // Create orchestrator with job's mode, optional encryption passphrase, obfuscation, and hash algorithm
    let orchestrator = if job.encrypt && passphrase.is_some() {
        TransferOrchestrator::with_encryption_and_obfuscation(
            config,
            job.mode,
            get_device_id(),
            passphrase.clone().unwrap(),
            job.obfuscate_filenames,
            hash_algorithm,
            verify_moves_fully,
        )
    } else {
        let mut orch = TransferOrchestrator::new(
            config,
            job.mode,
            get_device_id(),
            hash_algorithm,
            verify_moves_fully,
        );
        orch.set_obfuscate_filenames(job.obfuscate_filenames);
        orch
    };

    let mut all_success = true;
    let mut any_processed = false;
    let total_items = job.items.len();

    for (idx, item) in job.items.iter().enumerate() {
        // Check for cancellation/pause BEFORE processing each item
        let current_state = {
            let jobs = queue.jobs.lock().await;
            jobs.get(&job_id).map(|j| j.state)
        };

        match current_state {
            Some(JobState::Canceled) => {
                tracing::info!(job_id = %job_id, "Job was canceled, stopping execution");
                emitter.emit(AppEvent::JobStateChange {
                    job_id: job_id.clone(),
                    old_status: "active".to_string(),
                    new_status: "canceled".to_string(),
                });
                return;
            }
            Some(JobState::Paused) => {
                tracing::info!(job_id = %job_id, "Job was paused, stopping execution");
                // Don't change state - it's already paused
                // Execution will resume when start_job is called again
                return;
            }
            None => {
                tracing::error!(job_id = %job_id, "Job not found in queue");
                return;
            }
            _ => {} // Continue processing
        }

        let item_id = item.item_id.clone();
        tracing::info!(
            job_id = %job_id,
            item_id = %item_id,
            item = idx + 1,
            total = total_items,
            source = %item.source_path,
            "Processing item"
        );

        // Update item state to Copying
        if let Err(e) = queue
            .update_item_state(&job_id, &item_id, JobItemState::Copying)
            .await
        {
            tracing::error!(job_id = %job_id, item_id = %item_id, error = %e, "Failed to update item state");
        }
        persist_job_state(&queue, &db, &job_id).await;
        emitter.emit(AppEvent::JobItemStateChange {
            job_id: job_id.clone(),
            item_id: item_id.clone(),
            old_state: "pending".to_string(),
            new_state: "copying".to_string(),
        });

        let source_path = PathBuf::from(&item.source_path);

        // Get file metadata
        let file_size = match std::fs::metadata(&source_path) {
            Ok(meta) => meta.len(),
            Err(e) => {
                tracing::error!(
                    job_id = %job_id,
                    item_id = %item_id,
                    source = %item.source_path,
                    error = %e,
                    "Failed to get file metadata"
                );
                mark_item_failed(&queue, &db, &emitter, &job_id, &item_id, &format!("Failed to read file: {}", e)).await;
                all_success = false;
                continue;
            }
        };

        // Update item size in queue
        update_item_size(&queue, &job_id, &item_id, file_size).await;
        persist_job_state(&queue, &db, &job_id).await;

        // Hash source file locally (fast - local SSD reads at 2+ GB/s)
        // Compute both full hash (for catalog) and partial hash (for verification)
        tracing::info!(job_id = %job_id, item_id = %item_id, algorithm = ?hash_algorithm, size_bytes = file_size, "Hashing source file locally");

        let (hash_result, partial_hash) = match hash_source_async(&source_path, hash_algorithm).await {
            Ok((full, partial)) => (full, partial),
            Err(e) => {
                tracing::error!(
                    job_id = %job_id,
                    item_id = %item_id,
                    error = %e,
                    "Failed to hash source file"
                );
                mark_item_failed(&queue, &db, &emitter, &job_id, &item_id, &format!("Failed to hash file: {}", e)).await;
                all_success = false;
                continue;
            }
        };

        tracing::info!(
            job_id = %job_id,
            item_id = %item_id,
            full_hash = %hash_result,
            head_hash = %partial_hash.head_hash,
            tail_hash = %partial_hash.tail_hash,
            "Source hashes computed"
        );

        // Check for duplicates
        if let Ok(Some(existing)) = db.find_duplicate(&item.source_path, &hash_result) {
            tracing::info!(
                job_id = %job_id,
                item_id = %item_id,
                existing_dest = %existing.dest_path,
                "File is a duplicate, skipping"
            );
            // Mark as complete but with a note that it was skipped
            let _ = queue
                .update_item_state(&job_id, &item_id, JobItemState::Complete)
                .await;
            persist_job_state(&queue, &db, &job_id).await;
            emitter.emit(AppEvent::JobItemStateChange {
                job_id: job_id.clone(),
                item_id: item_id.clone(),
                old_state: "copying".to_string(),
                new_state: "complete".to_string(),
            });
            any_processed = true;
            continue;
        }

        // Resolve destination path
        let dest_path = if !item.dest_path.is_empty() {
            PathBuf::from(&item.dest_path)
        } else {
            let source_filename = source_path
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| "unknown".to_string());

            let vars = TemplateVars::new(
                &smb_mount_path,
                &get_device_id(),
                &source_filename,
            );

            // Check if SMB mount is available for strict validation
            // IMPORTANT: Use spawn_blocking for SMB filesystem ops to avoid blocking async runtime
            tracing::info!(job_id = %job_id, item_id = %item_id, "Checking SMB mount availability");
            let smb_mount_check = smb_mount_path.clone();
            let smb_available = tokio::task::spawn_blocking(move || {
                std::path::Path::new(&smb_mount_check).exists()
            })
            .await
            .unwrap_or(false);
            tracing::info!(job_id = %job_id, item_id = %item_id, smb_available, "SMB mount check complete");

            if smb_available {
                // SMB mount exists - use strict validation (in blocking task)
                tracing::info!(job_id = %job_id, item_id = %item_id, "Expanding destination template with validation");
                let template = job.dest_template.clone();
                let vars_clone = vars.clone();
                let expand_result = tokio::task::spawn_blocking(move || {
                    expand_and_validate_template(&template, &vars_clone)
                })
                .await
                .map_err(|e| format!("Task panicked: {}", e));

                match expand_result {
                    Ok(Ok(path)) => {
                        tracing::info!(job_id = %job_id, item_id = %item_id, dest = %path.display(), "Destination path resolved");
                        path
                    }
                    Ok(Err(e)) => {
                        tracing::error!(
                            job_id = %job_id,
                            item_id = %item_id,
                            error = %e,
                            "Failed to resolve destination path"
                        );
                        mark_item_failed(&queue, &db, &emitter, &job_id, &item_id, &format!("Invalid destination path: {}", e)).await;
                        all_success = false;
                        continue;
                    }
                    Err(e) => {
                        tracing::error!(
                            job_id = %job_id,
                            item_id = %item_id,
                            error = %e,
                            "Template expansion task failed"
                        );
                        mark_item_failed(&queue, &db, &emitter, &job_id, &item_id, &format!("Template expansion failed: {}", e)).await;
                        all_success = false;
                        continue;
                    }
                }
            } else {
                // SMB mount not available - expand template for HTTP transfer
                // HTTP/tus handles the actual file storage on the server side
                tracing::info!(
                    job_id = %job_id,
                    item_id = %item_id,
                    "SMB mount not available, will use HTTP fallback"
                );
                PathBuf::from(expand_template(&job.dest_template, &vars))
            }
        };

        // Update dest_path and checksum in queue
        update_item_dest(&queue, &job_id, &item_id, &dest_path, &hash_result).await;
        persist_job_state(&queue, &db, &job_id).await;

        tracing::info!(
            job_id = %job_id,
            item_id = %item_id,
            dest = %dest_path.display(),
            checksum = %hash_result,
            size = file_size,
            "Transferring file"
        );

        // Set up progress reporting
        let (progress_tx, mut progress_rx) = mpsc::channel::<u64>(100);
        let emitter_clone = emitter.clone();
        let job_id_clone = job_id.clone();
        let item_id_clone = item_id.clone();
        let source_path_str = item.source_path.clone();
        let dest_path_str = dest_path.display().to_string();
        let dest_path_clone = dest_path_str.clone();
        let queue_clone = queue.clone();

        // Spawn progress reporter
        let progress_handle = tokio::spawn(async move {
            while let Some(bytes) = progress_rx.recv().await {
                emitter_clone.emit_progress(&job_id_clone, &item_id_clone, &source_path_str, &dest_path_clone, bytes, file_size);
                let _ = queue_clone
                    .update_item_progress(&job_id_clone, &item_id_clone, bytes)
                    .await;
            }
        });

        // Set up finalize callback for SMB close phase
        // This is called just before the potentially slow close() operation
        let emitter_finalize = emitter.clone();
        let job_id_finalize = job_id.clone();
        let item_id_finalize = item_id.clone();
        let finalize_callback = move |file_size: u64, estimated_duration_ms: u64| {
            tracing::info!(
                job_id = %job_id_finalize,
                item_id = %item_id_finalize,
                file_size,
                estimated_duration_ms,
                "Entering finalize phase (SMB close flush)"
            );
            // Update state to Finalizing
            // Note: This runs in a blocking context, so we can't use async here
            // The state update will happen via the emitted event
            emitter_finalize.emit(AppEvent::JobItemFinalizing {
                job_id: job_id_finalize.clone(),
                item_id: item_id_finalize.clone(),
                estimated_duration_ms,
                file_size,
            });
            emitter_finalize.emit(AppEvent::JobItemStateChange {
                job_id: job_id_finalize.clone(),
                item_id: item_id_finalize.clone(),
                old_state: "copying".to_string(),
                new_state: "finalizing".to_string(),
            });
        };

        // Transfer file using orchestrator (handles SMB/HTTP fallback and move mode)
        // Pass partial_hash for post-transfer verification
        let transfer_result = orchestrator
            .transfer_file(
                TransferRequest {
                    source: &source_path,
                    dest: &dest_path,
                    checksum: &hash_result,
                    file_size,
                    is_encrypted: item.is_encrypted,
                    source_partial_hash: Some(&partial_hash),
                },
                TransferHooks {
                    on_progress: Some(move |bytes: u64| {
                        let _ = progress_tx.try_send(bytes);
                    }),
                    on_finalize: Some(finalize_callback),
                    cancel: Some(cancellation_token.clone()),
                },
            )
            .await;

        // Wait for progress reporter to finish
        let _ = progress_handle.await;

        match transfer_result {
            Ok((result, verified)) => {
                // Check for cancellation AFTER transfer completes (before marking complete)
                let current_state = {
                    let jobs = queue.jobs.lock().await;
                    jobs.get(&job_id).map(|j| j.state)
                };

                if matches!(current_state, Some(JobState::Canceled)) {
                    tracing::info!(job_id = %job_id, item_id = %item_id, "Job was canceled during transfer, stopping");
                    emitter.emit(AppEvent::JobStateChange {
                        job_id: job_id.clone(),
                        old_status: "active".to_string(),
                        new_status: "canceled".to_string(),
                    });
                    return;
                }

                // Use the source checksum from verified transfer
                let final_checksum = verified.checksum();
                tracing::info!(
                    job_id = %job_id,
                    item_id = %item_id,
                    backend = ?result.backend,
                    source_deleted = result.source_deleted,
                    checksum = %final_checksum,
                    "File transferred successfully"
                );

                // Mark as complete
                // State flow: copying -> finalizing (SMB close) -> complete
                // Note: verifying (hash) happens inside transfer_file and is typically fast with BLAKE3
                let _ = queue
                    .update_item_state(&job_id, &item_id, JobItemState::Complete)
                    .await;
                persist_job_state(&queue, &db, &job_id).await;
                emitter.emit(AppEvent::JobItemStateChange {
                    job_id: job_id.clone(),
                    item_id: item_id.clone(),
                    old_state: "finalizing".to_string(),
                    new_state: "complete".to_string(),
                });

                // Emit final progress
                emitter.emit_progress(&job_id, &item_id, &item.source_path, &dest_path_str, file_size, file_size);
                emitter.clear_throughput(&item_id);

                // Add to catalog (using source hash for integrity verification)
                if let Err(e) = add_to_catalog(
                    &db,
                    &source_path,
                    &dest_path,
                    final_checksum,
                    file_size,
                    item.is_encrypted,
                    result.backend,
                ) {
                    tracing::warn!(
                        job_id = %job_id,
                        item_id = %item_id,
                        error = %e,
                        "Failed to add file to catalog (non-fatal)"
                    );
                }

                any_processed = true;
            }
            Err(OrchestratorError::Canceled) => {
                tracing::info!(
                    job_id = %job_id,
                    item_id = %item_id,
                    "Transfer canceled mid-operation"
                );
                emitter.clear_throughput(&item_id);
                emitter.emit(AppEvent::JobStateChange {
                    job_id: job_id.clone(),
                    old_status: "active".to_string(),
                    new_status: "canceled".to_string(),
                });
                return;
            }
            Err(e) => {
                tracing::error!(
                    job_id = %job_id,
                    item_id = %item_id,
                    error = %e,
                    "Failed to transfer file"
                );
                mark_item_failed(&queue, &db, &emitter, &job_id, &item_id, &format!("Transfer failed: {}", e)).await;
                emitter.clear_throughput(&item_id);
                all_success = false;
            }
        }
    }

    // Check if job was canceled before setting final state
    let final_state = {
        let jobs = queue.jobs.lock().await;
        jobs.get(&job_id).map(|j| j.state)
    };

    if matches!(final_state, Some(JobState::Canceled)) {
        tracing::info!(job_id = %job_id, "Job was canceled, not updating final state");
        persist_job_state(&queue, &db, &job_id).await;
        return;
    }

    // Final job state
    if all_success {
        let _ = queue.complete_job(&job_id).await;
        persist_job_state(&queue, &db, &job_id).await;
        emitter.emit(AppEvent::JobStateChange {
            job_id: job_id.clone(),
            old_status: "active".to_string(),
            new_status: "complete".to_string(),
        });
        tracing::info!(job_id = %job_id, "Job completed successfully");
    } else if any_processed {
        let _ = queue.fail_job(&job_id, "One or more items failed").await;
        persist_job_state(&queue, &db, &job_id).await;
        emitter.emit(AppEvent::JobStateChange {
            job_id: job_id.clone(),
            old_status: "active".to_string(),
            new_status: "failed".to_string(),
        });
        tracing::warn!(job_id = %job_id, "Job completed with failures");
    } else {
        let _ = queue.fail_job(&job_id, "All items failed").await;
        persist_job_state(&queue, &db, &job_id).await;
        emitter.emit(AppEvent::JobStateChange {
            job_id: job_id.clone(),
            old_status: "active".to_string(),
            new_status: "failed".to_string(),
        });
        tracing::error!(job_id = %job_id, "Job failed - no items transferred");
    }
}

/// Hash source file asynchronously - computes both full and partial hashes
///
/// Returns (full_hash, partial_hash) for use in verification.
/// Both hashes are computed in a single pass through the file for efficiency,
/// avoiding TOCTOU issues and providing ~2x speedup for large files.
async fn hash_source_async(path: &Path, algorithm: HashAlgorithm) -> Result<(String, PartialHashResult), String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        // Single-pass computation of both full and partial hashes
        let result = hash_file_full_and_partial(&path, algorithm)
            .map_err(|e| e.to_string())?;

        Ok((result.full_hash, result.partial))
    })
    .await
    .map_err(|e| format!("Hash task panicked: {}", e))?
}

/// Update item size in queue
async fn update_item_size(queue: &Arc<JobQueue>, job_id: &str, item_id: &str, size: u64) {
    let mut jobs = queue.jobs.lock().await;
    if let Some(job) = jobs.get_mut(job_id) {
        if let Some(item) = job.items.iter_mut().find(|i| i.item_id == item_id) {
            item.size_bytes = size;
        }
    }
}

/// Update item destination path and checksum
async fn update_item_dest(queue: &Arc<JobQueue>, job_id: &str, item_id: &str, dest: &Path, checksum: &str) {
    let mut jobs = queue.jobs.lock().await;
    if let Some(job) = jobs.get_mut(job_id) {
        if let Some(item) = job.items.iter_mut().find(|i| i.item_id == item_id) {
            item.dest_path = dest.display().to_string();
            item.checksum = Some(checksum.to_string());
        }
    }
}

/// Mark an item as failed with proper events
async fn mark_item_failed(
    queue: &Arc<JobQueue>,
    db: &Database,
    emitter: &EventEmitter,
    job_id: &str,
    item_id: &str,
    error: &str,
) {
    // Update error message
    {
        let mut jobs = queue.jobs.lock().await;
        if let Some(job) = jobs.get_mut(job_id) {
            if let Some(item) = job.items.iter_mut().find(|i| i.item_id == item_id) {
                item.error_message = Some(error.to_string());
            }
        }
    }

    let _ = queue
        .update_item_state(job_id, item_id, JobItemState::Failed)
        .await;
    persist_job_state(queue, db, job_id).await;

    emitter.emit(AppEvent::JobItemStateChange {
        job_id: job_id.to_string(),
        item_id: item_id.to_string(),
        old_state: "copying".to_string(),
        new_state: "failed".to_string(),
    });
    emitter.emit(AppEvent::JobError {
        job_id: job_id.to_string(),
        item_id: Some(item_id.to_string()),
        error: error.to_string(),
    });
}

/// Persist job state to database
async fn persist_job_state(queue: &Arc<JobQueue>, db: &Database, job_id: &str) {
    if let Ok(job) = queue.get_job(job_id).await {
        if let Err(e) = db.save_job(&job) {
            tracing::error!(job_id = %job_id, error = %e, "Failed to persist job state");
        }
    }
}

/// Add a transferred file to the catalog
fn add_to_catalog(
    db: &Database,
    source_path: &Path,
    dest_path: &Path,
    checksum: &str,
    size: u64,
    is_encrypted: bool,
    backend: TransferBackend,
) -> Result<(), String> {
    let filename = source_path
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".to_string());

    let backend_str = match backend {
        TransferBackend::Smb => "smb",
        TransferBackend::Http => "http",
    };

    let file_id = uuid::Uuid::new_v4().to_string();
    let device_id = get_device_id();

    db.insert_catalog_entry(&NewCatalogEntry {
        file_id: &file_id,
        source_path: &source_path.display().to_string(),
        dest_path: &dest_path.display().to_string(),
        checksum,
        size_bytes: size,
        is_encrypted,
        original_filename: Some(&filename),
        device_id: &device_id,
        backend_used: backend_str,
    })
    .map_err(|e| e.to_string())
}
