//! Asynchronous SQLite persistence for BloodFlow metadata and user settings.
//!
//! File contents are never stored here. All queries use bound parameters and
//! all database calls are async so callers can keep them off the UI thread.

#![forbid(unsafe_code)]

mod database;
mod phase4;
mod phase6;
mod repository;

pub use database::{Database, StorageError};
pub use phase4::Phase4Repository;
pub use phase6::{RuleAuditRecord, RuleAuditRepository};
pub use repository::{DownloadRepository, SettingsRepository, StoredTorrentMetadata};
