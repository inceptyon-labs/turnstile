pub mod queries;

use rusqlite::{Connection, Result as SqlResult};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, Mutex};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Migration error: {0}")]
    Migration(String),
    #[error("Lock error")]
    Lock,
    #[error("Encryption error: {0}")]
    Encryption(String),
}

/// MEDIUM-003: Derive database encryption key from device-specific data
/// Uses hardware ID + app identifier to create a consistent key per device
fn derive_db_key() -> String {
    let device_id = crate::commands::app_info::get_device_id();
    let mut hasher = Sha256::new();
    hasher.update(device_id.as_bytes());
    hasher.update(b"turnstile_db_encryption_key_v1");
    let hash = hasher.finalize();
    // Use full 64 hex chars for the key
    hex::encode(hash)
}

/// Thread-safe database connection wrapper
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Open database with encryption and run migrations
    /// MEDIUM-003: Database is encrypted using SQLCipher with device-derived key
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DbError> {
        let conn = Connection::open(&path)?;

        // MEDIUM-003: Set encryption key derived from device ID
        // This ensures the database can only be opened on this device
        let key = derive_db_key();
        conn.execute_batch(&format!("PRAGMA key = '{}';", key))?;

        // Enable WAL mode for better concurrency
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;

        // Verify database is accessible (will fail if wrong key)
        conn.execute_batch("SELECT count(*) FROM sqlite_master;")
            .map_err(|e| DbError::Encryption(format!(
                "Failed to open encrypted database (possibly corrupted or wrong key): {}", e
            )))?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };

        // Run migrations
        db.run_migrations()?;

        Ok(db)
    }

    /// Open in-memory database for testing (unencrypted)
    pub fn open_memory() -> Result<Self, DbError> {
        let conn = Connection::open_in_memory()?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };

        db.run_migrations()?;
        Ok(db)
    }

    /// Run all migrations
    fn run_migrations(&self) -> Result<(), DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::Lock)?;

        // Create migrations table if needed
        conn.execute(
            "CREATE TABLE IF NOT EXISTS migrations (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                applied_at INTEGER NOT NULL
            )",
            [],
        )?;

        // Define migrations
        let migrations = [
            ("001_initial", include_str!("migrations/001_initial.sql")),
            ("002_catalog", include_str!("migrations/002_catalog.sql")),
            ("003_http_state", include_str!("migrations/003_http_state.sql")),
            ("004_events", include_str!("migrations/004_events.sql")),
            ("005_job_columns", include_str!("migrations/005_job_columns.sql")),
            ("006_obfuscate_filenames", include_str!("migrations/006_obfuscate_filenames.sql")),
            ("008_passphrase_labels", include_str!("migrations/008_passphrase_labels.sql")),
        ];

        for (name, sql) in migrations {
            // Check if migration was already applied
            let applied: bool = conn.query_row(
                "SELECT COUNT(*) > 0 FROM migrations WHERE name = ?",
                [name],
                |row| row.get(0),
            )?;

            if !applied {
                conn.execute_batch(sql)?;
                conn.execute(
                    "INSERT INTO migrations (name, applied_at) VALUES (?, ?)",
                    rusqlite::params![name, chrono::Utc::now().timestamp()],
                )?;
                tracing::info!("Applied migration: {}", name);
            }
        }

        Ok(())
    }

    /// Execute a function with the connection
    pub fn with_conn<F, T>(&self, f: F) -> Result<T, DbError>
    where
        F: FnOnce(&Connection) -> SqlResult<T>,
    {
        let conn = self.conn.lock().map_err(|_| DbError::Lock)?;
        f(&conn).map_err(DbError::from)
    }

    /// Execute a function with mutable connection
    pub fn with_conn_mut<F, T>(&self, f: F) -> Result<T, DbError>
    where
        F: FnOnce(&mut Connection) -> SqlResult<T>,
    {
        let mut conn = self.conn.lock().map_err(|_| DbError::Lock)?;
        f(&mut conn).map_err(DbError::from)
    }

    /// Health check - verify database is accessible
    pub fn health_check(&self) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.query_row("SELECT 1", [], |_| Ok(()))
        })
    }
}

impl Clone for Database {
    fn clone(&self) -> Self {
        Self {
            conn: Arc::clone(&self.conn),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_open_memory() {
        let db = Database::open_memory().unwrap();
        assert!(db.with_conn(|_| Ok(())).is_ok());
    }

    #[test]
    fn test_migrations_idempotent() {
        let db = Database::open_memory().unwrap();
        // Running migrations again should be fine
        assert!(db.run_migrations().is_ok());
    }
}
