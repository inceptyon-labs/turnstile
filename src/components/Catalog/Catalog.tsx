import { useState, useEffect, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { open } from '@tauri-apps/plugin-dialog';
import { formatBytes } from '../../utils/format';
import { TemporalIndicator } from '../TemporalIndicator';
import CatalogBrowser from './CatalogBrowser';
import './Catalog.css';

// Match backend CatalogStats struct
interface CatalogStats {
  total_files: number;
  total_bytes: number;
  encrypted_files: number;
}

// Match backend SyncResult struct
interface SyncResult {
  checked: number;
  removed: number;
  kept: number;
}

// Match backend RestoreRequest struct
interface RestoreRequest {
  file_ids: string[];
  dest_path: string;
  passphrase?: string;
}

// T524: Restore progress tracking
interface RestoreProgress {
  job_id: string;
  total_files: number;
  completed_files: number;
  current_file: string;
  bytes_transferred: number;
  total_bytes: number;
  status: 'active' | 'complete' | 'failed';
  error?: string;
}

// Backend event types for restore
interface RestoreProgressEvent {
  type: 'restore_progress';
  job_id: string;
  file_id: string;
  bytes_transferred: number;
  total_bytes: number;
}

interface RestoreStateChangeEvent {
  type: 'restore_state_change';
  job_id: string;
  completed_files: number;
  total_files: number;
  status: string;
}

type RestoreEvent = RestoreProgressEvent | RestoreStateChangeEvent;

// SVG Icons
const FolderIcon = () => (
  <svg className="local-icon" viewBox="0 0 24 24" fill="currentColor">
    <path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z"/>
  </svg>
);

const FolderPlusIcon = () => (
  <svg className="local-icon-large" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5">
    <path d="M22 19a2 2 0 01-2 2H4a2 2 0 01-2-2V5a2 2 0 012-2h5l2 3h9a2 2 0 012 2z"/>
    <line x1="12" y1="11" x2="12" y2="17"/>
    <line x1="9" y1="14" x2="15" y2="14"/>
  </svg>
);

function Catalog() {
  const [stats, setStats] = useState<CatalogStats | null>(null);
  const [statsError, setStatsError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selectedFiles, setSelectedFiles] = useState<Set<string>>(new Set());
  const [selectedFilesInfo, setSelectedFilesInfo] = useState<{ size: number; hasEncrypted: boolean }>({ size: 0, hasEncrypted: false });

  // Restore destination state
  const [restoreDestination, setRestoreDestination] = useState('');
  const [restoreToOriginal, setRestoreToOriginal] = useState(true);
  const [restorePassphrase, setRestorePassphrase] = useState('');

  // T524: Restore progress state
  const [restoreProgress, setRestoreProgress] = useState<RestoreProgress | null>(null);

  // Clear catalog confirmation state
  const [showClearConfirm, setShowClearConfirm] = useState(false);
  const [clearing, setClearing] = useState(false);

  // Sync catalog state
  const [syncing, setSyncing] = useState(false);
  const [syncResult, setSyncResult] = useState<SyncResult | null>(null);
  const syncToastTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Browser refresh key
  const [browserRefreshKey, setBrowserRefreshKey] = useState(0);

  // Drag-drop state for local destination
  const [isDragging, setIsDragging] = useState(false);

  // Get share name from settings
  const [shareName, setShareName] = useState('Turnstile');

  // Cleanup sync toast timer on unmount
  useEffect(() => {
    return () => {
      if (syncToastTimerRef.current) {
        clearTimeout(syncToastTimerRef.current);
      }
    };
  }, []);

  // Load stats and share name on mount
  useEffect(() => {
    loadStats();
    loadShareName();
  }, []);

  // Handle drag-drop events for local destination folder
  useEffect(() => {
    let isMounted = true;
    let unlistenFn: (() => void) | null = null;

    const setupListener = async () => {
      try {
        const webview = getCurrentWebview();
        const unlisten = await webview.onDragDropEvent((event) => {
          if (!isMounted) return;

          if (event.payload.type === 'enter' || event.payload.type === 'over') {
            setIsDragging(true);
          } else if (event.payload.type === 'leave') {
            setIsDragging(false);
          } else if (event.payload.type === 'drop') {
            setIsDragging(false);
            const paths = event.payload.paths;
            if (paths.length === 1) {
              // Check if dropped path is a directory for local destination
              invoke<{ is_dir: boolean }>('get_file_info', { path: paths[0] })
                .then((info) => {
                  if (info.is_dir) {
                    setRestoreDestination(paths[0]);
                    setRestoreToOriginal(false);
                  }
                })
                .catch(console.error);
            }
          }
        });

        if (isMounted) {
          unlistenFn = unlisten;
        } else {
          unlisten();
        }
      } catch (err) {
        console.error('Failed to setup drag-drop listener:', err);
      }
    };

    setupListener();

    return () => {
      isMounted = false;
      if (unlistenFn) {
        unlistenFn();
      }
    };
  }, []);

  const loadShareName = async () => {
    try {
      const settings = await invoke<Record<string, string>>('get_settings');
      const mountPath = settings.smb_mount_path || '/Volumes/Turnstile';
      setShareName(mountPath.split('/').pop() || 'Turnstile');
    } catch {
      // Use default
    }
  };

  const loadStats = async () => {
    try {
      setStatsError(null);
      const catalogStats = await invoke<CatalogStats>('get_catalog_stats');
      setStats(catalogStats);
    } catch (err) {
      setStatsError('Failed to load catalog statistics');
      console.error('Failed to load catalog stats:', err);
    }
  };

  const clearCatalog = async () => {
    try {
      setClearing(true);
      const deleted = await invoke<number>('clear_catalog');
      console.log(`Cleared ${deleted} catalog entries`);
      setShowClearConfirm(false);
      await loadStats();
      setSelectedFiles(new Set());
      setBrowserRefreshKey(prev => prev + 1);
    } catch (err) {
      console.error('Failed to clear catalog:', err);
      setStatsError('Failed to clear catalog');
    } finally {
      setClearing(false);
    }
  };

  const syncCatalog = async () => {
    try {
      setSyncing(true);
      setSyncResult(null);
      if (syncToastTimerRef.current) {
        clearTimeout(syncToastTimerRef.current);
        syncToastTimerRef.current = null;
      }
      const result = await invoke<SyncResult>('sync_catalog');
      console.log(`Sync complete: checked=${result.checked}, removed=${result.removed}, kept=${result.kept}`);
      setSyncResult(result);
      await loadStats();
      if (result.removed > 0) {
        setSelectedFiles(new Set());
        setBrowserRefreshKey(prev => prev + 1);
      }
      syncToastTimerRef.current = setTimeout(() => {
        setSyncResult(null);
        syncToastTimerRef.current = null;
      }, 5000);
    } catch (err) {
      console.error('Failed to sync catalog:', err);
      setStatsError('Failed to sync catalog');
    } finally {
      setSyncing(false);
    }
  };

  // T524: Subscribe to restore progress events
  useEffect(() => {
    let isMounted = true;
    let unlistenFn: (() => void) | null = null;

    listen<RestoreEvent>('restore_event', (event) => {
      if (!isMounted) return;

      const payload = event.payload;
      if (payload.type === 'restore_progress') {
        setRestoreProgress((prev) =>
          prev
            ? {
                ...prev,
                bytes_transferred: payload.bytes_transferred,
                total_bytes: payload.total_bytes,
                current_file: payload.file_id,
              }
            : null
        );
      } else if (payload.type === 'restore_state_change') {
        setRestoreProgress((prev) =>
          prev
            ? {
                ...prev,
                completed_files: payload.completed_files,
                total_files: payload.total_files,
                status: payload.status as 'active' | 'complete' | 'failed',
              }
            : null
        );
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

  const toggleFileSelection = useCallback((fileId: string) => {
    setSelectedFiles((prev) => {
      const newSet = new Set(prev);
      if (newSet.has(fileId)) {
        newSet.delete(fileId);
      } else {
        newSet.add(fileId);
      }
      return newSet;
    });
  }, []);

  const selectMultipleFiles = useCallback((fileIds: string[]) => {
    setSelectedFiles((prev) => {
      const newSet = new Set(prev);
      fileIds.forEach(id => newSet.add(id));
      return newSet;
    });
  }, []);

  const clearSelection = () => {
    setSelectedFiles(new Set());
  };

  // Browse for local destination folder
  const handleBrowseDestination = useCallback(async () => {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: 'Select restore destination',
      });

      if (selected && typeof selected === 'string') {
        setRestoreDestination(selected);
        setRestoreToOriginal(false);
      }
    } catch (err) {
      console.error('Failed to open folder dialog:', err);
    }
  }, []);

  // Execute restore
  const handleRestore = async () => {
    if (selectedFiles.size === 0) return;

    const request: RestoreRequest = {
      file_ids: Array.from(selectedFiles),
      dest_path: restoreToOriginal ? '' : restoreDestination,
      passphrase: selectedFilesInfo.hasEncrypted && restorePassphrase ? restorePassphrase : undefined,
    };

    try {
      setLoading(true);
      setError(null);

      const jobId = await invoke<string>('restore_files', { request });

      setRestoreProgress({
        job_id: jobId,
        total_files: selectedFiles.size,
        completed_files: 0,
        current_file: '',
        bytes_transferred: 0,
        total_bytes: selectedFilesInfo.size,
        status: 'active',
      });

      clearSelection();
      setRestorePassphrase('');
    } catch (err) {
      setError(`Restore failed: ${err}`);
      console.error('Failed to restore files:', err);
    } finally {
      setLoading(false);
    }
  };

  const dismissRestoreProgress = () => {
    setRestoreProgress(null);
  };

  return (
    <div className="catalog-view view-temporal mode-backward">
      <div className="view-header">
        <div className="view-header-content">
          <h2 className="sator-etched"><img src="/revert.png" alt="Revert" className="header-text-img" /></h2>
          <p className="view-subtitle tactical-readout">Temporal Retrieval Protocol</p>
        </div>
        <TemporalIndicator direction="backward" compact />
      </div>

      {/* Stats bar */}
      {statsError && <div className="catalog-error">{statsError}</div>}
      {stats && (
        <div className="catalog-stats">
          <div className="stat">
            <span className="stat-value">{stats.total_files.toLocaleString()}</span>
            <span className="stat-label">Files</span>
          </div>
          <div className="stat">
            <span className="stat-value">{formatBytes(stats.total_bytes)}</span>
            <span className="stat-label">Total Size</span>
          </div>
          <div className="stat">
            <span className="stat-value">{stats.encrypted_files.toLocaleString()}</span>
            <span className="stat-label">Encrypted</span>
          </div>
          <div className="catalog-actions">
            <button
              className="sync-catalog-btn"
              onClick={syncCatalog}
              disabled={syncing}
              title="Remove entries for files that no longer exist on destination"
            >
              {syncing ? 'Syncing...' : 'Sync'}
            </button>
            <button
              className="clear-catalog-btn"
              onClick={() => setShowClearConfirm(true)}
              disabled={stats.total_files === 0}
              title="Clear all catalog entries"
            >
              Clear All
            </button>
          </div>
        </div>
      )}

      {/* Sync result toast */}
      {syncResult && (
        <div className="sync-result-toast">
          <span className="sync-result-icon">✓</span>
          <span>
            Checked {syncResult.checked.toLocaleString()} entries.
            {syncResult.removed > 0
              ? ` Removed ${syncResult.removed.toLocaleString()} orphaned.`
              : ' All files verified.'}
          </span>
          <button className="toast-close" onClick={() => setSyncResult(null)}>×</button>
        </div>
      )}

      {/* Clear catalog confirmation dialog */}
      {showClearConfirm && (
        <div className="modal-overlay">
          <div className="modal-dialog">
            <h3>Clear Catalog?</h3>
            <p>
              This will remove all {stats?.total_files.toLocaleString()} catalog entries.
              The actual files on the destination will not be deleted.
            </p>
            <p className="warning-text">
              This action cannot be undone. Files will need to be re-offloaded to appear in the catalog again.
            </p>
            <div className="modal-actions">
              <button
                className="btn-secondary"
                onClick={() => setShowClearConfirm(false)}
                disabled={clearing}
              >
                Cancel
              </button>
              <button
                className="btn-danger"
                onClick={clearCatalog}
                disabled={clearing}
              >
                {clearing ? 'Clearing...' : 'Clear All'}
              </button>
            </div>
          </div>
        </div>
      )}

      {error && <div className="catalog-error">{error}</div>}

      {/* T524: Restore progress banner */}
      {restoreProgress && (
        <div className={`restore-progress-banner ${restoreProgress.status}`}>
          <div className="restore-progress-info">
            <span className="restore-progress-title">
              {restoreProgress.status === 'active'
                ? 'Reverting files...'
                : restoreProgress.status === 'complete'
                  ? 'Revert complete!'
                  : 'Revert failed'}
            </span>
            <span className="restore-progress-detail">
              {restoreProgress.completed_files} / {restoreProgress.total_files} files
            </span>
          </div>
          <div className="restore-progress-bar-container">
            <div
              className="restore-progress-bar"
              style={{
                width: `${restoreProgress.total_bytes > 0 ? (restoreProgress.bytes_transferred / restoreProgress.total_bytes) * 100 : 0}%`,
              }}
            />
          </div>
          <div className="restore-progress-stats">
            <span>
              {formatBytes(restoreProgress.bytes_transferred)} / {formatBytes(restoreProgress.total_bytes)}
            </span>
            {restoreProgress.status !== 'active' && (
              <button className="btn btn-small" onClick={dismissRestoreProgress}>
                Dismiss
              </button>
            )}
          </div>
        </div>
      )}

      {/* Side-by-side layout */}
      <div className="revert-layout">
        {/* Left Panel - Browse Remote Files */}
        <div className="browse-panel">
          <h3 className="panel-title">Select Files from {shareName}</h3>
          <CatalogBrowser
            key={browserRefreshKey}
            selectedFiles={selectedFiles}
            onToggleSelection={toggleFileSelection}
            onSelectMultiple={selectMultipleFiles}
            onSelectionInfoChange={setSelectedFilesInfo}
            shareName={shareName}
          />
        </div>

        {/* Right Panel - Local Destination */}
        <div className="revert-panel">
          <h3 className="panel-title">Local Destination</h3>

          {/* Selection summary */}
          <div className="selection-summary">
            {selectedFiles.size > 0 ? (
              <>
                <span className="selection-count-large">{selectedFiles.size}</span>
                <span className="selection-label">file{selectedFiles.size !== 1 ? 's' : ''} selected</span>
                <button className="btn btn-text btn-small" onClick={clearSelection}>
                  Clear
                </button>
              </>
            ) : (
              <span className="selection-empty">Select files from the remote storage</span>
            )}
          </div>

          {/* Destination options */}
          <div className="destination-options">
            <label className={`destination-option ${restoreToOriginal ? 'selected' : ''}`}>
              <input
                type="radio"
                name="restore-dest"
                checked={restoreToOriginal}
                onChange={() => setRestoreToOriginal(true)}
              />
              <div className="option-content">
                <span className="option-title">Original Locations</span>
                <span className="option-desc">Restore files to their original paths</span>
              </div>
            </label>

            <label className={`destination-option ${!restoreToOriginal ? 'selected' : ''}`}>
              <input
                type="radio"
                name="restore-dest"
                checked={!restoreToOriginal}
                onChange={() => setRestoreToOriginal(false)}
              />
              <div className="option-content">
                <span className="option-title">Custom Folder</span>
                <span className="option-desc">Choose a different location</span>
              </div>
            </label>
          </div>

          {/* Custom destination drop zone / picker */}
          {!restoreToOriginal && (
            <div className="local-picker">
              <div
                className={`local-drop-zone ${isDragging ? 'drop-active' : ''} ${restoreDestination ? 'has-path' : ''}`}
                onClick={handleBrowseDestination}
                role="button"
                tabIndex={0}
                onKeyDown={(e) => e.key === 'Enter' && handleBrowseDestination()}
              >
                {restoreDestination ? (
                  <div className="local-selected">
                    <FolderIcon />
                    <span className="local-path">{restoreDestination}</span>
                    <button
                      className="local-clear"
                      onClick={(e) => {
                        e.stopPropagation();
                        setRestoreDestination('');
                      }}
                    >
                      ×
                    </button>
                  </div>
                ) : (
                  <div className="local-empty">
                    <FolderPlusIcon />
                    <span className="local-text">{isDragging ? 'Drop folder here' : 'Drop folder or click to browse'}</span>
                  </div>
                )}
              </div>
            </div>
          )}

          {/* Passphrase for encrypted files */}
          {selectedFilesInfo.hasEncrypted && (
            <div className="passphrase-section">
              <label htmlFor="restore-passphrase">Passphrase for Encrypted Files</label>
              <input
                id="restore-passphrase"
                type="password"
                value={restorePassphrase}
                onChange={(e) => setRestorePassphrase(e.target.value)}
                placeholder="Enter decryption passphrase"
                className="text-input"
                autoComplete="current-password"
              />
              <span className="input-hint">Required to decrypt selected encrypted files</span>
            </div>
          )}

          {/* Revert button */}
          <button
            className="btn btn-revert"
            onClick={handleRestore}
            disabled={
              selectedFiles.size === 0 ||
              loading ||
              (!restoreToOriginal && !restoreDestination.trim())
            }
          >
            <svg className="btn-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
              <path d="M3 12a9 9 0 109-9 9.75 9.75 0 00-6.74 2.74L3 8"/>
              <path d="M3 3v5h5"/>
            </svg>
            {loading ? 'Starting...' : `Revert ${selectedFiles.size > 0 ? selectedFiles.size : ''} File${selectedFiles.size !== 1 ? 's' : ''}`}
          </button>
        </div>
      </div>
    </div>
  );
}

export default Catalog;
