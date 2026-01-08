-- Catalog files table with FTS5 for search

CREATE TABLE IF NOT EXISTS catalog_files (
    file_id TEXT PRIMARY KEY,
    source_path TEXT NOT NULL,
    dest_path TEXT NOT NULL,
    checksum TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    offloaded_at INTEGER NOT NULL,
    is_encrypted INTEGER NOT NULL DEFAULT 0,
    original_filename TEXT,
    device_id TEXT NOT NULL,
    backend_used TEXT NOT NULL CHECK (backend_used IN ('smb', 'http'))
);

CREATE INDEX IF NOT EXISTS idx_catalog_checksum ON catalog_files(checksum);
CREATE INDEX IF NOT EXISTS idx_catalog_source_path ON catalog_files(source_path);
CREATE INDEX IF NOT EXISTS idx_catalog_device_id ON catalog_files(device_id);

-- FTS5 virtual table for full-text search
CREATE VIRTUAL TABLE IF NOT EXISTS catalog_fts USING fts5(
    source_path,
    original_filename,
    content=catalog_files,
    content_rowid=rowid
);

-- Triggers to keep FTS in sync
CREATE TRIGGER IF NOT EXISTS catalog_fts_insert AFTER INSERT ON catalog_files BEGIN
    INSERT INTO catalog_fts(rowid, source_path, original_filename)
    VALUES (new.rowid, new.source_path, new.original_filename);
END;

CREATE TRIGGER IF NOT EXISTS catalog_fts_delete AFTER DELETE ON catalog_files BEGIN
    INSERT INTO catalog_fts(catalog_fts, rowid, source_path, original_filename)
    VALUES ('delete', old.rowid, old.source_path, old.original_filename);
END;

CREATE TRIGGER IF NOT EXISTS catalog_fts_update AFTER UPDATE ON catalog_files BEGIN
    INSERT INTO catalog_fts(catalog_fts, rowid, source_path, original_filename)
    VALUES ('delete', old.rowid, old.source_path, old.original_filename);
    INSERT INTO catalog_fts(rowid, source_path, original_filename)
    VALUES (new.rowid, new.source_path, new.original_filename);
END;
