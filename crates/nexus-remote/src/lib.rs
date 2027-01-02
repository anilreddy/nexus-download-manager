//! Optional, authenticated remote management for BloodFlow.
//!
//! This crate is a transport and lifecycle boundary. Download orchestration,
//! persistence and filesystem policy remain in the application and existing
//! engine crates. The default service is disabled and loopback-only.

#![forbid(unsafe_code)]

mod api;
mod auth;
mod dashboard;
mod events;
mod rate_limit;
mod service;
mod transfer;
mod types;

pub use auth::{
    AUTH_HEADER, AuthError, RemoteConnection, constant_time_eq, generate_token,
    load_or_create_token, valid_token,
};
pub use dashboard::dashboard_router;
pub use events::{DEFAULT_EVENT_CAPACITY, EventHub, ManagementEvent};
pub use rate_limit::RateLimiter;
pub use service::{RemoteError, RemoteService, RunningRemoteService};
pub use transfer::{
    RemoteBackupImportPlan, TransferError, create_backup, decode_backup, encode_backup,
    plan_import, read_backup, redact_source, write_backup,
};
pub use types::{
    BackupApplyResponse, BackupDownloadPreview, BackupPreviewResponse, CreateDownloadRequest,
    CreatedDownload, DownloadList, DownloadView, ExtensionListResponse, MAX_BODY_BYTES,
    MAX_DOWNLOADS_PER_PAGE, ManagementError, ManagementHandler, OperationResponse,
    RuleAuditResponse, ServiceStatus, SettingsView, StatisticsView, ValidatedDownloadRequest,
};

use axum::Router;

/// Combine the authenticated API with the static, same-origin dashboard.
/// Management endpoints never inherit permissive CORS headers.
pub fn router(
    handler: std::sync::Arc<dyn ManagementHandler>,
    token: String,
    settings: nexus_core::RemoteManagementSettings,
    events: EventHub,
) -> Router {
    let service = RemoteService::new(handler, settings, std::path::PathBuf::new(), events);
    dashboard_router().merge(service.router(token))
}
