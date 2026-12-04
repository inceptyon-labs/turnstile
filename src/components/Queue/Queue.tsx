import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { open } from '@tauri-apps/plugin-dialog';
import { formatBytes } from '../../utils/format';
import { TemporalIndicator } from '../TemporalIndicator';
import RemoteBrowser from '../RemoteBrowser/RemoteBrowser';
import './Queue.css';

// Types matching Rust backend
type JobStatus = 'queued' | 'active' | 'paused' | 'complete' | 'failed' | 'canceled';

interface JobInfo {
  job_id: string;
  created_at: number;
  mode: 'copy' | 'move';
  backend_pref: 'auto' | 'smb' | 'http';
  status: JobStatus;
  dest_template: string;
  total_files: number;
  completed_files: number;
  total_bytes: number;
  transferred_bytes: number;
  error_message: string | null;
}

// Backend AppEvent types (tagged union with 'type' field)
interface JobItemProgressEvent {
  type: 'job_item_progress';
  job_id: string;
  item_id: string;
  source_path: string;
  dest_path: string;
  bytes_transferred: number;
  total_bytes: number;
  throughput_bps: number;
}

interface JobItemStateChangeEvent {
  type: 'job_item_state_change';
  job_id: string;
  item_id: string;
  old_state: string;
  new_state: string;
}

interface JobStateChangeEvent {
  type: 'job_state_change';
  job_id: string;
  old_status: string;
  new_status: string;
}

interface JobErrorEvent {
  type: 'job_error';
  job_id: string;
  item_id: string | null;
  error: string;
}

interface JobItemFinalizingEvent {
  type: 'job_item_finalizing';
  job_id: string;
  item_id: string;
  estimated_duration_ms: number;
  file_size: number;
}

type AppEvent = JobItemProgressEvent | JobItemStateChangeEvent | JobStateChangeEvent | JobErrorEvent | JobItemFinalizingEvent;

interface CreateJobRequest {
  source_paths: string[];
  dest_template: string;
  mode: 'copy' | 'move';
  backend_pref: 'auto' | 'smb' | 'http';
  encrypt: boolean;
  passphrase?: string;
  obfuscate_filenames?: boolean;
}

// Track per-item progress separately for accurate job totals
interface ItemProgress {
  bytes_transferred: number;
  total_bytes: number;
  throughput_bps: number;
  item_id: string;
  source_path: string;
  dest_path: string;
  state: string; // 'copying' | 'uploading' | 'finalizing' | 'verifying' | 'complete' | 'failed'
  // For finalizing state - reverse progress bar countdown
  finalizeStartTime?: number; // timestamp when finalize started
  finalizeEstimatedMs?: number; // estimated duration for finalize
}

function Queue() {
  const [jobs, setJobs] = useState<JobInfo[]>([]);
  const [isDragging, setIsDragging] = useState(false);
  const [showDialog, setShowDialog] = useState(false);
  const [pendingFiles, setPendingFiles] = useState<string[]>([]);
  const [actionInProgress, setActionInProgress] = useState<string | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  // Track per-item progress: { [job_id]: { [item_id]: ItemProgress } }
  const [itemProgress, setItemProgress] = useState<Record<string, Record<string, ItemProgress>>>({});
  const [selectedDestPath, setSelectedDestPath] = useState<string | null>(null);
  const [smbMountPath, setSmbMountPath] = useState<string>('/Volumes/Turnstile');
  const [jobSettings, setJobSettings] = useState({
    mode: 'copy' as 'copy' | 'move',
    encrypt: false,
    passphrase: '',
    obfuscateFilenames: false,
  });

  // Load jobs function - defined with useCallback for event handler
  const loadJobs = useCallback(async () => {
    try {
      const allJobs = await invoke<JobInfo[]>('get_all_jobs');
      setJobs(allJobs);
    } catch (err) {
      console.error('Failed to load jobs:', err);
    }
  }, []);

  // Load jobs and settings on mount
  useEffect(() => {
    loadJobs();

    // Load SMB mount path from storage status
    const loadStorageSettings = async () => {
      try {
        const status = await invoke<{ smb_mount_path: string }>('get_storage_status');
        setSmbMountPath(status.smb_mount_path);
      } catch (err) {
        console.error('Failed to load storage settings:', err);
      }
    };
    loadStorageSettings();
  }, [loadJobs]);

  // Subscribe to Tauri events - backend emits all events on 'app_event' channel
  // Fixed: Proper cleanup handling for async listener registration
  useEffect(() => {
    let isMounted = true;
    let unlistenFn: (() => void) | null = null;

    listen<AppEvent>('app_event', (event) => {
      if (!isMounted) return; // Guard against updates after unmount

      const payload = event.payload;

      switch (payload.type) {
        case 'job_item_progress':
          // Track per-item progress for accurate aggregation
          setItemProgress((prev) => {
            const existingItem = prev[payload.job_id]?.[payload.item_id];
            return {
              ...prev,
              [payload.job_id]: {
                ...(prev[payload.job_id] || {}),
                [payload.item_id]: {
                  bytes_transferred: payload.bytes_transferred,
                  total_bytes: payload.total_bytes,
                  throughput_bps: payload.throughput_bps,
                  item_id: payload.item_id,
                  source_path: payload.source_path,
                  dest_path: payload.dest_path,
                  state: existingItem?.state || 'copying', // Preserve state if set
                },
              },
            };
          });
          break;
        case 'job_item_state_change':
          // Update item state (especially for verifying)
          setItemProgress((prev) => {
            const existingItem = prev[payload.job_id]?.[payload.item_id];
            if (existingItem) {
              return {
                ...prev,
                [payload.job_id]: {
                  ...(prev[payload.job_id] || {}),
                  [payload.item_id]: {
                    ...existingItem,
                    state: payload.new_state,
                  },
                },
              };
            }
            return prev;
          });
          loadJobs(); // Reload to get latest state
          break;
        case 'job_state_change':
          loadJobs(); // Reload to get latest state
          break;
        case 'job_error':
          console.error(`Job error: ${payload.error}`);
          loadJobs();
          break;
        case 'job_item_finalizing':
          // Track finalize start for reverse progress countdown
          setItemProgress((prev) => {
            const existingItem = prev[payload.job_id]?.[payload.item_id];
            return {
              ...prev,
              [payload.job_id]: {
                ...(prev[payload.job_id] || {}),
                [payload.item_id]: {
                  ...(existingItem || {
                    bytes_transferred: 0,
                    total_bytes: payload.file_size,
                    throughput_bps: 0,
                    item_id: payload.item_id,
                    source_path: '',
                    dest_path: '',
                  }),
                  state: 'finalizing',
                  finalizeStartTime: Date.now(),
                  finalizeEstimatedMs: payload.estimated_duration_ms,
                },
              },
            };
          });
          break;
      }
    }).then((fn) => {
      if (isMounted) {
        unlistenFn = fn;
      } else {
        // Component already unmounted, cleanup immediately
        fn();
      }
    });

    return () => {
      isMounted = false;
      if (unlistenFn) {
        unlistenFn();
      }
    };
  }, [loadJobs]);

  // Tauri v2 drag-drop event listener - this gives us actual file paths
  useEffect(() => {
    let isMounted = true;
    let unlistenFn: (() => void) | null = null;

    getCurrentWebview().onDragDropEvent((event) => {
      if (!isMounted) return;

      const eventType = event.payload.type;
      if (eventType === 'over' || eventType === 'enter') {
        setIsDragging(true);
      } else if (eventType === 'drop') {
        setIsDragging(false);
        const paths = event.payload.paths;
        if (paths && paths.length > 0) {
          console.log('Dropped files:', paths);
          setPendingFiles(paths);
          setShowDialog(true);
        }
      } else {
        // 'leave' or 'cancel'
        setIsDragging(false);
      }
    }).then((fn) => {
      if (isMounted) {
        unlistenFn = fn;
      } else {
        fn();
      }
    });

    return () => {
      isMounted = false;
      if (unlistenFn) {
        unlistenFn();
      }
    };
  }, []);

  // Open file picker dialog when clicking the drop zone
  const handleBrowseClick = useCallback(async () => {
    try {
      const selected = await open({
        multiple: true,
        directory: false,
        title: 'Select files to Invert',
      });

      if (selected) {
        // selected can be a single path or array of paths
        const paths = Array.isArray(selected) ? selected : [selected];
        if (paths.length > 0) {
          console.log('Selected files:', paths);
          setPendingFiles(paths);
          setShowDialog(true);
        }
      }
    } catch (err) {
      console.error('Failed to open file dialog:', err);
    }
  }, []);

  // Handle keyboard activation of drop zone
  const handleDropZoneKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        handleBrowseClick();
      }
    },
    [handleBrowseClick]
  );

  const handleCreateJob = async () => {
    if (pendingFiles.length === 0) return;
    if (!selectedDestPath) {
      setErrorMessage('Please select a destination folder first');
      return;
    }

    setErrorMessage(null); // Clear any previous errors

    try {
      // Construct destination template from selected path
      // selectedDestPath is relative to SMB mount (e.g., "/My Backups" or "/2025/01")
      // We build: {smbMountPath}{selectedDestPath}/{source_relpath}
      const destTemplate = selectedDestPath === '/'
        ? `${smbMountPath}/{source_relpath}`
        : `${smbMountPath}${selectedDestPath}/{source_relpath}`;

      const request: CreateJobRequest = {
        source_paths: pendingFiles,
        dest_template: destTemplate,
        mode: jobSettings.mode,
        backend_pref: 'auto',
        encrypt: jobSettings.encrypt,
        passphrase: jobSettings.encrypt && jobSettings.passphrase ? jobSettings.passphrase : undefined,
        obfuscate_filenames: jobSettings.encrypt ? jobSettings.obfuscateFilenames : undefined,
      };

      await invoke<JobInfo>('create_job', { request });
      // Clear sensitive data after job creation
      setJobSettings((prev) => ({ ...prev, passphrase: '' }));
      setShowDialog(false);
      setPendingFiles([]);
      loadJobs();
    } catch (err) {
      console.error('Failed to create job:', err);
      // Display error to user
      setErrorMessage(typeof err === 'string' ? err : 'Failed to create job. Please try again.');
    }
  };

  const handlePauseJob = async (jobId: string) => {
    if (actionInProgress) return;
    setActionInProgress(jobId);
    try {
      await invoke('pause_job', { jobId });
      await loadJobs();
    } catch (err) {
      console.error('Failed to pause job:', err);
    } finally {
      setActionInProgress(null);
    }
  };

  const handleResumeJob = async (jobId: string) => {
    if (actionInProgress) return;
    setActionInProgress(jobId);
    try {
      await invoke('start_job', { jobId });
      await loadJobs();
    } catch (err) {
      console.error('Failed to resume job:', err);
    } finally {
      setActionInProgress(null);
    }
  };

  const handleCancelJob = async (jobId: string) => {
    if (actionInProgress) return;
    setActionInProgress(jobId);
    try {
      await invoke('cancel_job', { jobId });
      await loadJobs();
    } catch (err) {
      console.error('Failed to cancel job:', err);
    } finally {
      setActionInProgress(null);
    }
  };

  const getStatusIcon = (status: JobStatus): string => {
    switch (status) {
      case 'queued':
        return '⏳';
      case 'active':
        return '▶';
      case 'paused':
        return '⏸';
      case 'complete':
        return '✓';
      case 'failed':
        return '✗';
      case 'canceled':
        return '⊘';
    }
  };

  const getStatusClass = (status: JobStatus): string => {
    return `status-${status}`;
  };

  // Calculate cumulative transferred bytes for a job from per-item progress
  const getJobTransferredBytes = useCallback(
    (job: JobInfo): number => {
      const jobItems = itemProgress[job.job_id];
      if (!jobItems) return job.transferred_bytes; // Fall back to stored value

      // Sum all item progress
      return Object.values(jobItems).reduce((sum, item) => sum + item.bytes_transferred, 0);
    },
    [itemProgress]
  );

  // Get current throughput for a job (from the most recently updated item)
  const getJobThroughput = useCallback(
    (job: JobInfo): number => {
      const jobItems = itemProgress[job.job_id];
      if (!jobItems) return 0;

      // Get the highest throughput from active items (most recent is usually accurate)
      const throughputs = Object.values(jobItems).map((item) => item.throughput_bps);
      return Math.max(...throughputs, 0);
    },
    [itemProgress]
  );

  // Get current item being transferred
  const getCurrentItem = useCallback(
    (job: JobInfo): ItemProgress | null => {
      const jobItems = itemProgress[job.job_id];
      if (!jobItems) return null;

      // Find the item that's currently being transferred (not complete)
      const items = Object.values(jobItems);
      return items.find((item) => item.bytes_transferred < item.total_bytes) || items[items.length - 1] || null;
    },
    [itemProgress]
  );

  const activeJobs = jobs.filter((j) => j.status === 'queued' || j.status === 'active' || j.status === 'paused');
  const completedJobs = jobs.filter((j) => j.status === 'complete' || j.status === 'failed' || j.status === 'canceled');

  return (
    <div className="queue-view view-temporal mode-forward">
      <div className="view-header">
        <div className="view-header-content">
          <h2 className="sator-etched"><img src="/invert.png" alt="Invert" className="header-text-img" /></h2>
          <p className="view-subtitle tactical-readout">Temporal Stash Protocol</p>
        </div>
        <TemporalIndicator direction="forward" compact />
      </div>

      {/* File Explorer + Drop Zone Layout */}
      <div className="invert-layout">
        {/* Remote folder browser */}
        <div className="browser-panel">
          <h3 className="panel-title">Select Destination</h3>
          <RemoteBrowser
            onSelect={setSelectedDestPath}
            selectedPath={selectedDestPath}
            shareName={smbMountPath.split('/').pop() || 'Storage'}
          />
        </div>

        {/* Drop zone - Tauri handles drag-drop events globally via onDragDropEvent */}
        <div
          className={`drop-zone ${isDragging ? 'drop-zone-active' : ''} ${!selectedDestPath ? 'drop-zone-disabled' : ''}`}
          onClick={selectedDestPath ? handleBrowseClick : undefined}
          onKeyDown={selectedDestPath ? handleDropZoneKeyDown : undefined}
          role="button"
          tabIndex={selectedDestPath ? 0 : -1}
          aria-label={selectedDestPath ? "Drop zone for file upload. Click to browse files." : "Select a destination folder first"}
          aria-disabled={!selectedDestPath}
        >
          <div className="drop-zone-content">
            {selectedDestPath ? (
              <>
                <div className="drop-icon">{isDragging ? '▼' : '▶'}</div>
                <p className="drop-text sator-text">{isDragging ? 'Release to Invert' : 'Drop Files to Invert'}</p>
                <p className="drop-subtext">into {selectedDestPath}</p>
                <p className="drop-hint">or click to browse</p>
              </>
            ) : (
              <>
                <div className="drop-icon drop-icon-disabled">←</div>
                <p className="drop-text">Select a Folder First</p>
                <p className="drop-subtext">Browse folders on the left to choose destination</p>
              </>
            )}
          </div>
        </div>
      </div>

      {/* Error message banner */}
      {errorMessage && (
        <div className="queue-error" role="alert">
          <span className="error-icon" aria-hidden="true">!</span>
          <span className="error-message">{errorMessage}</span>
          <button
            className="error-dismiss"
            onClick={() => setErrorMessage(null)}
            aria-label="Dismiss error"
          >
            &times;
          </button>
        </div>
      )}

      {/* Active queue */}
      <div className="queue-section">
        <h3>Active Queue ({activeJobs.length})</h3>
        {activeJobs.length === 0 ? (
          <div className="queue-empty">
            <p>No files in queue</p>
            <p className="queue-empty-hint">Drag files above to start offloading</p>
          </div>
        ) : (
          <div className="job-list">
            {activeJobs.map((job) => (
              <JobCard
                key={job.job_id}
                job={job}
                transferredBytes={getJobTransferredBytes(job)}
                throughputBps={getJobThroughput(job)}
                currentItem={getCurrentItem(job)}
                onPause={handlePauseJob}
                onResume={handleResumeJob}
                onCancel={handleCancelJob}
                getStatusIcon={getStatusIcon}
                getStatusClass={getStatusClass}
                disabled={actionInProgress === job.job_id}
              />
            ))}
          </div>
        )}
      </div>

      {/* Completed */}
      {completedJobs.length > 0 && (
        <div className="queue-section completed-section">
          <h3>Completed ({completedJobs.length})</h3>
          <div className="job-list">
            {completedJobs.map((job) => (
              <JobCard
                key={job.job_id}
                job={job}
                transferredBytes={getJobTransferredBytes(job)}
                throughputBps={0}
                currentItem={null}
                onPause={handlePauseJob}
                onResume={handleResumeJob}
                onCancel={handleCancelJob}
                getStatusIcon={getStatusIcon}
                getStatusClass={getStatusClass}
                showControls={false}
                disabled={false}
              />
            ))}
          </div>
        </div>
      )}

      {/* Job creation dialog */}
      {showDialog && (
        <div
          className="dialog-overlay"
          onClick={() => setShowDialog(false)}
          role="presentation"
        >
          <div
            className="dialog"
            onClick={(e) => e.stopPropagation()}
            role="dialog"
            aria-modal="true"
            aria-labelledby="dialog-title"
          >
            <h3 id="dialog-title">Invert Files</h3>
            <p className="dialog-subtitle">
              {pendingFiles.length} file{pendingFiles.length !== 1 ? 's' : ''} selected
            </p>

            <div className="dialog-form">
              <fieldset className="form-group">
                <legend>Transfer Mode</legend>
                <div className="radio-group" role="radiogroup" aria-label="Transfer mode">
                  <label className="radio-label">
                    <input
                      type="radio"
                      name="mode"
                      value="copy"
                      checked={jobSettings.mode === 'copy'}
                      onChange={() => setJobSettings({ ...jobSettings, mode: 'copy' })}
                      aria-describedby="copy-hint"
                    />
                    <span>Copy</span>
                    <span className="radio-hint" id="copy-hint">Keep originals</span>
                  </label>
                  <label className="radio-label">
                    <input
                      type="radio"
                      name="mode"
                      value="move"
                      checked={jobSettings.mode === 'move'}
                      onChange={() => setJobSettings({ ...jobSettings, mode: 'move' })}
                      aria-describedby="move-hint"
                    />
                    <span>Move</span>
                    <span className="radio-hint" id="move-hint">Delete after transfer</span>
                  </label>
                </div>
              </fieldset>

              <div className="form-group">
                <label className="checkbox-label">
                  <input
                    type="checkbox"
                    checked={jobSettings.encrypt}
                    onChange={(e) => setJobSettings({ ...jobSettings, encrypt: e.target.checked })}
                    aria-describedby="encrypt-desc"
                  />
                  <span>Encrypt files</span>
                </label>
                <span className="sr-only" id="encrypt-desc">Enable Age encryption for uploaded files</span>
              </div>

              {/* Passphrase input shown when encryption is enabled */}
              {jobSettings.encrypt && (
                <div className="encryption-options" role="group" aria-label="Encryption options">
                  <div className="form-group">
                    <label htmlFor="passphrase-input">Passphrase</label>
                    <input
                      id="passphrase-input"
                      type="password"
                      value={jobSettings.passphrase}
                      onChange={(e) => setJobSettings({ ...jobSettings, passphrase: e.target.value })}
                      className="text-input"
                      placeholder="Enter encryption passphrase"
                      autoComplete="new-password"
                      aria-describedby="passphrase-hint"
                      aria-required="true"
                    />
                    <span className="input-hint" id="passphrase-hint">Required for encryption. Store safely - needed to restore files.</span>
                  </div>

                  <div className="form-group">
                    <label className="checkbox-label">
                      <input
                        type="checkbox"
                        checked={jobSettings.obfuscateFilenames}
                        onChange={(e) => setJobSettings({ ...jobSettings, obfuscateFilenames: e.target.checked })}
                        aria-describedby="obfuscate-hint"
                      />
                      <span>Obfuscate filenames</span>
                    </label>
                    <span className="input-hint checkbox-hint" id="obfuscate-hint">Replace filenames with hash-based names for extra privacy</span>
                  </div>
                </div>
              )}

              <div className="form-group">
                <label>Destination</label>
                <div className="dest-display">
                  <span className="dest-path">{selectedDestPath || '/'}</span>
                </div>
                <span className="input-hint">Files will be uploaded to this folder</span>
              </div>
            </div>

            <div className="dialog-actions">
              <button className="btn btn-secondary" onClick={() => setShowDialog(false)}>
                Cancel
              </button>
              <button
                className="btn btn-primary"
                onClick={handleCreateJob}
                disabled={jobSettings.encrypt && !jobSettings.passphrase.trim()}
              >
                Start Inversion
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

// Format error message to be more user-friendly
function formatErrorMessage(error: string): string {
  // Handle common error patterns
  if (error.includes('Base directory does not exist:')) {
    const path = error.split(':').slice(1).join(':').trim();
    return `Storage not connected. Please mount the SMB share at ${path}`;
  }
  if (error.includes('All items failed')) {
    return 'Transfer failed. Check if storage is connected and accessible.';
  }
  if (error.includes('Invalid destination path:')) {
    return error.replace('Invalid destination path:', 'Invalid path:');
  }
  if (error.includes('Failed to read file:')) {
    return 'Source file could not be read. It may have been moved or deleted.';
  }
  if (error.includes('Transfer failed:')) {
    return error.replace('Transfer failed:', 'Transfer error:');
  }
  return error;
}

// Format speed in MB/s
function formatSpeed(bytesPerSecond: number): string {
  if (bytesPerSecond <= 0) return '—';
  const mbps = bytesPerSecond / (1024 * 1024);
  if (mbps >= 100) return `${mbps.toFixed(0)} MB/s`;
  if (mbps >= 10) return `${mbps.toFixed(1)} MB/s`;
  return `${mbps.toFixed(2)} MB/s`;
}

// Job card component
interface JobCardProps {
  job: JobInfo;
  transferredBytes: number; // Calculated cumulative bytes
  throughputBps: number; // Current transfer speed
  currentItem: ItemProgress | null; // Currently transferring item
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
  getStatusIcon: (status: JobStatus) => string;
  getStatusClass: (status: JobStatus) => string;
  showControls?: boolean;
  disabled: boolean;
}

function JobCard({
  job,
  transferredBytes,
  throughputBps,
  currentItem,
  onPause,
  onResume,
  onCancel,
  getStatusIcon: _getStatusIcon, // Reserved for future status icon display
  getStatusClass,
  showControls = true,
  disabled,
}: JobCardProps) {
  const [isExpanded, setIsExpanded] = useState(false);
  const [now, setNow] = useState(() => Date.now()); // Ticks during the finalize countdown
  const progress = job.total_bytes > 0 ? (transferredBytes / job.total_bytes) * 100 : 0;
  const statusLabel = job.status.charAt(0).toUpperCase() + job.status.slice(1);
  const isVerifying = currentItem?.state === 'verifying';
  const isFinalizing = currentItem?.state === 'finalizing';

  // Calculate progress for finalizing state - fills from right to left
  // Starts at 0% (empty), fills to 100% as time elapses
  const getFinalizeProgress = (): number => {
    if (!isFinalizing || !currentItem?.finalizeStartTime || !currentItem?.finalizeEstimatedMs) {
      return 0;
    }
    // `now` can predate the start until the first tick; cap at 100% since
    // actual completion may take longer than the estimate
    const elapsed = Math.max(0, now - currentItem.finalizeStartTime);
    return Math.min(100, (elapsed / currentItem.finalizeEstimatedMs) * 100);
  };

  // Update every 100ms during finalize for smooth countdown
  useEffect(() => {
    if (!isFinalizing) return;
    const interval = setInterval(() => setNow(Date.now()), 100);
    return () => clearInterval(interval);
  }, [isFinalizing]);

  const finalizeProgress = getFinalizeProgress();

  // Determine protocol based on backend_pref (simplified - actual would come from backend)
  const protocol = job.backend_pref === 'http' ? 'HTTP (tus)' : job.backend_pref === 'smb' ? 'SMB' : 'Auto (SMB)';

  return (
    <article
      className={`job-card ${getStatusClass(job.status)} ${isExpanded ? 'expanded' : ''}`}
      aria-label={`Transfer job: ${job.completed_files} of ${job.total_files} files, ${statusLabel}`}
    >
      <div className="job-header">
        <button
          className={`job-expand-btn ${isExpanded ? 'expanded' : ''}`}
          onClick={() => setIsExpanded(!isExpanded)}
          aria-expanded={isExpanded}
          aria-label={isExpanded ? 'Collapse details' : 'Expand details'}
        >
          ▶
        </button>
        <span className="sr-only">Status: {statusLabel}</span>
        <span className="job-title">
          {job.completed_files}/{job.total_files} files
        </span>
        {job.status === 'active' && throughputBps > 0 && (
          <span className="job-speed">{formatSpeed(throughputBps)}</span>
        )}
        <span className="job-mode">{job.mode === 'move' ? 'Move' : 'Copy'}</span>
      </div>

      <div className={`job-progress ${isVerifying ? 'verifying' : ''} ${isFinalizing ? 'finalizing' : ''}`}>
        <div
          className={`progress-bar ${isVerifying ? 'progress-verifying' : ''} ${isFinalizing ? 'progress-finalizing' : ''}`}
          role="progressbar"
          aria-valuenow={Math.round(isFinalizing ? finalizeProgress : progress)}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-label={
            isFinalizing
              ? 'Finalizing transfer to storage'
              : isVerifying
                ? 'Verifying transfer integrity'
                : `Transfer progress: ${progress.toFixed(1)}%`
          }
        >
          {isFinalizing ? (
            // Reverse progress bar - fills from right, shrinks toward left
            <div
              className="progress-fill progress-fill-reverse"
              style={{ width: `${finalizeProgress}%`, marginLeft: 'auto' }}
            />
          ) : (
            <div className="progress-fill" style={{ width: `${progress}%` }} />
          )}
        </div>
        <div className="progress-text" aria-hidden="true">
          <span>
            {formatBytes(transferredBytes)} / {formatBytes(job.total_bytes)}
          </span>
          {isFinalizing ? (
            <span className="finalizing-label">Temporal Anchor Lock...</span>
          ) : isVerifying ? (
            <span className="verifying-label">Temporal Integrity Check...</span>
          ) : (
            <span>{progress.toFixed(1)}%</span>
          )}
        </div>
      </div>

      {/* Expandable details section */}
      {isExpanded && (
        <div className="job-details">
          <div className="job-detail-row">
            <span className="job-detail-label">Protocol</span>
            <span className="job-detail-value">{protocol}</span>
          </div>
          <div className="job-detail-row">
            <span className="job-detail-label">Destination</span>
            <span className="job-detail-value job-detail-path" title={currentItem?.dest_path || job.dest_template}>
              {currentItem?.dest_path || job.dest_template}
            </span>
          </div>
          {currentItem && job.status === 'active' && (
            <>
              <div className="job-detail-row">
                <span className="job-detail-label">Current File</span>
                <span className="job-detail-value job-detail-path" title={currentItem.source_path}>
                  {currentItem.source_path.split('/').pop() || currentItem.source_path}
                </span>
              </div>
              <div className="job-detail-row">
                <span className="job-detail-label">File Progress</span>
                <span className="job-detail-value">
                  {formatBytes(currentItem.bytes_transferred)} / {formatBytes(currentItem.total_bytes)}
                </span>
              </div>
            </>
          )}
          <div className="job-detail-row">
            <span className="job-detail-label">Job ID</span>
            <span className="job-detail-value job-detail-mono">{job.job_id.slice(0, 8)}...</span>
          </div>
        </div>
      )}

      {job.status === 'failed' && job.error_message && (
        <div className="job-error" role="alert">
          <span className="error-icon" aria-hidden="true">!</span>
          <span className="error-message">{formatErrorMessage(job.error_message)}</span>
        </div>
      )}

      {showControls && (
        <div className="job-actions" role="group" aria-label="Job controls">
          {job.status === 'active' && (
            <button
              className="btn btn-small"
              onClick={() => onPause(job.job_id)}
              disabled={disabled}
              aria-label={disabled ? 'Pausing transfer' : 'Pause transfer'}
            >
              {disabled ? 'Pausing...' : 'Pause'}
            </button>
          )}
          {job.status === 'paused' && (
            <button
              className="btn btn-small"
              onClick={() => onResume(job.job_id)}
              disabled={disabled}
              aria-label={disabled ? 'Resuming transfer' : 'Resume transfer'}
            >
              {disabled ? 'Resuming...' : 'Resume'}
            </button>
          )}
          {(job.status === 'active' || job.status === 'paused') && (
            <button
              className="btn btn-small btn-danger"
              onClick={() => onCancel(job.job_id)}
              disabled={disabled}
              aria-label={disabled ? 'Canceling transfer' : 'Cancel transfer'}
            >
              {disabled ? 'Canceling...' : 'Cancel'}
            </button>
          )}
        </div>
      )}
    </article>
  );
}

export default Queue;
