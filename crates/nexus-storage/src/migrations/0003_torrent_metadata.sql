-- Phase 3: validated BitTorrent metadata and original metainfo bytes.
-- Existing download task and HTTP resume tables are intentionally unchanged.
CREATE TABLE torrent_metadata (
    task_id TEXT PRIMARY KEY REFERENCES download_tasks(id) ON DELETE CASCADE,
    info_hash TEXT NOT NULL,
    name TEXT NOT NULL,
    version TEXT NOT NULL CHECK (version IN ('v1', 'v2', 'hybrid')),
    piece_length INTEGER NOT NULL CHECK (piece_length > 0),
    total_size INTEGER NOT NULL CHECK (total_size >= 0),
    magnet_uri TEXT,
    metainfo BLOB
);

CREATE INDEX torrent_metadata_info_hash_idx ON torrent_metadata(info_hash);

CREATE TABLE torrent_files (
    task_id TEXT NOT NULL REFERENCES download_tasks(id) ON DELETE CASCADE,
    file_index INTEGER NOT NULL CHECK (file_index >= 0),
    path TEXT NOT NULL,
    size INTEGER NOT NULL CHECK (size >= 0),
    offset INTEGER NOT NULL CHECK (offset >= 0),
    priority TEXT NOT NULL CHECK (priority IN ('high', 'normal', 'low')),
    selected INTEGER NOT NULL CHECK (selected IN (0, 1)),
    padding INTEGER NOT NULL CHECK (padding IN (0, 1)),
    PRIMARY KEY (task_id, file_index)
);

CREATE INDEX torrent_files_task_idx ON torrent_files(task_id, file_index);

CREATE TABLE torrent_pieces (
    task_id TEXT NOT NULL REFERENCES download_tasks(id) ON DELETE CASCADE,
    piece_index INTEGER NOT NULL CHECK (piece_index >= 0),
    hash BLOB NOT NULL,
    PRIMARY KEY (task_id, piece_index),
    CHECK (length(hash) IN (20, 32))
);

CREATE INDEX torrent_pieces_task_idx ON torrent_pieces(task_id, piece_index);

CREATE TABLE torrent_trackers (
    task_id TEXT NOT NULL REFERENCES download_tasks(id) ON DELETE CASCADE,
    tier INTEGER NOT NULL CHECK (tier >= 0),
    url TEXT NOT NULL,
    PRIMARY KEY (task_id, tier, url)
);

CREATE INDEX torrent_trackers_task_idx ON torrent_trackers(task_id, tier, url);
