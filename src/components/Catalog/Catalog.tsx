import { useState, useEffect, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { formatBytes, formatDate, getFilename } from '../../utils/format';
import { TemporalIndicator } from '../TemporalIndicator';
import CatalogTreeView from './CatalogTreeView';
import './Catalog.css';

type ViewMode = 'search' | 'tree';

// Match backend CatalogEntry struct
interface CatalogEntry {
  file_id: string;
  source_path: string;
  dest_path: string;
  checksum: string;
  size_bytes: number;
  offloaded_at: number;
  is_encrypted: boolean;
  original_filename: string | null;
}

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

function Catalog() {
  const [viewMode, setViewMode] = useState<ViewMode>('tree');
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<CatalogEntry[]>([]);
  const [stats, setStats] = useState<CatalogStats | null>(null);
  const [statsError, setStatsError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selectedFiles, setSelectedFiles] = useState<Set<string>>(new Set());

  // T523: Restore destination picker state
  const [showRestoreDialog, setShowRestoreDialog] = useState(false);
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

  // Tree view refresh key - increment to force re-render
  const [treeRefreshKey, setTreeRefreshKey] = useState(0);

  // Cleanup sync toast timer on unmount
  useEffect(() => {
    return () => {
      if (syncToastTimerRef.current) {
        clearTimeout(syncToastTimerRef.current);
      }
    };
  }, []);

  // Load stats on mount
  useEffect(() => {
    loadStats();
  }, []);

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
      // Reload stats to reflect empty catalog
      await loadStats();
      // Clear any search results
      setResults([]);
      setSelectedFiles(new Set());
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
      // Clear any existing timer
      if (syncToastTimerRef.current) {
        clearTimeout(syncToastTimerRef.current);
        syncToastTimerRef.current = null;
      }
      const result = await invoke<SyncResult>('sync_catalog');
      console.log(`Sync complete: checked=${result.checked}, removed=${result.removed}, kept=${result.kept}`);
      setSyncResult(result);
      // Reload stats to reflect changes
      await loadStats();
      // Clear search results and refresh tree view if any entries were removed
      if (result.removed > 0) {
        setResults([]);
        setSelectedFiles(new Set());
        // Increment refresh key to force tree view to reload
        setTreeRefreshKey((prev) => prev + 1);
      }
      // Auto-hide result after 5 seconds (tracked via ref for cleanup)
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

  // Debounced search with cancellation to prevent race conditions
  useEffect(() => {
    if (!query.trim()) {
      setResults([]);
      setError(null);
      return;
    }

    let cancelled = false;

    const timer = setTimeout(async () => {
      try {
        setLoading(true);
        setError(null);
        const searchResults = await invoke<CatalogEntry[]>('search_catalog', { query: query.trim() });
        if (!cancelled) {
          setResults(searchResults);
        }
      } catch (err) {
        if (!cancelled) {
          setError(`Search failed: ${err}`);
          console.error('Failed to search catalog:', err);
        }
      } finally {
        if (!cancelled) {
          setLoading(false);
        }
      }
    }, 300);

    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [query]);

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

  const toggleFileSelection = (fileId: string) => {
    setSelectedFiles((prev) => {
      const newSet = new Set(prev);
      if (newSet.has(fileId)) {
        newSet.delete(fileId);
      } else {
        newSet.add(fileId);
      }
      return newSet;
    });
  };

  const selectAll = () => {
    setSelectedFiles(new Set(results.map((r) => r.file_id)));
  };

  // T503: Select all files from a list of IDs (for tree view)
  const selectAllFromIds = useCallback((fileIds: string[]) => {
    setSelectedFiles((prev) => {
      const next = new Set(prev);
      fileIds.forEach((id) => next.add(id));
      return next;
    });
  }, []);

  const clearSelection = () => {
    setSelectedFiles(new Set());
  };

  // T523: Check if selected files include encrypted ones
  const hasEncryptedFiles = useCallback(() => {
    return results.some((r) => selectedFiles.has(r.file_id) && r.is_encrypted);
  }, [results, selectedFiles]);

  // T523: Open restore dialog
  const openRestoreDialog = () => {
    setRestoreToOriginal(true);
    setRestoreDestination('');
    setRestorePassphrase('');
    setShowRestoreDialog(true);
  };

  // T523: Browse for destination folder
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

  // T523/T524: Execute restore with selected options
  const handleRestore = async () => {
    if (selectedFiles.size === 0) return;

    const request: RestoreRequest = {
      file_ids: Array.from(selectedFiles),
      dest_path: restoreToOriginal ? '' : restoreDestination,
      passphrase: hasEncryptedFiles() && restorePassphrase ? restorePassphrase : undefined,
    };

    try {
      setLoading(true);
      setError(null);

      // Initialize progress tracking
      const totalBytes = results
        .filter((r) => selectedFiles.has(r.file_id))
        .reduce((sum, r) => sum + r.size_bytes, 0);

      const jobId = await invoke<string>('restore_files', { request });

      // Set initial progress state
      setRestoreProgress({
        job_id: jobId,
        total_files: selectedFiles.size,
        completed_files: 0,
        current_file: '',
        bytes_transferred: 0,
        total_bytes: totalBytes,
        status: 'active',
      });

      setShowRestoreDialog(false);
      clearSelection();
      setRestorePassphrase(''); // Clear sensitive data
    } catch (err) {
      setError(`Restore failed: ${err}`);
      console.error('Failed to restore files:', err);
    } finally {
      setLoading(false);
    }
  };

  // T524: Dismiss restore progress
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

      {/* T503: View mode tabs */}
      <div className="view-mode-tabs">
        <button
          className={`view-mode-tab ${viewMode === 'tree' ? 'active' : ''}`}
          onClick={() => setViewMode('tree')}
        >
          Browse
        </button>
        <button
          className={`view-mode-tab ${viewMode === 'search' ? 'active' : ''}`}
          onClick={() => setViewMode('search')}
        >
          Search
        </button>
      </div>

      {/* Search bar (only in search mode) */}
      {viewMode === 'search' && (
        <div className="search-bar">
          <input
            type="text"
            placeholder="Search files by name or path..."
            className="search-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            aria-label="Search files"
          />
          {loading && <span className="search-loading">Searching...</span>}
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

      {/* Selection actions */}
      {selectedFiles.size > 0 && (
        <div className="selection-bar">
          <span className="selection-count">{selectedFiles.size} file(s) selected</span>
          <div className="selection-actions">
            <button className="btn btn-small btn-secondary" onClick={clearSelection}>
              Clear
            </button>
            <button className="btn btn-small btn-primary" onClick={openRestoreDialog} disabled={loading}>
              Revert Selected
            </button>
          </div>
        </div>
      )}

      {/* T503: Conditional content based on view mode */}
      {viewMode === 'tree' ? (
        <CatalogTreeView
          key={treeRefreshKey}
          selectedFiles={selectedFiles}
          onToggleSelection={toggleFileSelection}
          onSelectAll={selectAllFromIds}
        />
      ) : (
        <div className="catalog-content">
          {results.length === 0 ? (
            <div className="catalog-empty">
              {query.trim() ? (
                <>
                  <p>No files found</p>
                  <p className="catalog-empty-hint">Try a different search term</p>
                </>
              ) : (
                <>
                  <p>Enter a search term</p>
                  <p className="catalog-empty-hint">Search for files by name or path</p>
                </>
              )}
            </div>
          ) : (
            <>
              <div className="catalog-results-header">
                <span>{results.length} result(s)</span>
                <button className="btn btn-text" onClick={selectAll}>
                  Select All
                </button>
              </div>
              <div className="catalog-list">
                {results.map((entry) => (
                  <div
                    key={entry.file_id}
                    className={`catalog-item ${selectedFiles.has(entry.file_id) ? 'selected' : ''}`}
                    onClick={() => toggleFileSelection(entry.file_id)}
                  >
                    <div className="catalog-item-checkbox">
                      <input
                        type="checkbox"
                        checked={selectedFiles.has(entry.file_id)}
                        onClick={(e) => e.stopPropagation()}
                        onChange={() => toggleFileSelection(entry.file_id)}
                      />
                    </div>
                    <div className="catalog-item-info">
                      <div className="catalog-item-name">
                        {entry.original_filename || getFilename(entry.source_path)}
                        {entry.is_encrypted && <span className="encrypted-badge" aria-label="Encrypted">🔒</span>}
                      </div>
                      <div className="catalog-item-path">{entry.source_path}</div>
                    </div>
                    <div className="catalog-item-meta">
                      <span className="catalog-item-size">{formatBytes(entry.size_bytes)}</span>
                      <span className="catalog-item-date">{formatDate(entry.offloaded_at)}</span>
                    </div>
                  </div>
                ))}
              </div>
            </>
          )}
        </div>
      )}

      {/* T523: Restore destination picker dialog */}
      {showRestoreDialog && (
        <div className="dialog-overlay" onClick={() => setShowRestoreDialog(false)}>
          <div className="dialog restore-dialog" onClick={(e) => e.stopPropagation()}>
            <h3>Revert Files</h3>
            <p className="dialog-subtitle">
              {selectedFiles.size} file{selectedFiles.size !== 1 ? 's' : ''} selected
            </p>

            <div className="dialog-form">
              <div className="form-group">
                <label>Destination</label>
                <div className="radio-group vertical">
                  <label className="radio-label">
                    <input
                      type="radio"
                      name="restore-dest"
                      checked={restoreToOriginal}
                      onChange={() => setRestoreToOriginal(true)}
                    />
                    <span>Original location</span>
                    <span className="radio-hint">Restore to original paths</span>
                  </label>
                  <label className="radio-label">
                    <input
                      type="radio"
                      name="restore-dest"
                      checked={!restoreToOriginal}
                      onChange={() => setRestoreToOriginal(false)}
                    />
                    <span>Custom folder</span>
                    <span className="radio-hint">Choose a different location</span>
                  </label>
                </div>
              </div>

              {!restoreToOriginal && (
                <div className="form-group">
                  <label>Folder Path</label>
                  <div className="input-with-button">
                    <input
                      type="text"
                      value={restoreDestination}
                      onChange={(e) => setRestoreDestination(e.target.value)}
                      placeholder="/path/to/restore"
                      className="text-input"
                    />
                    <button className="btn btn-secondary" onClick={handleBrowseDestination}>
                      Browse
                    </button>
                  </div>
                </div>
              )}

              {hasEncryptedFiles() && (
                <div className="form-group encryption-note">
                  <label>Passphrase for Encrypted Files</label>
                  <input
                    type="password"
                    value={restorePassphrase}
                    onChange={(e) => setRestorePassphrase(e.target.value)}
                    placeholder="Enter passphrase for decryption"
                    className="text-input"
                    autoComplete="current-password"
                  />
                  <span className="input-hint">
                    Some selected files are encrypted. Enter the passphrase to decrypt them.
                  </span>
                </div>
              )}
            </div>

            <div className="dialog-actions">
              <button className="btn btn-secondary" onClick={() => setShowRestoreDialog(false)}>
                Cancel
              </button>
              <button
                className="btn btn-primary"
                onClick={handleRestore}
                disabled={loading || (!restoreToOriginal && !restoreDestination.trim())}
              >
                {loading ? 'Starting...' : 'Start Revert'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export default Catalog;
