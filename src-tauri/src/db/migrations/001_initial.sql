-- Initial schema: settings, jobs, job_items

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS jobs (
    job_id TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('copy', 'move')),
    backend_pref TEXT NOT NULL CHECK (backend_pref IN ('auto', 'smb', 'http')),
    status TEXT NOT NULL CHECK (status IN ('active', 'paused', 'complete', 'failed', 'canceled')),
    dest_template TEXT NOT NULL,
    stats_json TEXT
);

CREATE TABLE IF NOT EXISTS job_items (
    item_id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES jobs(job_id) ON DELETE CASCADE,
    source_path TEXT NOT NULL,
    dest_path TEXT,
    size_bytes INTEGER NOT NULL,
    checksum TEXT,
    status TEXT NOT NULL CHECK (status IN ('pending', 'copying', 'uploading', 'verifying', 'complete', 'failed')),
    is_encrypted INTEGER NOT NULL DEFAULT 0,
    bytes_transferred INTEGER NOT NULL DEFAULT 0,
    error_message TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_job_items_job_id ON job_items(job_id);
CREATE INDEX IF NOT EXISTS idx_job_items_status ON job_items(status);
