-- MEDIUM-004: Store passphrase labels in backend instead of localStorage
-- Labels are stored here, actual passphrases remain in macOS Keychain

CREATE TABLE IF NOT EXISTS passphrase_labels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    label TEXT NOT NULL UNIQUE,
    description TEXT,
    created_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
    last_used_at INTEGER
);

-- Index for quick label lookup
CREATE INDEX IF NOT EXISTS idx_passphrase_labels_label ON passphrase_labels(label);
