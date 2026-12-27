CREATE TABLE download_tasks (
    id TEXT PRIMARY KEY,
    filename TEXT NOT NULL,
    source_uri TEXT NOT NULL,
    protocol TEXT NOT NULL CHECK (protocol IN ('http', 'https', 'bittorrent')),
    destination TEXT NOT NULL,
    total_size INTEGER NOT NULL CHECK (total_size >= 0),
    downloaded_bytes INTEGER NOT NULL CHECK (downloaded_bytes >= 0),
    status TEXT NOT NULL CHECK (status IN (
        'pending', 'queued', 'initializing', 'downloading',
        'paused', 'completed', 'failed', 'cancelled'
    )),
    error_code TEXT,
    error_message TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    CHECK (
        (error_code IS NULL AND error_message IS NULL)
        OR (error_code IS NOT NULL AND error_message IS NOT NULL)
    )
);

CREATE INDEX download_tasks_status_idx ON download_tasks(status);
CREATE INDEX download_tasks_created_at_idx ON download_tasks(created_at DESC);
CREATE INDEX download_tasks_protocol_idx ON download_tasks(protocol);

CREATE TABLE app_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    settings_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
