import { useState, useEffect, useMemo, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { formatBytes, formatDate } from '../../utils/format';
import './CatalogTreeView.css';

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

// Tree node structure
interface TreeNode {
  name: string;
  path: string;
  isDirectory: boolean;
  children: Map<string, TreeNode>;
  files: CatalogEntry[];
  totalSize: number;
  totalFiles: number;
}

interface CatalogTreeViewProps {
  selectedFiles: Set<string>;
  onToggleSelection: (fileId: string) => void;
  onSelectAll: (fileIds: string[]) => void;
}

// Build tree structure from flat list of catalog entries
function buildTree(entries: CatalogEntry[]): TreeNode {
  const root: TreeNode = {
    name: '/',
    path: '/',
    isDirectory: true,
    children: new Map(),
    files: [],
    totalSize: 0,
    totalFiles: 0,
  };

  for (const entry of entries) {
    const pathParts = entry.source_path.split('/').filter(Boolean);
    let current = root;

    // Navigate/create directory nodes
    for (let i = 0; i < pathParts.length - 1; i++) {
      const part = pathParts[i];
      if (!current.children.has(part)) {
        current.children.set(part, {
          name: part,
          path: '/' + pathParts.slice(0, i + 1).join('/'),
          isDirectory: true,
          children: new Map(),
          files: [],
          totalSize: 0,
          totalFiles: 0,
        });
      }
      current = current.children.get(part)!;
    }

    // Add file to current directory
    current.files.push(entry);

    // Update sizes up the tree
    let updateNode: TreeNode | null = root;
    for (let i = 0; i < pathParts.length - 1; i++) {
      updateNode!.totalSize += entry.size_bytes;
      updateNode!.totalFiles += 1;
      updateNode = updateNode!.children.get(pathParts[i]) || null;
    }
    if (updateNode) {
      updateNode.totalSize += entry.size_bytes;
      updateNode.totalFiles += 1;
    }
  }

  return root;
}

// Get all file IDs under a node recursively
function getAllFileIds(node: TreeNode): string[] {
  const ids: string[] = node.files.map((f) => f.file_id);
  for (const child of node.children.values()) {
    ids.push(...getAllFileIds(child));
  }
  return ids;
}

// Tree node component
function TreeNodeComponent({
  node,
  depth,
  expandedPaths,
  onToggleExpand,
  selectedFiles,
  onToggleSelection,
  onSelectAll,
}: {
  node: TreeNode;
  depth: number;
  expandedPaths: Set<string>;
  onToggleExpand: (path: string) => void;
  selectedFiles: Set<string>;
  onToggleSelection: (fileId: string) => void;
  onSelectAll: (fileIds: string[]) => void;
}) {
  const isExpanded = expandedPaths.has(node.path);
  const hasContent = node.children.size > 0 || node.files.length > 0;

  // Sort children: directories first, then alphabetically
  const sortedChildren = useMemo(() => {
    return Array.from(node.children.values()).sort((a, b) => a.name.localeCompare(b.name));
  }, [node.children]);

  // Sort files alphabetically
  const sortedFiles = useMemo(() => {
    return [...node.files].sort((a, b) => {
      const nameA = a.original_filename || a.source_path.split('/').pop() || '';
      const nameB = b.original_filename || b.source_path.split('/').pop() || '';
      return nameA.localeCompare(nameB);
    });
  }, [node.files]);

  // Check if all files under this node are selected
  const allFileIds = useMemo(() => getAllFileIds(node), [node]);
  const allSelected = allFileIds.length > 0 && allFileIds.every((id) => selectedFiles.has(id));
  const someSelected = allFileIds.some((id) => selectedFiles.has(id)) && !allSelected;

  const handleDirSelect = useCallback(() => {
    if (allSelected) {
      // Deselect all under this node
      allFileIds.forEach((id) => {
        if (selectedFiles.has(id)) {
          onToggleSelection(id);
        }
      });
    } else {
      // Select all under this node
      onSelectAll(allFileIds);
    }
  }, [allSelected, allFileIds, selectedFiles, onToggleSelection, onSelectAll]);

  if (!hasContent) return null;

  return (
    <div className="tree-node" style={{ '--depth': depth } as React.CSSProperties}>
      {/* Directory row */}
      <div className="tree-row tree-dir" onClick={() => onToggleExpand(node.path)}>
        <span className="tree-expand-icon">{isExpanded ? '▼' : '▶'}</span>
        <span className="tree-checkbox-container" onClick={(e) => e.stopPropagation()}>
          <input
            type="checkbox"
            checked={allSelected}
            ref={(el) => {
              if (el) el.indeterminate = someSelected;
            }}
            onChange={handleDirSelect}
          />
        </span>
        <span className="tree-icon">📁</span>
        <span className="tree-name">{node.name}</span>
        <span className="tree-meta">
          {node.totalFiles} file{node.totalFiles !== 1 ? 's' : ''} • {formatBytes(node.totalSize)}
        </span>
      </div>

      {/* Expanded content */}
      {isExpanded && (
        <div className="tree-children">
          {/* Subdirectories */}
          {sortedChildren.map((child) => (
            <TreeNodeComponent
              key={child.path}
              node={child}
              depth={depth + 1}
              expandedPaths={expandedPaths}
              onToggleExpand={onToggleExpand}
              selectedFiles={selectedFiles}
              onToggleSelection={onToggleSelection}
              onSelectAll={onSelectAll}
            />
          ))}

          {/* Files in this directory */}
          {sortedFiles.map((file) => (
            <div
              key={file.file_id}
              className={`tree-row tree-file ${selectedFiles.has(file.file_id) ? 'selected' : ''}`}
              style={{ '--depth': depth + 1 } as React.CSSProperties}
              onClick={() => onToggleSelection(file.file_id)}
            >
              <span className="tree-expand-icon" /> {/* Spacer */}
              <span className="tree-checkbox-container" onClick={(e) => e.stopPropagation()}>
                <input
                  type="checkbox"
                  checked={selectedFiles.has(file.file_id)}
                  onChange={() => onToggleSelection(file.file_id)}
                />
              </span>
              <span className="tree-icon">{file.is_encrypted ? '🔒' : '📄'}</span>
              <span className="tree-name">
                {file.original_filename || file.source_path.split('/').pop()}
              </span>
              <span className="tree-meta">
                {formatBytes(file.size_bytes)} • {formatDate(file.offloaded_at)}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function CatalogTreeView({ selectedFiles, onToggleSelection, onSelectAll }: CatalogTreeViewProps) {
  const [entries, setEntries] = useState<CatalogEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [expandedPaths, setExpandedPaths] = useState<Set<string>>(new Set(['/']));

  // Load all catalog files
  useEffect(() => {
    async function loadFiles() {
      try {
        setLoading(true);
        setError(null);
        const files = await invoke<CatalogEntry[]>('list_catalog_files', { limit: 10000 });
        setEntries(files);

        // Auto-expand first level directories
        const firstLevel = new Set<string>(['/']);
        files.forEach((f) => {
          const parts = f.source_path.split('/').filter(Boolean);
          if (parts.length > 0) {
            firstLevel.add('/' + parts[0]);
          }
        });
        setExpandedPaths(firstLevel);
      } catch (err) {
        setError(`Failed to load catalog: ${err}`);
        console.error('Failed to load catalog files:', err);
      } finally {
        setLoading(false);
      }
    }

    loadFiles();
  }, []);

  // Build tree structure
  const tree = useMemo(() => buildTree(entries), [entries]);

  // Toggle expand/collapse
  const handleToggleExpand = useCallback((path: string) => {
    setExpandedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) {
        next.delete(path);
      } else {
        next.add(path);
      }
      return next;
    });
  }, []);

  // Expand all directories
  const expandAll = useCallback(() => {
    const allPaths = new Set<string>(['/']);
    entries.forEach((entry) => {
      const parts = entry.source_path.split('/').filter(Boolean);
      for (let i = 0; i < parts.length - 1; i++) {
        allPaths.add('/' + parts.slice(0, i + 1).join('/'));
      }
    });
    setExpandedPaths(allPaths);
  }, [entries]);

  // Collapse all directories
  const collapseAll = useCallback(() => {
    setExpandedPaths(new Set(['/']));
  }, []);

  if (loading) {
    return (
      <div className="tree-loading">
        <span>Loading catalog...</span>
      </div>
    );
  }

  if (error) {
    return <div className="tree-error">{error}</div>;
  }

  if (entries.length === 0) {
    return (
      <div className="tree-empty">
        <p>No files in catalog</p>
        <p className="tree-empty-hint">Files will appear here after offloading</p>
      </div>
    );
  }

  return (
    <div className="catalog-tree-view">
      <div className="tree-toolbar">
        <button className="btn btn-text" onClick={expandAll}>
          Expand All
        </button>
        <button className="btn btn-text" onClick={collapseAll}>
          Collapse All
        </button>
      </div>
      <div className="tree-container">
        {/* Render root's children (skip root itself) */}
        {Array.from(tree.children.values())
          .sort((a, b) => a.name.localeCompare(b.name))
          .map((child) => (
            <TreeNodeComponent
              key={child.path}
              node={child}
              depth={0}
              expandedPaths={expandedPaths}
              onToggleExpand={handleToggleExpand}
              selectedFiles={selectedFiles}
              onToggleSelection={onToggleSelection}
              onSelectAll={onSelectAll}
            />
          ))}
        {/* Root files (if any at root level) */}
        {tree.files.map((file) => (
          <div
            key={file.file_id}
            className={`tree-row tree-file ${selectedFiles.has(file.file_id) ? 'selected' : ''}`}
            onClick={() => onToggleSelection(file.file_id)}
          >
            <span className="tree-expand-icon" />
            <span className="tree-checkbox-container" onClick={(e) => e.stopPropagation()}>
              <input
                type="checkbox"
                checked={selectedFiles.has(file.file_id)}
                onChange={() => onToggleSelection(file.file_id)}
              />
            </span>
            <span className="tree-icon">{file.is_encrypted ? '🔒' : '📄'}</span>
            <span className="tree-name">
              {file.original_filename || file.source_path.split('/').pop()}
            </span>
            <span className="tree-meta">
              {formatBytes(file.size_bytes)} • {formatDate(file.offloaded_at)}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}

export default CatalogTreeView;
