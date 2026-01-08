-- HTTP upload state for tus resumable uploads

CREATE TABLE IF NOT EXISTS http_upload_state (
    item_id TEXT PRIMARY KEY REFERENCES job_items(item_id) ON DELETE CASCADE,
    upload_url TEXT NOT NULL,
    total_size INTEGER NOT NULL,
    offset INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
