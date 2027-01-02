//! Production-readiness services for BloodFlow.
//!
//! The crate keeps SQLite maintenance, redacted diagnostics, and signed update
//! verification separate from the transfer engines. No service in this crate
//! silently installs an update or deletes a damaged database.

#![forbid(unsafe_code)]

mod diagnostics;
mod storage;
mod update;

pub use diagnostics::{
    DiagnosticCategory, DiagnosticEvent, DiagnosticLog, DiagnosticLogFile, DiagnosticWriter,
    DiagnosticsExport, redact_diagnostics,
};
pub use storage::{
    BackupInfo, IntegrityReport, backup_database, check_database_integrity, restore_database,
};
pub use update::{
    StagedUpdate, UpdateConsent, UpdateJournalState, UpdatePayload, UpdateService,
    UpdateTrustAnchor, VerifiedUpdate, current_platform, recover_interrupted_update,
    verify_update_envelope,
};

use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MaintenanceError {
    #[error("storage error: {0}")]
    Storage(#[from] nexus_storage::StorageError),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("could not access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid update metadata: {0}")]
    InvalidMetadata(String),
    #[error("update signature verification failed")]
    SignatureVerification,
    #[error("update consent does not match the reviewed offer")]
    ConsentRequired,
    #[error("update version policy rejected the candidate: {0}")]
    VersionPolicy(String),
    #[error("update network error: {0}")]
    Network(String),
    #[error("integrity verification failed: {0}")]
    Integrity(String),
    #[error("could not serialize diagnostic or update data: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl MaintenanceError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::InvalidMetadata(message.into())
    }
}
