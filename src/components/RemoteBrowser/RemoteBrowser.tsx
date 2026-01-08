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
  shareName?: string;
}

// SVG Icons for better visual consistency
const FolderIcon = () => (
  <svg className="entry-icon-svg" viewBox="0 0 24 24" fill="currentColor">
    <path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z"/>
  </svg>
);

const FileIcon = () => (
  <svg className="entry-icon-svg" viewBox="0 0 24 24" fill="currentColor">
    <path d="M14 2H6c-1.1 0-2 .9-2 2v16c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2V8l-6-6zm-1 7V3.5L18.5 9H13z"/>
  </svg>
);

const ChevronUpIcon = () => (
  <svg className="btn-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
    <path d="M18 15l-6-6-6 6"/>
  </svg>
);

const RefreshIcon = () => (
  <svg className="btn-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
    <path d="M23 4v6h-6M1 20v-6h6"/>
    <path d="M3.51 9a9 9 0 0114.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0020.49 15"/>
  </svg>
);

const FolderPlusIcon = () => (
  <svg className="btn-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
    <path d="M22 19a2 2 0 01-2 2H4a2 2 0 01-2-2V5a2 2 0 012-2h5l2 3h9a2 2 0 012 2z"/>
    <line x1="12" y1="11" x2="12" y2="17"/>
    <line x1="9" y1="14" x2="15" y2="14"/>
  </svg>
);

const CheckIcon = () => (
  <svg className="btn-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5">
    <polyline points="20 6 9 17 4 12"/>
  </svg>
);

function RemoteBrowser({ onSelect, selectedPath, shareName = 'Turnstile' }: RemoteBrowserProps) {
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
    if (currentPath === '/') return [{ name: shareName, path: '/' }];

    const parts = currentPath.split('/').filter(Boolean);
    const crumbs = [{ name: shareName, path: '/' }];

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
          className="browser-btn"
          onClick={handleGoUp}
          disabled={listing?.parent === null || loading}
          title="Go to parent folder"
        >
          <ChevronUpIcon />
        </button>
        <button
          className="browser-btn"
          onClick={() => loadDirectory(currentPath)}
          disabled={loading}
          title="Refresh"
        >
          <RefreshIcon />
        </button>
        <button
          className="browser-btn"
          onClick={() => setShowNewFolderDialog(true)}
          disabled={loading}
          title="Create new folder"
        >
          <FolderPlusIcon />
        </button>
        <div className="toolbar-spacer" />
        <button
          className={`browser-btn browser-btn-select ${isSelected ? 'browser-btn-selected' : ''}`}
          onClick={handleSelectCurrent}
          disabled={loading}
        >
          {isSelected ? <><CheckIcon /> Selected</> : 'Select'}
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
                <span className="entry-icon" aria-hidden="true"><FolderIcon /></span>
                <span className="entry-name">{entry.name}</span>
                <span className="entry-meta">{formatDate(entry.modified)}</span>
                <span className="entry-action" aria-hidden="true">›</span>
              </div>
            ))}

            {/* Show files (non-clickable, just for context) */}
            {listing.entries.filter(e => !e.is_dir).map((entry) => (
              <div
                key={entry.path}
                className="browser-entry browser-entry-file"
              >
                <span className="entry-icon" aria-hidden="true"><FileIcon /></span>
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
