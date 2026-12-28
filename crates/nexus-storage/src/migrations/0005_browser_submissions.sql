-- Phase 4 browser submissions: stable duplicate suppression without changing
-- the existing download task schema. Tokens and request headers are not stored.

CREATE TABLE browser_submissions (
    duplicate_key TEXT PRIMARY KEY CHECK (length(duplicate_key) > 0),
    task_id TEXT NOT NULL UNIQUE REFERENCES download_tasks(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL
);

CREATE INDEX browser_submissions_task_idx ON browser_submissions(task_id);
