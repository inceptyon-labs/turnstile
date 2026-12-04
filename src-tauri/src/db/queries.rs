//! Database query helpers.

use super::{Database, DbError};
use crate::core::queue::{BackendPreference, Job, JobItem, JobItemState, JobState, TransferMode};
use rusqlite::params;

/// Lightweight catalog entry for sync operations (only file_id and dest_path)
#[derive(Debug, Clone)]
pub struct SyncEntry {
    pub file_id: String,
    pub dest_path: String,
}

/// Catalog statistics returned by get_catalog_stats
#[derive(Debug, Clone)]
pub struct CatalogStatsRow {
    pub total_files: u64,
    pub total_bytes: u64,
    pub encrypted_files: u64,
}

impl Database {
    // Settings queries
    pub fn get_setting(&self, key: &str) -> Result<Option<String>, DbError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT value FROM settings WHERE key = ?")?;
            let result = stmt.query_row([key], |row| row.get(0));
            match result {
                Ok(value) => Ok(Some(value)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(e) => Err(e),
            }
        })
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO settings (key, value, updated_at) VALUES (?, ?, ?)",
                params![key, value, time::OffsetDateTime::now_utc().unix_timestamp()],
            )?;
            Ok(())
        })
    }

    // Job queries
    pub fn insert_job(
        &self,
        job_id: &str,
        mode: &str,
        backend_pref: &str,
        dest_template: &str,
    ) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO jobs (job_id, created_at, mode, backend_pref, status, dest_template)
                 VALUES (?, ?, ?, ?, 'active', ?)",
                params![job_id, time::OffsetDateTime::now_utc().unix_timestamp(), mode, backend_pref, dest_template],
            )?;
            Ok(())
        })
    }

    pub fn update_job_status(&self, job_id: &str, status: &str) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE jobs SET status = ? WHERE job_id = ?",
                params![status, job_id],
            )?;
            Ok(())
        })
    }

    /// Save a complete job with all items to the database
    pub fn save_job(&self, job: &Job) -> Result<(), DbError> {
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;

            // Upsert job
            tx.execute(
                "INSERT INTO jobs (job_id, created_at, mode, backend_pref, status, dest_template, encrypt, obfuscate_filenames, started_at, completed_at, error_message)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(job_id) DO UPDATE SET
                    status = ?5, started_at = ?9, completed_at = ?10, error_message = ?11",
                params![
                    job.job_id,
                    job.created_at,
                    job.mode.as_str(),
                    job.backend_pref.as_str(),
                    job.state.as_str(),
                    job.dest_template,
                    job.encrypt,
                    job.obfuscate_filenames,
                    job.started_at,
                    job.completed_at,
                    job.error_message,
                ],
            )?;

            // Upsert all items
            for item in &job.items {
                tx.execute(
                    "INSERT INTO job_items (item_id, job_id, source_path, dest_path, size_bytes, checksum, status, is_encrypted, bytes_transferred, error_message, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)
                     ON CONFLICT(item_id) DO UPDATE SET
                        dest_path = ?4, size_bytes = ?5, checksum = ?6, status = ?7, bytes_transferred = ?9, error_message = ?10, updated_at = ?11",
                    params![
                        item.item_id,
                        item.job_id,
                        item.source_path,
                        item.dest_path,
                        item.size_bytes as i64,
                        item.checksum,
                        item.state.as_str(),
                        item.is_encrypted,
                        item.bytes_transferred as i64,
                        item.error_message,
                        time::OffsetDateTime::now_utc().unix_timestamp(),
                    ],
                )?;
            }

            tx.commit()?;
            Ok(())
        })
    }

    /// Load a job by ID from the database
    pub fn load_job(&self, job_id: &str) -> Result<Option<Job>, DbError> {
        self.with_conn(|conn| {
            // Load job
            let mut stmt = conn.prepare(
                "SELECT job_id, created_at, mode, backend_pref, status, dest_template, encrypt, obfuscate_filenames, started_at, completed_at, error_message
                 FROM jobs WHERE job_id = ?",
            )?;

            let job_result = stmt.query_row([job_id], |row| {
                let mode_str: String = row.get(2)?;
                let backend_str: String = row.get(3)?;
                let status_str: String = row.get(4)?;

                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    mode_str,
                    backend_str,
                    status_str,
                    row.get::<_, String>(5)?,
                    row.get::<_, bool>(6)?,
                    row.get::<_, bool>(7)?,
                    row.get::<_, Option<i64>>(8)?,
                    row.get::<_, Option<i64>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                ))
            });

            let job_data = match job_result {
                Ok(data) => data,
                Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
                Err(e) => return Err(e),
            };

            // Load items
            let mut items_stmt = conn.prepare(
                "SELECT item_id, job_id, source_path, dest_path, size_bytes, checksum, status, is_encrypted, bytes_transferred, error_message
                 FROM job_items WHERE job_id = ?",
            )?;

            let items: Vec<JobItem> = items_stmt
                .query_map([job_id], |row| {
                    let status_str: String = row.get(6)?;
                    Ok(JobItem {
                        item_id: row.get(0)?,
                        job_id: row.get(1)?,
                        source_path: row.get(2)?,
                        dest_path: row.get(3)?,
                        size_bytes: row.get::<_, i64>(4)? as u64,
                        checksum: row.get(5)?,
                        state: parse_item_state(&status_str),
                        is_encrypted: row.get(7)?,
                        bytes_transferred: row.get::<_, i64>(8)? as u64,
                        error_message: row.get(9)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let job = Job {
                job_id: job_data.0,
                created_at: job_data.1,
                started_at: job_data.8,
                completed_at: job_data.9,
                state: parse_job_state(&job_data.4),
                mode: parse_mode(&job_data.2),
                backend_pref: parse_backend(&job_data.3),
                dest_template: job_data.5,
                encrypt: job_data.6,
                obfuscate_filenames: job_data.7,
                items,
                active_backend: None,
                error_message: job_data.10,
            };

            Ok(Some(job))
        })
    }

    /// Load all non-terminal jobs from the database
    pub fn load_active_jobs(&self) -> Result<Vec<Job>, DbError> {
        // First, get the job IDs
        let job_ids: Vec<String> = self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT job_id FROM jobs WHERE status NOT IN ('complete', 'canceled')",
            )?;

            let ids: Vec<String> = stmt
                .query_map([], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ids)
        })?;

        // Then load each job (releases lock between calls)
        let mut jobs = Vec::new();
        for job_id in job_ids {
            if let Some(job) = self.load_job(&job_id)? {
                jobs.push(job);
            }
        }
        Ok(jobs)
    }

    // Job item queries
    pub fn insert_job_item(
        &self,
        item_id: &str,
        job_id: &str,
        source_path: &str,
        size_bytes: u64,
        is_encrypted: bool,
    ) -> Result<(), DbError> {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO job_items (item_id, job_id, source_path, size_bytes, status, is_encrypted, created_at, updated_at)
                 VALUES (?, ?, ?, ?, 'pending', ?, ?, ?)",
                params![item_id, job_id, source_path, size_bytes as i64, is_encrypted, now, now],
            )?;
            Ok(())
        })
    }

    pub fn update_job_item_status(&self, item_id: &str, status: &str) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE job_items SET status = ?, updated_at = ? WHERE item_id = ?",
                params![status, time::OffsetDateTime::now_utc().unix_timestamp(), item_id],
            )?;
            Ok(())
        })
    }

    pub fn update_job_item_progress(&self, item_id: &str, bytes_transferred: u64) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE job_items SET bytes_transferred = ?, updated_at = ? WHERE item_id = ?",
                params![bytes_transferred as i64, time::OffsetDateTime::now_utc().unix_timestamp(), item_id],
            )?;
            Ok(())
        })
    }

    // Catalog queries
    pub fn insert_catalog_entry(&self, entry: &NewCatalogEntry<'_>) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO catalog_files (file_id, source_path, dest_path, checksum, size_bytes, offloaded_at, is_encrypted, original_filename, device_id, backend_used)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    entry.file_id,
                    entry.source_path,
                    entry.dest_path,
                    entry.checksum,
                    entry.size_bytes as i64,
                    time::OffsetDateTime::now_utc().unix_timestamp(),
                    entry.is_encrypted,
                    entry.original_filename,
                    entry.device_id,
                    entry.backend_used
                ],
            )?;
            Ok(())
        })
    }

    pub fn search_catalog(&self, query: &str, limit: u32) -> Result<Vec<CatalogFile>, DbError> {
        self.with_conn(|conn| {
            // Escape special FTS5 characters and add prefix matching
            let escaped_query = escape_fts5_query(query);

            let mut stmt = conn.prepare(
                "SELECT cf.file_id, cf.source_path, cf.dest_path, cf.checksum, cf.size_bytes,
                        cf.offloaded_at, cf.is_encrypted, cf.original_filename
                 FROM catalog_files cf
                 JOIN catalog_fts fts ON cf.rowid = fts.rowid
                 WHERE catalog_fts MATCH ?
                 ORDER BY bm25(catalog_fts), cf.offloaded_at DESC
                 LIMIT ?",
            )?;

            let rows = stmt.query_map(params![escaped_query, limit], |row| {
                Ok(CatalogFile {
                    file_id: row.get(0)?,
                    source_path: row.get(1)?,
                    dest_path: row.get(2)?,
                    checksum: row.get(3)?,
                    size_bytes: row.get::<_, i64>(4)? as u64,
                    offloaded_at: row.get(5)?,
                    is_encrypted: row.get(6)?,
                    original_filename: row.get(7)?,
                })
            })?;

            rows.collect::<Result<Vec<_>, _>>()
        })
    }

    /// Find duplicate by exact path+checksum match
    pub fn find_duplicate(&self, source_path: &str, checksum: &str) -> Result<Option<CatalogFile>, DbError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT file_id, source_path, dest_path, checksum, size_bytes, offloaded_at, is_encrypted, original_filename
                 FROM catalog_files
                 WHERE source_path = ? AND checksum = ?
                 LIMIT 1",
            )?;

            let result = stmt.query_row(params![source_path, checksum], |row| {
                Ok(CatalogFile {
                    file_id: row.get(0)?,
                    source_path: row.get(1)?,
                    dest_path: row.get(2)?,
                    checksum: row.get(3)?,
                    size_bytes: row.get::<_, i64>(4)? as u64,
                    offloaded_at: row.get(5)?,
                    is_encrypted: row.get(6)?,
                    original_filename: row.get(7)?,
                })
            });

            match result {
                Ok(file) => Ok(Some(file)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(e) => Err(e),
            }
        })
    }

    /// Get a catalog file by its ID
    pub fn get_catalog_file(&self, file_id: &str) -> Result<Option<CatalogFile>, DbError> {
        self.with_conn(|conn| {
            let result = conn.query_row(
                "SELECT file_id, source_path, dest_path, checksum, size_bytes, offloaded_at, is_encrypted, original_filename
                 FROM catalog_files
                 WHERE file_id = ?",
                params![file_id],
                |row| {
                    Ok(CatalogFile {
                        file_id: row.get(0)?,
                        source_path: row.get(1)?,
                        dest_path: row.get(2)?,
                        checksum: row.get(3)?,
                        size_bytes: row.get::<_, i64>(4)? as u64,
                        offloaded_at: row.get(5)?,
                        is_encrypted: row.get(6)?,
                        original_filename: row.get(7)?,
                    })
                },
            );

            match result {
                Ok(file) => Ok(Some(file)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(e) => Err(e),
            }
        })
    }

    /// Get catalog entries by their destination paths
    /// Used to identify which files in a remote folder are in the catalog
    /// Handles SQLite variable limit by chunking queries (max 500 per query)
    pub fn get_catalog_entries_by_dest_paths(&self, paths: &[String]) -> Result<Vec<CatalogFile>, DbError> {
        if paths.is_empty() {
            return Ok(vec![]);
        }

        // SQLite has a default limit of 999 variables; use 500 to be safe
        const CHUNK_SIZE: usize = 500;
        let mut all_results = Vec::new();

        for chunk in paths.chunks(CHUNK_SIZE) {
            let chunk_results = self.with_conn(|conn| {
                let placeholders: Vec<&str> = vec!["?"; chunk.len()];
                let sql = format!(
                    "SELECT file_id, source_path, dest_path, checksum, size_bytes, offloaded_at, is_encrypted, original_filename
                     FROM catalog_files
                     WHERE dest_path IN ({})",
                    placeholders.join(", ")
                );

                let mut stmt = conn.prepare(&sql)?;
                let params: Vec<&dyn rusqlite::ToSql> = chunk.iter().map(|p| p as &dyn rusqlite::ToSql).collect();

                let rows = stmt.query_map(params.as_slice(), |row| {
                    Ok(CatalogFile {
                        file_id: row.get(0)?,
                        source_path: row.get(1)?,
                        dest_path: row.get(2)?,
                        checksum: row.get(3)?,
                        size_bytes: row.get::<_, i64>(4)? as u64,
                        offloaded_at: row.get(5)?,
                        is_encrypted: row.get(6)?,
                        original_filename: row.get(7)?,
                    })
                })?;

                rows.collect::<Result<Vec<_>, _>>()
            })?;

            all_results.extend(chunk_results);
        }

        Ok(all_results)
    }

    /// Delete a catalog entry by file_id
    /// Returns true if an entry was deleted, false if not found
    pub fn delete_catalog_entry(&self, file_id: &str) -> Result<bool, DbError> {
        self.with_conn(|conn| {
            let deleted = conn.execute(
                "DELETE FROM catalog_files WHERE file_id = ?",
                params![file_id],
            )?;
            Ok(deleted > 0)
        })
    }

    /// Delete multiple catalog entries by file_ids
    /// Returns the number of entries deleted
    /// Note: Chunks deletions to avoid SQLite's ~999 variable limit
    pub fn delete_catalog_entries(&self, file_ids: &[String]) -> Result<usize, DbError> {
        if file_ids.is_empty() {
            return Ok(0);
        }

        // SQLite has a limit of ~999 variables, chunk at 500 to be safe
        const CHUNK_SIZE: usize = 500;
        let mut total_deleted = 0;

        self.with_conn(|conn| {
            for chunk in file_ids.chunks(CHUNK_SIZE) {
                let placeholders: Vec<&str> = chunk.iter().map(|_| "?").collect();
                let sql = format!(
                    "DELETE FROM catalog_files WHERE file_id IN ({})",
                    placeholders.join(",")
                );

                let params: Vec<&dyn rusqlite::ToSql> = chunk
                    .iter()
                    .map(|id| id as &dyn rusqlite::ToSql)
                    .collect();

                let deleted = conn.execute(&sql, params.as_slice())?;
                total_deleted += deleted;
            }
            Ok(total_deleted)
        })
    }

    /// Clear all catalog entries
    /// Returns the number of entries deleted
    pub fn clear_catalog(&self) -> Result<usize, DbError> {
        self.with_conn(|conn| {
            let deleted = conn.execute("DELETE FROM catalog_files", [])?;
            Ok(deleted)
        })
    }

    /// List all catalog files for tree view browsing
    /// Returns files ordered by source path for easy tree construction
    pub fn list_all_catalog_files(&self, limit: u32) -> Result<Vec<CatalogFile>, DbError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT file_id, source_path, dest_path, checksum, size_bytes, offloaded_at, is_encrypted, original_filename
                 FROM catalog_files
                 ORDER BY source_path ASC
                 LIMIT ?",
            )?;

            let rows = stmt.query_map(params![limit], |row| {
                Ok(CatalogFile {
                    file_id: row.get(0)?,
                    source_path: row.get(1)?,
                    dest_path: row.get(2)?,
                    checksum: row.get(3)?,
                    size_bytes: row.get::<_, i64>(4)? as u64,
                    offloaded_at: row.get(5)?,
                    is_encrypted: row.get(6)?,
                    original_filename: row.get(7)?,
                })
            })?;

            rows.collect::<Result<Vec<_>, _>>()
        })
    }

    /// List catalog entries for sync with pagination (lightweight - only file_id and dest_path)
    /// Returns entries ordered by file_id for consistent pagination
    pub fn list_catalog_for_sync(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<SyncEntry>, DbError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT file_id, dest_path
                 FROM catalog_files
                 ORDER BY file_id ASC
                 LIMIT ? OFFSET ?",
            )?;

            let rows = stmt.query_map(params![limit, offset], |row| {
                Ok(SyncEntry {
                    file_id: row.get(0)?,
                    dest_path: row.get(1)?,
                })
            })?;

            rows.collect::<Result<Vec<_>, _>>()
        })
    }

    /// Get catalog statistics using direct SQL (not FTS5 search)
    pub fn get_catalog_stats(&self) -> Result<CatalogStatsRow, DbError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT
                    COUNT(*) as total_files,
                    COALESCE(SUM(size_bytes), 0) as total_bytes,
                    COALESCE(SUM(CASE WHEN is_encrypted THEN 1 ELSE 0 END), 0) as encrypted_files
                 FROM catalog_files",
            )?;

            stmt.query_row([], |row| {
                Ok(CatalogStatsRow {
                    total_files: row.get::<_, i64>(0)? as u64,
                    total_bytes: row.get::<_, i64>(1)? as u64,
                    encrypted_files: row.get::<_, i64>(2)? as u64,
                })
            })
        })
    }

    /// Find all files with matching checksum (regardless of path)
    /// Useful for detecting renamed/moved files that are already offloaded
    pub fn find_by_checksum(&self, checksum: &str, limit: u32) -> Result<Vec<CatalogFile>, DbError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT file_id, source_path, dest_path, checksum, size_bytes, offloaded_at, is_encrypted, original_filename
                 FROM catalog_files
                 WHERE checksum = ?
                 ORDER BY offloaded_at DESC
                 LIMIT ?",
            )?;

            let rows = stmt.query_map(params![checksum, limit], |row| {
                Ok(CatalogFile {
                    file_id: row.get(0)?,
                    source_path: row.get(1)?,
                    dest_path: row.get(2)?,
                    checksum: row.get(3)?,
                    size_bytes: row.get::<_, i64>(4)? as u64,
                    offloaded_at: row.get(5)?,
                    is_encrypted: row.get(6)?,
                    original_filename: row.get(7)?,
                })
            })?;

            rows.collect::<Result<Vec<_>, _>>()
        })
    }

    // HTTP upload state for tus resumable uploads

    /// Save tus upload state for an item
    pub fn save_http_upload_state(
        &self,
        item_id: &str,
        upload_url: &str,
        total_size: u64,
        offset: u64,
    ) -> Result<(), DbError> {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO http_upload_state (item_id, upload_url, total_size, offset, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5)
                 ON CONFLICT(item_id) DO UPDATE SET
                    upload_url = ?2, offset = ?4, updated_at = ?5",
                params![item_id, upload_url, total_size as i64, offset as i64, now],
            )?;
            Ok(())
        })
    }

    /// Update tus upload offset (only increases, never decreases to prevent race conditions)
    pub fn update_http_upload_offset(&self, item_id: &str, offset: u64) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE http_upload_state SET offset = MAX(offset, ?1), updated_at = ?2 WHERE item_id = ?3",
                params![offset as i64, time::OffsetDateTime::now_utc().unix_timestamp(), item_id],
            )?;
            Ok(())
        })
    }

    /// Load tus upload state for an item
    pub fn load_http_upload_state(&self, item_id: &str) -> Result<Option<HttpUploadState>, DbError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT item_id, upload_url, total_size, offset FROM http_upload_state WHERE item_id = ?",
            )?;

            let result = stmt.query_row([item_id], |row| {
                Ok(HttpUploadState {
                    item_id: row.get(0)?,
                    upload_url: row.get(1)?,
                    total_size: row.get::<_, i64>(2)? as u64,
                    offset: row.get::<_, i64>(3)? as u64,
                })
            });

            match result {
                Ok(state) => Ok(Some(state)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(e) => Err(e),
            }
        })
    }

    /// Delete tus upload state after completion
    pub fn delete_http_upload_state(&self, item_id: &str) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM http_upload_state WHERE item_id = ?", [item_id])?;
            Ok(())
        })
    }

    // Events/logging
    pub fn log_event(
        &self,
        level: &str,
        category: &str,
        message: &str,
        job_id: Option<&str>,
        item_id: Option<&str>,
    ) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO events (timestamp, level, category, message, job_id, item_id)
                 VALUES (?, ?, ?, ?, ?, ?)",
                params![
                    time::OffsetDateTime::now_utc().unix_timestamp(),
                    level,
                    category,
                    message,
                    job_id,
                    item_id
                ],
            )?;
            Ok(())
        })
    }

    /// Get recent events with optional filters
    pub fn get_events(
        &self,
        level: Option<&str>,
        category: Option<&str>,
        limit: u32,
    ) -> Result<Vec<EventEntry>, DbError> {
        self.with_conn(|conn| {
            let (sql, params_vec) = match (level, category) {
                (Some(l), Some(c)) => (
                    "SELECT event_id, timestamp, level, category, message, job_id, item_id
                     FROM events WHERE level = ?1 AND category = ?2
                     ORDER BY timestamp DESC LIMIT ?3",
                    vec![l.to_string(), c.to_string(), limit.to_string()],
                ),
                (Some(l), None) => (
                    "SELECT event_id, timestamp, level, category, message, job_id, item_id
                     FROM events WHERE level = ?1
                     ORDER BY timestamp DESC LIMIT ?2",
                    vec![l.to_string(), limit.to_string()],
                ),
                (None, Some(c)) => (
                    "SELECT event_id, timestamp, level, category, message, job_id, item_id
                     FROM events WHERE category = ?1
                     ORDER BY timestamp DESC LIMIT ?2",
                    vec![c.to_string(), limit.to_string()],
                ),
                (None, None) => (
                    "SELECT event_id, timestamp, level, category, message, job_id, item_id
                     FROM events ORDER BY timestamp DESC LIMIT ?1",
                    vec![limit.to_string()],
                ),
            };

            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(
                rusqlite::params_from_iter(params_vec.iter()),
                |row| {
                    Ok(EventEntry {
                        id: row.get(0)?,
                        timestamp: row.get(1)?,
                        level: row.get(2)?,
                        category: row.get(3)?,
                        message: row.get(4)?,
                        job_id: row.get(5)?,
                        item_id: row.get(6)?,
                    })
                },
            )?;

            rows.collect::<Result<Vec<_>, _>>()
        })
    }

    /// Clear old events (older than specified days)
    pub fn clear_old_events(&self, days_old: u32) -> Result<u64, DbError> {
        let cutoff = time::OffsetDateTime::now_utc().unix_timestamp() - (days_old as i64 * 24 * 60 * 60);
        self.with_conn(|conn| {
            let deleted = conn.execute(
                "DELETE FROM events WHERE timestamp < ?",
                params![cutoff],
            )?;
            Ok(deleted as u64)
        })
    }
}

/// Event entry from the events table
#[derive(Debug, Clone, serde::Serialize)]
pub struct EventEntry {
    pub id: i64,
    pub timestamp: i64,
    pub level: String,
    pub category: String,
    pub message: String,
    pub job_id: Option<String>,
    pub item_id: Option<String>,
}

/// Escape special FTS5 characters and enable prefix matching
/// FTS5 operators: AND, OR, NOT, NEAR, *, ^, "
fn escape_fts5_query(query: &str) -> String {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // Split into words and process each
    let words: Vec<String> = trimmed
        .split_whitespace()
        .map(|word| {
            // Escape double quotes inside words
            let escaped = word.replace('"', "\"\"");
            // Wrap in quotes for exact phrase matching and add * for prefix
            format!("\"{}\"*", escaped)
        })
        .collect();

    words.join(" ")
}

// Helper functions for parsing stored strings back to enums
fn parse_job_state(s: &str) -> JobState {
    match s {
        "queued" => JobState::Queued,
        "active" => JobState::Active,
        "paused" => JobState::Paused,
        "complete" => JobState::Complete,
        "failed" => JobState::Failed,
        "canceled" => JobState::Canceled,
        _ => JobState::Queued,
    }
}

fn parse_item_state(s: &str) -> JobItemState {
    match s {
        "pending" => JobItemState::Pending,
        "copying" => JobItemState::Copying,
        "uploading" => JobItemState::Uploading,
        "verifying" => JobItemState::Verifying,
        "complete" => JobItemState::Complete,
        "failed" => JobItemState::Failed,
        _ => JobItemState::Pending,
    }
}

fn parse_mode(s: &str) -> TransferMode {
    match s {
        "copy" => TransferMode::Copy,
        "move" => TransferMode::Move,
        _ => TransferMode::Copy,
    }
}

fn parse_backend(s: &str) -> BackendPreference {
    match s {
        "auto" => BackendPreference::Auto,
        "smb" => BackendPreference::Smb,
        "http" => BackendPreference::Http,
        _ => BackendPreference::Auto,
    }
}

/// A catalog row to insert; `offloaded_at` is set to now
pub struct NewCatalogEntry<'a> {
    pub file_id: &'a str,
    pub source_path: &'a str,
    pub dest_path: &'a str,
    pub checksum: &'a str,
    pub size_bytes: u64,
    pub is_encrypted: bool,
    pub original_filename: Option<&'a str>,
    pub device_id: &'a str,
    pub backend_used: &'a str,
}

#[derive(Debug, Clone)]
pub struct CatalogFile {
    pub file_id: String,
    pub source_path: String,
    pub dest_path: String,
    pub checksum: String,
    pub size_bytes: u64,
    pub offloaded_at: i64,
    pub is_encrypted: bool,
    pub original_filename: Option<String>,
}

/// HTTP upload state for tus resumable uploads
#[derive(Debug, Clone)]
pub struct HttpUploadState {
    pub item_id: String,
    pub upload_url: String,
    pub total_size: u64,
    pub offset: u64,
}

/// Passphrase label stored in backend
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PassphraseLabel {
    pub id: i64,
    pub label: String,
    pub description: Option<String>,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

impl Database {
    // Passphrase label queries

    /// Add a new passphrase label to the database
    pub fn add_passphrase_label(&self, label: &str, description: Option<&str>) -> Result<i64, DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO passphrase_labels (label, description, created_at) VALUES (?, ?, ?)",
                params![label, description, time::OffsetDateTime::now_utc().unix_timestamp()],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    /// Get all passphrase labels
    pub fn get_passphrase_labels(&self) -> Result<Vec<PassphraseLabel>, DbError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, label, description, created_at, last_used_at
                 FROM passphrase_labels
                 ORDER BY last_used_at DESC NULLS LAST, created_at DESC"
            )?;
            let labels = stmt.query_map([], |row| {
                Ok(PassphraseLabel {
                    id: row.get(0)?,
                    label: row.get(1)?,
                    description: row.get(2)?,
                    created_at: row.get(3)?,
                    last_used_at: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
            Ok(labels)
        })
    }

    /// Check if a passphrase label exists
    pub fn has_passphrase_label(&self, label: &str) -> Result<bool, DbError> {
        self.with_conn(|conn| {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM passphrase_labels WHERE label = ?",
                [label],
                |row| row.get(0),
            )?;
            Ok(count > 0)
        })
    }

    /// Delete a passphrase label
    pub fn delete_passphrase_label(&self, label: &str) -> Result<bool, DbError> {
        self.with_conn(|conn| {
            let deleted = conn.execute(
                "DELETE FROM passphrase_labels WHERE label = ?",
                [label],
            )?;
            Ok(deleted > 0)
        })
    }

    /// Update last_used_at timestamp for a label
    pub fn touch_passphrase_label(&self, label: &str) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE passphrase_labels SET last_used_at = ? WHERE label = ?",
                params![time::OffsetDateTime::now_utc().unix_timestamp(), label],
            )?;
            Ok(())
        })
    }

    /// Update description for a label
    pub fn update_passphrase_label_description(&self, label: &str, description: Option<&str>) -> Result<(), DbError> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE passphrase_labels SET description = ? WHERE label = ?",
                params![description, label],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_settings() {
        let db = Database::open_memory().unwrap();

        // Setting doesn't exist initially
        assert!(db.get_setting("test_key").unwrap().is_none());

        // Set and get
        db.set_setting("test_key", "test_value").unwrap();
        assert_eq!(db.get_setting("test_key").unwrap(), Some("test_value".to_string()));

        // Update
        db.set_setting("test_key", "new_value").unwrap();
        assert_eq!(db.get_setting("test_key").unwrap(), Some("new_value".to_string()));
    }

    #[test]
    fn test_job_insert() {
        let db = Database::open_memory().unwrap();

        db.insert_job("job-123", "copy", "auto", "{root}/{device}/{source_relpath}")
            .unwrap();

        db.insert_job_item("item-456", "job-123", "/Users/test/file.txt", 1024, false)
            .unwrap();
    }

    #[test]
    fn test_catalog_operations() {
        let db = Database::open_memory().unwrap();

        db.insert_catalog_entry(&NewCatalogEntry {
            file_id: "file-123",
            source_path: "/Users/test/photo.jpg",
            dest_path: "/mnt/storage/backup/photo.jpg",
            checksum: "abc123",
            size_bytes: 1024,
            is_encrypted: false,
            original_filename: None,
            device_id: "device-001",
            backend_used: "smb",
        })
        .unwrap();

        // Test duplicate detection
        let dup = db.find_duplicate("/Users/test/photo.jpg", "abc123").unwrap();
        assert!(dup.is_some());
        assert_eq!(dup.unwrap().file_id, "file-123");

        // Different checksum = no duplicate
        let no_dup = db.find_duplicate("/Users/test/photo.jpg", "xyz789").unwrap();
        assert!(no_dup.is_none());
    }

    #[test]
    fn test_job_persistence() {
        let db = Database::open_memory().unwrap();

        // Create a job
        let mut job = Job::new(
            "test-job-123".to_string(),
            "{root}/{device}".to_string(),
            TransferMode::Copy,
            BackendPreference::Auto,
            true,
            false,
        );

        // Add an item
        let item = JobItem {
            item_id: "item-456".to_string(),
            job_id: "test-job-123".to_string(),
            source_path: "/Users/test/file.txt".to_string(),
            dest_path: "/mnt/storage/file.txt".to_string(),
            size_bytes: 2048,
            checksum: Some("abc123".to_string()),
            state: JobItemState::Pending,
            is_encrypted: true,
            bytes_transferred: 0,
            error_message: None,
        };
        job.add_item(item);

        // Save the job
        db.save_job(&job).unwrap();

        // Load the job back
        let loaded = db.load_job("test-job-123").unwrap().unwrap();
        assert_eq!(loaded.job_id, "test-job-123");
        assert_eq!(loaded.state, JobState::Queued);
        assert_eq!(loaded.mode, TransferMode::Copy);
        assert!(loaded.encrypt);
        assert_eq!(loaded.items.len(), 1);
        assert_eq!(loaded.items[0].source_path, "/Users/test/file.txt");

        // Update the job state
        job.transition(JobState::Active).unwrap();
        job.items[0].state = JobItemState::Copying;
        job.items[0].bytes_transferred = 1024;
        db.save_job(&job).unwrap();

        // Verify update
        let updated = db.load_job("test-job-123").unwrap().unwrap();
        assert_eq!(updated.state, JobState::Active);
        assert!(updated.started_at.is_some());
        assert_eq!(updated.items[0].state, JobItemState::Copying);
        assert_eq!(updated.items[0].bytes_transferred, 1024);
    }

    #[test]
    fn test_load_active_jobs() {
        let db = Database::open_memory().unwrap();

        // Create an active job
        let mut active_job = Job::new(
            "active-job".to_string(),
            "{root}".to_string(),
            TransferMode::Copy,
            BackendPreference::Auto,
            false,
            false,
        );
        active_job.transition(JobState::Active).unwrap();
        db.save_job(&active_job).unwrap();

        // Create a completed job
        let mut complete_job = Job::new(
            "complete-job".to_string(),
            "{root}".to_string(),
            TransferMode::Copy,
            BackendPreference::Auto,
            false,
            false,
        );
        complete_job.transition(JobState::Active).unwrap();
        complete_job.transition(JobState::Complete).unwrap();
        db.save_job(&complete_job).unwrap();

        // Load active jobs
        let active_jobs = db.load_active_jobs().unwrap();
        assert_eq!(active_jobs.len(), 1);
        assert_eq!(active_jobs[0].job_id, "active-job");
    }

    #[test]
    fn test_escape_fts5_query() {
        // Empty query
        assert_eq!(escape_fts5_query(""), "");
        assert_eq!(escape_fts5_query("  "), "");

        // Single word with prefix
        assert_eq!(escape_fts5_query("photo"), r#""photo"*"#);

        // Multiple words
        assert_eq!(escape_fts5_query("vacation photo"), r#""vacation"* "photo"*"#);

        // Words with quotes escaped
        assert_eq!(escape_fts5_query(r#"file"name"#), r#""file""name"*"#);

        // Trimming whitespace
        assert_eq!(escape_fts5_query("  test  "), r#""test"*"#);
    }
}
