-- Adaptive HTTP resume: direct final-file checkpoints and per-range retries.
-- All additions are backward compatible with Phase 1/2 databases.
ALTER TABLE download_tasks ADD COLUMN final_url TEXT;
ALTER TABLE download_tasks ADD COLUMN final_path TEXT;
ALTER TABLE download_tasks ADD COLUMN expected_sha256 TEXT;
ALTER TABLE download_tasks ADD COLUMN server_connection_limit INTEGER;
ALTER TABLE download_segments ADD COLUMN retry_count INTEGER NOT NULL DEFAULT 0;
