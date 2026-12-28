//! Asynchronous SQLite persistence for NEXUS metadata and user settings.
//!
//! File contents are never stored here. All queries use bound parameters and
//! all database calls are async so callers can keep them off the UI thread.

#![forbid(unsafe_code)]

mod database;
mod repository;

pub use database::{Database, StorageError};
pub use repository::{DownloadRepository, SettingsRepository, StoredTorrentMetadata};
