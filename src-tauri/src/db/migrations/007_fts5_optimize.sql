-- FTS5 Performance Optimizations

-- Composite index for duplicate detection (path+checksum queries are frequent)
CREATE INDEX IF NOT EXISTS idx_catalog_path_checksum
ON catalog_files(source_path, checksum);

-- Index for chronological listing (offloaded_at is used for sorting)
CREATE INDEX IF NOT EXISTS idx_catalog_offloaded_at
ON catalog_files(offloaded_at DESC);

-- Optimize FTS5 index (rebuild for better query performance)
-- This is safe to run periodically as a maintenance operation
INSERT INTO catalog_fts(catalog_fts) VALUES('optimize');
