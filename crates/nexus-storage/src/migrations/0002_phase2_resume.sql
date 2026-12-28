-- Phase 2: resume metadata and segment progress.
-- Additive only: no Phase 1 column, row, or index is altered or dropped,
-- so databases created by Phase 1 migrate in place.
ALTER TABLE download_tasks ADD COLUMN etag TEXT;
ALTER TABLE download_tasks ADD COLUMN last_modified TEXT;
ALTER TABLE download_tasks ADD COLUMN accept_ranges INTEGER NOT NULL DEFAULT 0;
ALTER TABLE download_tasks ADD COLUMN retry_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE download_tasks ADD COLUMN content_md5 TEXT;
ALTER TABLE download_tasks ADD COLUMN temp_path TEXT;

CREATE TABLE download_segments (
    task_id TEXT NOT NULL REFERENCES download_tasks(id) ON DELETE CASCADE,
    segment_index INTEGER NOT NULL CHECK (segment_index >= 0),
    start_byte INTEGER NOT NULL CHECK (start_byte >= 0),
    end_byte INTEGER NOT NULL CHECK (end_byte >= start_byte),
    downloaded_bytes INTEGER NOT NULL CHECK (downloaded_bytes >= 0),
    PRIMARY KEY (task_id, segment_index),
    CHECK (downloaded_bytes <= end_byte - start_byte + 1)
);

CREATE INDEX download_segments_task_idx ON download_segments(task_id);
