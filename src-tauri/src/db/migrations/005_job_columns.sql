-- Add missing job columns for full state persistence

-- Add new columns to jobs table (SQLite doesn't support adding CHECK constraints via ALTER)
-- So we recreate the table with proper constraints

-- First, create the new table structure
CREATE TABLE IF NOT EXISTS jobs_new (
    job_id TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('copy', 'move')),
    backend_pref TEXT NOT NULL CHECK (backend_pref IN ('auto', 'smb', 'http')),
    status TEXT NOT NULL CHECK (status IN ('queued', 'active', 'paused', 'complete', 'failed', 'canceled')),
    dest_template TEXT NOT NULL,
    encrypt INTEGER NOT NULL DEFAULT 0,
    started_at INTEGER,
    completed_at INTEGER,
    error_message TEXT,
    stats_json TEXT
);

-- Copy existing data (if any), mapping 'active' status to existing values
INSERT OR IGNORE INTO jobs_new (job_id, created_at, mode, backend_pref, status, dest_template, encrypt, started_at, completed_at, error_message, stats_json)
SELECT job_id, created_at, mode, backend_pref, status, dest_template, 0, NULL, NULL, NULL, stats_json
FROM jobs;

-- Drop old table and rename new one
DROP TABLE IF EXISTS jobs;
ALTER TABLE jobs_new RENAME TO jobs;

-- Recreate index
CREATE INDEX IF NOT EXISTS idx_jobs_status ON jobs(status);
