import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { formatBytes } from '../../utils/format';
import './RemoteBrowser.css';

interface DirectoryEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  modified: number | null;
}

interface DirectoryListing {
  path: string;
  parent: string | null;
  entries: DirectoryEntry[];
}

interface RemoteBrowserProps {
  onSelect: (path: string) => void;
  selectedPath: string | null;
}

function RemoteBrowser({ onSelect, selectedPath }: RemoteBrowserProps) {
  const [currentPath, setCurrentPath] = useState('/');
  const [listing, setListing] = useState<DirectoryListing | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [showNewFolderDialog, setShowNewFolderDialog] = useState(false);
  const [newFolderName, setNewFolderName] = useState('');
  const [creatingFolder, setCreatingFolder] = useState(false);

  const loadDirectory = useCallback(async (path: string) => {
    try {
      setLoading(true);
      setError(null);
      const result = await invoke<DirectoryListing>('list_remote_directory', { path });
      setListing(result);
      setCurrentPath(result.path);
    } catch (err) {
      setError(typeof err === 'string' ? err : 'Failed to load directory');
      setListing(null);
    } finally {
      setLoading(false);
    }
  }, []);

  // Load root on mount
  useEffect(() => {
    loadDirectory('/');
  }, [loadDirectory]);

  const handleNavigate = (entry: DirectoryEntry) => {
    if (entry.is_dir) {
      loadDirectory(entry.path);
    }
  };

  const handleGoUp = () => {
    if (listing?.parent !== null && listing?.parent !== undefined) {
      loadDirectory(listing.parent || '/');
    }
  };

  const handleSelectCurrent = () => {
    onSelect(currentPath);
  };

  const handleCreateFolder = async () => {
    if (!newFolderName.trim()) return;

    try {
      setCreatingFolder(true);
      const newPath = currentPath === '/'
        ? `/${newFolderName.trim()}`
        : `${currentPath}/${newFolderName.trim()}`;

      await invoke('create_remote_directory', { path: newPath });
      setNewFolderName('');
      setShowNewFolderDialog(false);
      // Reload to show new folder
      await loadDirectory(currentPath);
    } catch (err) {
      setError(typeof err === 'string' ? err : 'Failed to create folder');
    } finally {
      setCreatingFolder(false);
    }
  };

  const getBreadcrumbs = () => {
    if (currentPath === '/') return [{ name: 'Root', path: '/' }];

    const parts = currentPath.split('/').filter(Boolean);
    const crumbs = [{ name: 'Root', path: '/' }];

    let accPath = '';
    for (const part of parts) {
      accPath += '/' + part;
      crumbs.push({ name: part, path: accPath });
    }

    return crumbs;
  };

  const formatDate = (timestamp: number | null) => {
    if (!timestamp) return '—';
    const date = new Date(timestamp * 1000);
    return date.toLocaleDateString(undefined, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
    });
  };

  const isSelected = selectedPath === currentPath;

  return (
    <div className="remote-browser">
      {/* Breadcrumb navigation */}
      <div className="browser-breadcrumbs">
        {getBreadcrumbs().map((crumb, index, arr) => (
          <span key={crumb.path} className="breadcrumb-item">
            <button
              className="breadcrumb-link"
              onClick={() => loadDirectory(crumb.path)}
              disabled={crumb.path === currentPath}
            >
              {crumb.name}
            </button>
            {index < arr.length - 1 && <span className="breadcrumb-sep">/</span>}
          </span>
        ))}
      </div>

      {/* Toolbar */}
      <div className="browser-toolbar">
        <button
          className="btn btn-small"
          onClick={handleGoUp}
          disabled={listing?.parent === null || loading}
          title="Go to parent folder"
        >
          <span aria-hidden="true">^</span> Up
        </button>
        <button
          className="btn btn-small"
          onClick={() => loadDirectory(currentPath)}
          disabled={loading}
          title="Refresh"
        >
          Refresh
        </button>
        <button
          className="btn btn-small"
          onClick={() => setShowNewFolderDialog(true)}
          disabled={loading}
          title="Create new folder"
        >
          + New Folder
        </button>
        <div className="toolbar-spacer" />
        <button
          className={`btn btn-small ${isSelected ? 'btn-selected' : 'btn-primary'}`}
          onClick={handleSelectCurrent}
          disabled={loading}
        >
          {isSelected ? 'Selected' : 'Select This Folder'}
        </button>
      </div>

      {/* Error message */}
      {error && (
        <div className="browser-error" role="alert">
          <span>{error}</span>
          <button onClick={() => setError(null)} aria-label="Dismiss">x</button>
        </div>
      )}

      {/* Directory listing */}
      <div className="browser-content">
        {loading && (
          <div className="browser-loading">Loading...</div>
        )}

        {!loading && listing && listing.entries.length === 0 && (
          <div className="browser-empty">
            <p>This folder is empty</p>
            <p className="browser-empty-hint">Create a new folder or select this location</p>
          </div>
        )}

        {!loading && listing && listing.entries.length > 0 && (
          <div className="browser-list">
            {listing.entries.filter(e => e.is_dir).map((entry) => (
              <div
                key={entry.path}
                className="browser-entry browser-entry-dir"
                onClick={() => handleNavigate(entry)}
                onKeyDown={(e) => e.key === 'Enter' && handleNavigate(entry)}
                role="button"
                tabIndex={0}
              >
                <span className="entry-icon" aria-hidden="true">📁</span>
                <span className="entry-name">{entry.name}</span>
                <span className="entry-meta">{formatDate(entry.modified)}</span>
                <span className="entry-action" aria-hidden="true">→</span>
              </div>
            ))}

            {/* Show files (non-clickable, just for context) */}
            {listing.entries.filter(e => !e.is_dir).map((entry) => (
              <div
                key={entry.path}
                className="browser-entry browser-entry-file"
              >
                <span className="entry-icon" aria-hidden="true">📄</span>
                <span className="entry-name">{entry.name}</span>
                <span className="entry-size">{formatBytes(entry.size)}</span>
                <span className="entry-meta">{formatDate(entry.modified)}</span>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Current selection indicator */}
      {selectedPath && (
        <div className="browser-selection">
          <span className="selection-label">Selected destination:</span>
          <span className="selection-path">{selectedPath}</span>
        </div>
      )}

      {/* New Folder Dialog */}
      {showNewFolderDialog && (
        <div className="dialog-overlay" onClick={() => setShowNewFolderDialog(false)}>
          <div
            className="dialog dialog-small"
            onClick={(e) => e.stopPropagation()}
            role="dialog"
            aria-modal="true"
            aria-labelledby="new-folder-title"
          >
            <h3 id="new-folder-title">New Folder</h3>
            <div className="dialog-form">
              <div className="form-group">
                <label htmlFor="folder-name">Folder Name</label>
                <input
                  id="folder-name"
                  type="text"
                  value={newFolderName}
                  onChange={(e) => setNewFolderName(e.target.value)}
                  placeholder="Enter folder name"
                  autoFocus
                  onKeyDown={(e) => e.key === 'Enter' && handleCreateFolder()}
                />
              </div>
              <p className="form-hint">
                Will be created in: {currentPath}
              </p>
            </div>
            <div className="dialog-actions">
              <button
                className="btn btn-secondary"
                onClick={() => setShowNewFolderDialog(false)}
              >
                Cancel
              </button>
              <button
                className="btn btn-primary"
                onClick={handleCreateFolder}
                disabled={!newFolderName.trim() || creatingFolder}
              >
                {creatingFolder ? 'Creating...' : 'Create'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export default RemoteBrowser;
