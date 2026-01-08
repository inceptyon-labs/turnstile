-- Add obfuscate_filenames column to jobs table (T621)
ALTER TABLE jobs ADD COLUMN obfuscate_filenames INTEGER NOT NULL DEFAULT 0;
