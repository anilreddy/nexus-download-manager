-- Phase 4: advanced queues, organisation, scheduling and automation.
-- Existing Phase 1-3 tables are not altered. All Phase 4 task metadata is
-- keyed by the existing task ID so old rows migrate without a rewrite.

CREATE TABLE download_queues (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    max_concurrent INTEGER CHECK (max_concurrent IS NULL OR max_concurrent > 0),
    bandwidth_limit_bps INTEGER NOT NULL DEFAULT 0 CHECK (bandwidth_limit_bps >= 0),
    state TEXT NOT NULL CHECK (state IN ('active', 'paused', 'scheduled')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX download_queues_position_idx ON download_queues(position, id);

CREATE TABLE queue_items (
    task_id TEXT PRIMARY KEY REFERENCES download_tasks(id) ON DELETE CASCADE,
    queue_id TEXT NOT NULL REFERENCES download_queues(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    priority TEXT NOT NULL CHECK (priority IN ('highest', 'high', 'normal', 'low', 'lowest')),
    added_at INTEGER NOT NULL,
    UNIQUE (queue_id, task_id)
);

CREATE INDEX queue_items_queue_position_idx ON queue_items(queue_id, position, task_id);

CREATE TABLE download_categories (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    extensions_json TEXT NOT NULL DEFAULT '[]',
    destination TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX download_categories_name_idx ON download_categories(name);

CREATE TABLE task_organisation (
    task_id TEXT PRIMARY KEY REFERENCES download_tasks(id) ON DELETE CASCADE,
    category_id TEXT REFERENCES download_categories(id) ON DELETE SET NULL,
    tags_json TEXT NOT NULL DEFAULT '[]',
    scheduled_at INTEGER,
    integrity_state TEXT NOT NULL DEFAULT 'not_checked'
        CHECK (integrity_state IN ('not_checked', 'pending', 'verified', 'failed')),
    integrity_algorithm TEXT,
    integrity_expected TEXT,
    integrity_actual TEXT,
    integrity_checked_at INTEGER,
    integrity_error TEXT
);

CREATE INDEX task_organisation_category_idx ON task_organisation(category_id);
CREATE INDEX task_organisation_scheduled_idx ON task_organisation(scheduled_at);

CREATE TABLE download_schedules (
    id TEXT PRIMARY KEY,
    target_kind TEXT NOT NULL CHECK (target_kind IN ('task', 'queue')),
    target_id TEXT NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('start', 'pause', 'resume')),
    run_at INTEGER NOT NULL,
    timezone TEXT NOT NULL,
    recurrence_json TEXT NOT NULL,
    quiet_start INTEGER,
    quiet_end INTEGER,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    last_run_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX download_schedules_due_idx ON download_schedules(enabled, run_at);
CREATE INDEX download_schedules_target_idx ON download_schedules(target_kind, target_id);

CREATE TABLE bandwidth_profiles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    global_download_bps INTEGER NOT NULL DEFAULT 0 CHECK (global_download_bps >= 0),
    per_download_bps INTEGER NOT NULL DEFAULT 0 CHECK (per_download_bps >= 0),
    torrent_upload_bps INTEGER NOT NULL DEFAULT 0 CHECK (torrent_upload_bps >= 0),
    starts_at INTEGER,
    ends_at INTEGER,
    timezone TEXT NOT NULL,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    CHECK (starts_at IS NULL OR ends_at IS NULL OR starts_at < ends_at)
);

CREATE TABLE phase4_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    settings_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
