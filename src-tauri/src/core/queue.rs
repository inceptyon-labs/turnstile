//! Job state machine and concurrency scheduler.
//!
//! The queue system manages jobs and their items with:
//! - Configurable concurrency (default 2 slots)
//! - Pause/resume at job level
//! - Cancel with cleanup
//! - State persistence to SQLite

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Error)]
pub enum QueueError {
    #[error("Job not found: {0}")]
    JobNotFound(String),
    #[error("Item not found: {0}")]
    ItemNotFound(String),
    #[error("Invalid state transition from {from:?} to {to:?}")]
    InvalidTransition { from: JobItemState, to: JobItemState },
    #[error("Invalid job state transition from {from:?} to {to:?}")]
    InvalidJobTransition { from: JobState, to: JobState },
    #[error("Database error: {0}")]
    Database(String),
    #[error("Job already exists: {0}")]
    JobAlreadyExists(String),
    #[error("Queue is full")]
    QueueFull,
    #[error("Semaphore closed (queue shutting down)")]
    SemaphoreClosed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobItemState {
    Pending,
    Copying,
    Uploading,
    /// Finalizing: flushing writes to SMB server during file close
    /// This is when macOS flushes buffered writes - can take 10-30+ seconds
    Finalizing,
    Verifying,
    Complete,
    Failed,
}

impl JobItemState {
    /// Check if a state transition is valid
    pub fn can_transition_to(&self, next: JobItemState) -> bool {
        use JobItemState::*;
        matches!(
            (self, next),
            (Pending, Copying)
                | (Pending, Uploading)
                | (Copying, Finalizing)
                | (Copying, Verifying) // HTTP path skips finalizing
                | (Copying, Failed)
                | (Uploading, Verifying)
                | (Uploading, Failed)
                | (Finalizing, Verifying)
                | (Finalizing, Failed)
                | (Verifying, Complete)
                | (Verifying, Failed)
                // Allow retry from failed state
                | (Failed, Pending)
        )
    }

    /// Get SQL-safe string representation
    pub fn as_str(&self) -> &'static str {
        match self {
            JobItemState::Pending => "pending",
            JobItemState::Copying => "copying",
            JobItemState::Uploading => "uploading",
            JobItemState::Finalizing => "finalizing",
            JobItemState::Verifying => "verifying",
            JobItemState::Complete => "complete",
            JobItemState::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobItem {
    pub item_id: String,
    pub job_id: String,
    pub source_path: String,
    pub dest_path: String,
    pub size_bytes: u64,
    pub checksum: Option<String>,
    pub state: JobItemState,
    pub is_encrypted: bool,
    pub bytes_transferred: u64,
    pub error_message: Option<String>,
}

impl JobItem {
    /// Transition to a new state
    pub fn transition(&mut self, new_state: JobItemState) -> Result<(), QueueError> {
        if !self.state.can_transition_to(new_state) {
            return Err(QueueError::InvalidTransition {
                from: self.state,
                to: new_state,
            });
        }
        self.state = new_state;
        Ok(())
    }
}

/// Concurrency scheduler configuration
#[derive(Debug, Clone)]
pub struct SchedulerConfig {
    pub max_concurrent: usize,
    pub max_retries: u32,
    pub retry_delay_ms: u64,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            max_concurrent: 2,
            max_retries: 3,
            retry_delay_ms: 1000,
        }
    }
}

/// Overall job state
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    /// Job created but not started
    Queued,
    /// Job is actively processing items
    Active,
    /// Job is paused by user
    Paused,
    /// All items completed successfully
    Complete,
    /// Job failed (one or more items failed after retries)
    Failed,
    /// Job was canceled by user
    Canceled,
}

impl JobState {
    /// Check if a job state transition is valid
    pub fn can_transition_to(&self, next: JobState) -> bool {
        use JobState::*;
        matches!(
            (self, next),
            // From Queued
            (Queued, Active) | (Queued, Canceled) |
            // From Active
            (Active, Paused) | (Active, Complete) | (Active, Failed) | (Active, Canceled) |
            // From Paused
            (Paused, Active) | (Paused, Canceled) |
            // Failed can be retried
            (Failed, Active)
        )
    }

    /// Check if job is in a terminal state
    pub fn is_terminal(&self) -> bool {
        matches!(self, JobState::Complete | JobState::Canceled)
    }

    /// Check if job can accept new work
    pub fn is_runnable(&self) -> bool {
        matches!(self, JobState::Queued | JobState::Active)
    }

    /// Get SQL-safe string representation
    pub fn as_str(&self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Active => "active",
            JobState::Paused => "paused",
            JobState::Complete => "complete",
            JobState::Failed => "failed",
            JobState::Canceled => "canceled",
        }
    }
}

/// Transfer mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferMode {
    /// Copy files (leave source intact)
    Copy,
    /// Move files (delete source after verified copy)
    Move,
}

impl Default for TransferMode {
    fn default() -> Self {
        TransferMode::Copy
    }
}

impl TransferMode {
    /// Get SQL-safe string representation
    pub fn as_str(&self) -> &'static str {
        match self {
            TransferMode::Copy => "copy",
            TransferMode::Move => "move",
        }
    }
}

/// Backend preference
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendPreference {
    /// Auto-select (prefer SMB, fallback to HTTP)
    Auto,
    /// Force SMB only
    Smb,
    /// Force HTTP only
    Http,
}

impl Default for BackendPreference {
    fn default() -> Self {
        BackendPreference::Auto
    }
}

impl BackendPreference {
    /// Get SQL-safe string representation
    pub fn as_str(&self) -> &'static str {
        match self {
            BackendPreference::Auto => "auto",
            BackendPreference::Smb => "smb",
            BackendPreference::Http => "http",
        }
    }
}

/// A complete job with all its items
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub job_id: String,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub state: JobState,
    pub mode: TransferMode,
    pub backend_pref: BackendPreference,
    pub dest_template: String,
    pub encrypt: bool,
    /// Obfuscate filenames with hash-based names
    pub obfuscate_filenames: bool,
    pub items: Vec<JobItem>,
    /// Current backend being used (may differ from preference after fallback)
    pub active_backend: Option<BackendPreference>,
    /// Error message if job failed
    pub error_message: Option<String>,
}

impl Job {
    /// Create a new job
    pub fn new(
        job_id: String,
        dest_template: String,
        mode: TransferMode,
        backend_pref: BackendPreference,
        encrypt: bool,
        obfuscate_filenames: bool,
    ) -> Self {
        Self {
            job_id,
            created_at: time::OffsetDateTime::now_utc().unix_timestamp(),
            started_at: None,
            completed_at: None,
            state: JobState::Queued,
            mode,
            backend_pref,
            dest_template,
            encrypt,
            obfuscate_filenames,
            items: Vec::new(),
            active_backend: None,
            error_message: None,
        }
    }

    /// Add an item to the job
    pub fn add_item(&mut self, item: JobItem) {
        self.items.push(item);
    }

    /// Transition job to a new state
    pub fn transition(&mut self, new_state: JobState) -> Result<(), QueueError> {
        if !self.state.can_transition_to(new_state) {
            return Err(QueueError::InvalidJobTransition {
                from: self.state,
                to: new_state,
            });
        }

        // Update timestamps
        match new_state {
            JobState::Active if self.started_at.is_none() => {
                self.started_at = Some(time::OffsetDateTime::now_utc().unix_timestamp());
            }
            JobState::Complete | JobState::Failed | JobState::Canceled => {
                self.completed_at = Some(time::OffsetDateTime::now_utc().unix_timestamp());
            }
            _ => {}
        }

        self.state = new_state;
        Ok(())
    }

    /// Get total bytes across all items
    pub fn total_bytes(&self) -> u64 {
        self.items.iter().map(|i| i.size_bytes).sum()
    }

    /// Get transferred bytes across all items
    pub fn transferred_bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes_transferred).sum()
    }

    /// Get count of completed items
    pub fn completed_items(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.state == JobItemState::Complete)
            .count()
    }

    /// Get count of failed items
    pub fn failed_items(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.state == JobItemState::Failed)
            .count()
    }

    /// Check if all items are complete
    pub fn all_complete(&self) -> bool {
        !self.items.is_empty()
            && self
                .items
                .iter()
                .all(|i| i.state == JobItemState::Complete)
    }

    /// Check if any items are still pending or in progress
    pub fn has_pending_work(&self) -> bool {
        self.items.iter().any(|i| {
            matches!(
                i.state,
                JobItemState::Pending
                    | JobItemState::Copying
                    | JobItemState::Uploading
                    | JobItemState::Verifying
            )
        })
    }
}

/// Request to create a new job
#[derive(Debug, Clone)]
pub struct CreateJobRequest {
    pub items: Vec<NewJobItem>,
    pub dest_template: String,
    pub mode: TransferMode,
    pub backend_pref: BackendPreference,
    pub encrypt: bool,
    /// Obfuscate filenames with hash-based names
    pub obfuscate_filenames: bool,
}

#[derive(Debug, Clone)]
pub struct NewJobItem {
    pub source_path: String,
    pub dest_path: Option<String>,
}

/// The job queue manager
pub struct JobQueue {
    /// All jobs by ID
    pub jobs: Arc<Mutex<HashMap<String, Job>>>,
    /// Queue of job IDs waiting to be processed
    pending_jobs: Arc<Mutex<VecDeque<String>>>,
    /// Semaphore for concurrency control
    semaphore: Arc<Semaphore>,
    /// Configuration
    config: SchedulerConfig,
    /// Cancellation tokens per job (for cancel/pause)
    cancellation_tokens: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl JobQueue {
    /// Create a new job queue with default config
    pub fn new() -> Self {
        Self::with_config(SchedulerConfig::default())
    }

    /// Create a new job queue with custom config
    pub fn with_config(config: SchedulerConfig) -> Self {
        Self {
            jobs: Arc::new(Mutex::new(HashMap::new())),
            pending_jobs: Arc::new(Mutex::new(VecDeque::new())),
            semaphore: Arc::new(Semaphore::new(config.max_concurrent)),
            config,
            cancellation_tokens: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Get or create a cancellation token for a job
    pub async fn get_cancellation_token(&self, job_id: &str) -> CancellationToken {
        let mut tokens = self.cancellation_tokens.lock().await;
        tokens
            .entry(job_id.to_string())
            .or_insert_with(CancellationToken::new)
            .clone()
    }

    /// Trigger cancellation for a job
    pub async fn trigger_cancellation(&self, job_id: &str) {
        let tokens = self.cancellation_tokens.lock().await;
        if let Some(token) = tokens.get(job_id) {
            token.cancel();
        }
    }

    /// Reset cancellation token for a job (for resume after pause)
    pub async fn reset_cancellation_token(&self, job_id: &str) -> CancellationToken {
        let mut tokens = self.cancellation_tokens.lock().await;
        let new_token = CancellationToken::new();
        tokens.insert(job_id.to_string(), new_token.clone());
        new_token
    }

    /// Clean up cancellation token when job is done
    pub async fn cleanup_cancellation_token(&self, job_id: &str) {
        let mut tokens = self.cancellation_tokens.lock().await;
        tokens.remove(job_id);
    }

    /// Create a new job and add it to the queue
    pub async fn create_job(&self, request: CreateJobRequest) -> Result<Job, QueueError> {
        let job_id = uuid::Uuid::new_v4().to_string();

        let mut job = Job::new(
            job_id.clone(),
            request.dest_template,
            request.mode,
            request.backend_pref,
            request.encrypt,
            request.obfuscate_filenames,
        );

        // Create job items for each source path
        for new_item in request.items {
            let item_id = uuid::Uuid::new_v4().to_string();
            let item = JobItem {
                item_id,
                job_id: job_id.clone(),
                source_path: new_item.source_path,
                dest_path: new_item.dest_path.unwrap_or_default(),
                size_bytes: 0,            // Will be filled during scan
                checksum: None,
                state: JobItemState::Pending,
                is_encrypted: request.encrypt,
                bytes_transferred: 0,
                error_message: None,
            };
            job.add_item(item);
        }

        // Add to jobs map
        {
            let mut jobs = self.jobs.lock().await;
            if jobs.contains_key(&job_id) {
                return Err(QueueError::JobAlreadyExists(job_id));
            }
            jobs.insert(job_id.clone(), job.clone());
        }

        // Add to pending queue
        {
            let mut pending = self.pending_jobs.lock().await;
            pending.push_back(job_id);
        }

        Ok(job)
    }

    /// Get a job by ID
    pub async fn get_job(&self, job_id: &str) -> Result<Job, QueueError> {
        let jobs = self.jobs.lock().await;
        jobs.get(job_id)
            .cloned()
            .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))
    }

    /// Get all jobs
    pub async fn get_all_jobs(&self) -> Vec<Job> {
        let jobs = self.jobs.lock().await;
        jobs.values().cloned().collect()
    }

    /// Start a job (transition from Queued to Active)
    pub async fn start_job(&self, job_id: &str) -> Result<(), QueueError> {
        let mut jobs = self.jobs.lock().await;
        let job = jobs
            .get_mut(job_id)
            .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))?;

        job.transition(JobState::Active)?;
        Ok(())
    }

    /// Pause a job
    pub async fn pause_job(&self, job_id: &str) -> Result<(), QueueError> {
        {
            let mut jobs = self.jobs.lock().await;
            let job = jobs
                .get_mut(job_id)
                .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))?;

            job.transition(JobState::Paused)?;
        }

        // Trigger cancellation to stop in-progress transfers
        // (resume_job will reset the token)
        self.trigger_cancellation(job_id).await;
        Ok(())
    }

    /// Resume a paused job
    pub async fn resume_job(&self, job_id: &str) -> Result<(), QueueError> {
        {
            let mut jobs = self.jobs.lock().await;
            let job = jobs
                .get_mut(job_id)
                .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))?;

            if job.state != JobState::Paused {
                return Err(QueueError::InvalidJobTransition {
                    from: job.state,
                    to: JobState::Active,
                });
            }

            job.transition(JobState::Active)?;
        }

        // Reset the cancellation token so transfers can proceed
        self.reset_cancellation_token(job_id).await;
        Ok(())
    }

    /// Cancel a job
    pub async fn cancel_job(&self, job_id: &str) -> Result<(), QueueError> {
        {
            let mut jobs = self.jobs.lock().await;
            let job = jobs
                .get_mut(job_id)
                .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))?;

            job.transition(JobState::Canceled)?;

            // Mark any pending/in-progress items as failed
            for item in &mut job.items {
                if !matches!(item.state, JobItemState::Complete | JobItemState::Failed) {
                    item.state = JobItemState::Failed;
                    item.error_message = Some("Job canceled".to_string());
                }
            }
        }

        // Trigger cancellation to stop in-progress transfers immediately
        self.trigger_cancellation(job_id).await;

        // Clean up the token since job is terminal
        self.cleanup_cancellation_token(job_id).await;

        Ok(())
    }

    /// Mark job as complete
    pub async fn complete_job(&self, job_id: &str) -> Result<(), QueueError> {
        {
            let mut jobs = self.jobs.lock().await;
            let job = jobs
                .get_mut(job_id)
                .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))?;

            job.transition(JobState::Complete)?;
        }

        // Clean up the token since job is terminal
        self.cleanup_cancellation_token(job_id).await;
        Ok(())
    }

    /// Mark job as failed
    pub async fn fail_job(&self, job_id: &str, error: &str) -> Result<(), QueueError> {
        {
            let mut jobs = self.jobs.lock().await;
            let job = jobs
                .get_mut(job_id)
                .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))?;

            job.error_message = Some(error.to_string());
            job.transition(JobState::Failed)?;
        }

        // Clean up the token (failed jobs can be retried, but need fresh token)
        self.cleanup_cancellation_token(job_id).await;
        Ok(())
    }

    /// Update an item's state
    pub async fn update_item_state(
        &self,
        job_id: &str,
        item_id: &str,
        new_state: JobItemState,
    ) -> Result<(), QueueError> {
        let mut jobs = self.jobs.lock().await;
        let job = jobs
            .get_mut(job_id)
            .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))?;

        let item = job
            .items
            .iter_mut()
            .find(|i| i.item_id == item_id)
            .ok_or_else(|| QueueError::ItemNotFound(item_id.to_string()))?;

        item.transition(new_state)?;
        Ok(())
    }

    /// Update an item's progress
    pub async fn update_item_progress(
        &self,
        job_id: &str,
        item_id: &str,
        bytes_transferred: u64,
    ) -> Result<(), QueueError> {
        let mut jobs = self.jobs.lock().await;
        let job = jobs
            .get_mut(job_id)
            .ok_or_else(|| QueueError::JobNotFound(job_id.to_string()))?;

        let item = job
            .items
            .iter_mut()
            .find(|i| i.item_id == item_id)
            .ok_or_else(|| QueueError::ItemNotFound(item_id.to_string()))?;

        // Validate bytes_transferred doesn't exceed item size
        // Clamp to size_bytes to prevent overflow (can happen with compression or inaccurate size estimates)
        item.bytes_transferred = bytes_transferred.min(item.size_bytes);
        Ok(())
    }

    /// Acquire a concurrency slot (blocks until available)
    pub async fn acquire_slot(&self) -> Result<tokio::sync::OwnedSemaphorePermit, QueueError> {
        self.semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| QueueError::SemaphoreClosed)
    }

    /// Try to acquire a concurrency slot (non-blocking)
    pub fn try_acquire_slot(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        self.semaphore.clone().try_acquire_owned().ok()
    }

    /// Get available slots count
    pub fn available_slots(&self) -> usize {
        self.semaphore.available_permits()
    }

    /// Get scheduler config
    pub fn config(&self) -> &SchedulerConfig {
        &self.config
    }
}

impl Default for JobQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_transitions() {
        assert!(JobItemState::Pending.can_transition_to(JobItemState::Copying));
        assert!(JobItemState::Pending.can_transition_to(JobItemState::Uploading));
        assert!(JobItemState::Copying.can_transition_to(JobItemState::Verifying));
        assert!(JobItemState::Verifying.can_transition_to(JobItemState::Complete));
    }

    #[test]
    fn test_invalid_transitions() {
        assert!(!JobItemState::Pending.can_transition_to(JobItemState::Complete));
        assert!(!JobItemState::Complete.can_transition_to(JobItemState::Pending));
        assert!(!JobItemState::Copying.can_transition_to(JobItemState::Uploading));
    }

    #[test]
    fn test_retry_from_failed() {
        assert!(JobItemState::Failed.can_transition_to(JobItemState::Pending));
    }

    #[test]
    fn test_job_state_transitions() {
        assert!(JobState::Queued.can_transition_to(JobState::Active));
        assert!(JobState::Queued.can_transition_to(JobState::Canceled));
        assert!(JobState::Active.can_transition_to(JobState::Paused));
        assert!(JobState::Active.can_transition_to(JobState::Complete));
        assert!(JobState::Active.can_transition_to(JobState::Failed));
        assert!(JobState::Paused.can_transition_to(JobState::Active));
        assert!(JobState::Failed.can_transition_to(JobState::Active));
    }

    #[test]
    fn test_job_state_invalid_transitions() {
        assert!(!JobState::Queued.can_transition_to(JobState::Complete));
        assert!(!JobState::Complete.can_transition_to(JobState::Active));
        assert!(!JobState::Canceled.can_transition_to(JobState::Active));
    }

    #[test]
    fn test_job_is_terminal() {
        assert!(JobState::Complete.is_terminal());
        assert!(JobState::Canceled.is_terminal());
        assert!(!JobState::Active.is_terminal());
        assert!(!JobState::Failed.is_terminal()); // Can be retried
    }

    #[test]
    fn test_job_creation() {
        let job = Job::new(
            "test-job".to_string(),
            "{root}/{device}/{yyyy}".to_string(),
            TransferMode::Copy,
            BackendPreference::Auto,
            false,
            false,
        );

        assert_eq!(job.state, JobState::Queued);
        assert!(job.items.is_empty());
        assert!(job.started_at.is_none());
    }

    #[test]
    fn test_job_add_items() {
        let mut job = Job::new(
            "test-job".to_string(),
            "{root}".to_string(),
            TransferMode::Copy,
            BackendPreference::Auto,
            false,
            false,
        );

        let item = JobItem {
            item_id: "item-1".to_string(),
            job_id: "test-job".to_string(),
            source_path: "/path/to/file.txt".to_string(),
            dest_path: String::new(),
            size_bytes: 1024,
            checksum: None,
            state: JobItemState::Pending,
            is_encrypted: false,
            bytes_transferred: 0,
            error_message: None,
        };

        job.add_item(item);
        assert_eq!(job.items.len(), 1);
        assert_eq!(job.total_bytes(), 1024);
    }

    #[test]
    fn test_job_transition() {
        let mut job = Job::new(
            "test-job".to_string(),
            "{root}".to_string(),
            TransferMode::Copy,
            BackendPreference::Auto,
            false,
            false,
        );

        assert!(job.transition(JobState::Active).is_ok());
        assert!(job.started_at.is_some());
        assert_eq!(job.state, JobState::Active);

        assert!(job.transition(JobState::Complete).is_ok());
        assert!(job.completed_at.is_some());
    }

    #[tokio::test]
    async fn test_job_queue_create() {
        let queue = JobQueue::new();

        let request = CreateJobRequest {
            items: vec![
                NewJobItem {
                    source_path: "/path/to/file1.txt".to_string(),
                    dest_path: None,
                },
                NewJobItem {
                    source_path: "/path/to/file2.txt".to_string(),
                    dest_path: None,
                },
            ],
            dest_template: "{root}/{device}".to_string(),
            mode: TransferMode::Copy,
            backend_pref: BackendPreference::Auto,
            encrypt: false,
            obfuscate_filenames: false,
        };

        let job = queue.create_job(request).await.unwrap();
        assert_eq!(job.items.len(), 2);
        assert_eq!(job.state, JobState::Queued);
    }

    #[tokio::test]
    async fn test_job_queue_pause_resume() {
        let queue = JobQueue::new();

        let request = CreateJobRequest {
            items: vec![NewJobItem {
                source_path: "/path/to/file.txt".to_string(),
                dest_path: None,
            }],
            dest_template: "{root}".to_string(),
            mode: TransferMode::Copy,
            backend_pref: BackendPreference::Auto,
            encrypt: false,
            obfuscate_filenames: false,
        };

        let job = queue.create_job(request).await.unwrap();
        let job_id = job.job_id.clone();

        // Start the job
        queue.start_job(&job_id).await.unwrap();
        let job = queue.get_job(&job_id).await.unwrap();
        assert_eq!(job.state, JobState::Active);

        // Pause
        queue.pause_job(&job_id).await.unwrap();
        let job = queue.get_job(&job_id).await.unwrap();
        assert_eq!(job.state, JobState::Paused);

        // Resume
        queue.resume_job(&job_id).await.unwrap();
        let job = queue.get_job(&job_id).await.unwrap();
        assert_eq!(job.state, JobState::Active);
    }

    #[tokio::test]
    async fn test_job_queue_cancel() {
        let queue = JobQueue::new();

        let request = CreateJobRequest {
            items: vec![NewJobItem {
                source_path: "/path/to/file.txt".to_string(),
                dest_path: None,
            }],
            dest_template: "{root}".to_string(),
            mode: TransferMode::Copy,
            backend_pref: BackendPreference::Auto,
            encrypt: false,
            obfuscate_filenames: false,
        };

        let job = queue.create_job(request).await.unwrap();
        let job_id = job.job_id.clone();

        queue.start_job(&job_id).await.unwrap();
        queue.cancel_job(&job_id).await.unwrap();

        let job = queue.get_job(&job_id).await.unwrap();
        assert_eq!(job.state, JobState::Canceled);
        assert!(job.items[0].error_message.is_some());
    }

    #[test]
    fn test_concurrency_slots() {
        let config = SchedulerConfig {
            max_concurrent: 2,
            ..Default::default()
        };
        let queue = JobQueue::with_config(config);
        assert_eq!(queue.available_slots(), 2);
    }
}
