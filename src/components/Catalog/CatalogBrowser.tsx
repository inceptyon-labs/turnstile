import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { formatBytes } from '../../utils/format';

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

interface SelectedFilesInfo {
  size: number;
  hasEncrypted: boolean;
}

interface CatalogBrowserProps {
  selectedFiles: Set<string>;
  onToggleSelection: (fileId: string) => void;
  onSelectMultiple: (fileIds: string[]) => void;
  onSelectionInfoChange?: (info: SelectedFilesInfo) => void;
  shareName?: string;
}

// SVG Icons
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

const LockIcon = () => (
  <svg className="encrypted-icon" viewBox="0 0 24 24" fill="currentColor" width="12" height="12">
    <path d="M18 8h-1V6c0-2.76-2.24-5-5-5S7 3.24 7 6v2H6c-1.1 0-2 .9-2 2v10c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2V10c0-1.1-.9-2-2-2zm-6 9c-1.1 0-2-.9-2-2s.9-2 2-2 2 .9 2 2-.9 2-2 2zm3.1-9H8.9V6c0-1.71 1.39-3.1 3.1-3.1 1.71 0 3.1 1.39 3.1 3.1v2z"/>
  </svg>
);

function CatalogBrowser({ selectedFiles, onToggleSelection, onSelectMultiple, onSelectionInfoChange, shareName = 'Turnstile' }: CatalogBrowserProps) {
  const [currentPath, setCurrentPath] = useState('/');
  const [listing, setListing] = useState<DirectoryListing | null>(null);
  const [catalogEntries, setCatalogEntries] = useState<Map<string, CatalogEntry>>(new Map());
  const [allCatalogEntries, setAllCatalogEntries] = useState<Map<string, CatalogEntry>>(new Map());
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  // Report selection info changes to parent
  useEffect(() => {
    if (!onSelectionInfoChange) return;

    let totalSize = 0;
    let hasEncrypted = false;

    selectedFiles.forEach(fileId => {
      const entry = allCatalogEntries.get(fileId);
      if (entry) {
        totalSize += entry.size_bytes;
        if (entry.is_encrypted) hasEncrypted = true;
      }
    });

    onSelectionInfoChange({ size: totalSize, hasEncrypted });
  }, [selectedFiles, allCatalogEntries, onSelectionInfoChange]);

  // Load directory listing from remote
  const loadDirectory = useCallback(async (path: string) => {
    try {
      setLoading(true);
      setError(null);
      const result = await invoke<DirectoryListing>('list_remote_directory', { path });
      setListing(result);
      setCurrentPath(result.path);

      // Load catalog entries for files in this directory
      const filePaths = result.entries
        .filter(e => !e.is_dir)
        .map(e => e.path);

      if (filePaths.length > 0) {
        try {
          const entries = await invoke<CatalogEntry[]>('get_catalog_entries_by_dest_paths', { paths: filePaths });
          const entryMap = new Map<string, CatalogEntry>();
          entries.forEach(entry => {
            entryMap.set(entry.dest_path, entry);
          });
          setCatalogEntries(entryMap);
          // Also accumulate into allCatalogEntries for tracking selection info
          setAllCatalogEntries(prev => {
            const next = new Map(prev);
            entries.forEach(entry => {
              next.set(entry.file_id, entry);
            });
            return next;
          });
        } catch {
          // Command might not exist yet, that's ok
          setCatalogEntries(new Map());
        }
      } else {
        setCatalogEntries(new Map());
      }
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

  const handleSelectAll = () => {
    const selectableFiles = listing?.entries
      .filter(e => !e.is_dir && catalogEntries.has(e.path))
      .map(e => catalogEntries.get(e.path)!.file_id) || [];
    onSelectMultiple(selectableFiles);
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

  const directories = listing?.entries.filter(e => e.is_dir) || [];
  const files = listing?.entries.filter(e => !e.is_dir) || [];
  const catalogFiles = files.filter(f => catalogEntries.has(f.path));
  const nonCatalogFiles = files.filter(f => !catalogEntries.has(f.path));

  return (
    <div className="catalog-browser">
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
        <div className="toolbar-spacer" />
        {catalogFiles.length > 0 && (
          <button
            className="browser-btn"
            onClick={handleSelectAll}
            title="Select all catalog files in this folder"
          >
            Select All ({catalogFiles.length})
          </button>
        )}
      </div>

      {/* Error message */}
      {error && (
        <div className="browser-error" role="alert">
          <span>{error}</span>
          <button onClick={() => setError(null)} aria-label="Dismiss">×</button>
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
          </div>
        )}

        {!loading && listing && listing.entries.length > 0 && (
          <div className="browser-list">
            {/* Directories */}
            {directories.map((entry) => (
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

            {/* Catalog files (selectable) */}
            {catalogFiles.map((entry) => {
              const catalogEntry = catalogEntries.get(entry.path)!;
              const isSelected = selectedFiles.has(catalogEntry.file_id);
              return (
                <div
                  key={entry.path}
                  className={`browser-entry browser-entry-file catalog-file ${isSelected ? 'selected' : ''}`}
                  onClick={() => onToggleSelection(catalogEntry.file_id)}
                  role="button"
                  tabIndex={0}
                >
                  <input
                    type="checkbox"
                    checked={isSelected}
                    onChange={() => onToggleSelection(catalogEntry.file_id)}
                    onClick={(e) => e.stopPropagation()}
                    className="file-checkbox"
                  />
                  <span className="entry-icon" aria-hidden="true"><FileIcon /></span>
                  <span className="entry-name">
                    {entry.name}
                    {catalogEntry.is_encrypted && <LockIcon />}
                  </span>
                  <span className="entry-size">{formatBytes(entry.size)}</span>
                  <span className="entry-meta">{formatDate(entry.modified)}</span>
                </div>
              );
            })}

            {/* Non-catalog files (greyed out) */}
            {nonCatalogFiles.map((entry) => (
              <div
                key={entry.path}
                className="browser-entry browser-entry-file not-in-catalog"
                title="Not in catalog"
              >
                <span className="entry-checkbox-placeholder" />
                <span className="entry-icon" aria-hidden="true"><FileIcon /></span>
                <span className="entry-name">{entry.name}</span>
                <span className="entry-size">{formatBytes(entry.size)}</span>
                <span className="entry-meta">{formatDate(entry.modified)}</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

export default CatalogBrowser;
