use crate::transfer::RemoteBackupImportPlan;
use async_trait::async_trait;
use nexus_core::{
    DownloadProtocol, DownloadStatistics, DownloadStatus, DownloadTask, ExtensionManifest,
    RemoteBackup, RemoteBackupPreview, RemoteManagementSettings, RemoteRule, RemoteRuleAuditEntry,
    Timestamp, calculate_statistics,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fmt,
    path::{Component, PathBuf},
};
use thiserror::Error;
use uuid::Uuid;

pub const MAX_BODY_BYTES: usize = 16 * 1024;
pub const MAX_SOURCE_BYTES: usize = 8 * 1024;
pub const MAX_DOWNLOADS_PER_PAGE: usize = 100;

/// The versioned request accepted by `POST /api/v1/downloads`.
///
/// Destinations are relative to the application's configured download root.
/// Absolute paths, parent traversal and filesystem URLs are rejected here so
/// the transport never becomes an arbitrary filesystem or command interface.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDownloadRequest {
    pub source: String,
    pub filename: Option<String>,
    pub destination: Option<PathBuf>,
    pub protocol: Option<DownloadProtocol>,
}

#[derive(Clone, Eq, PartialEq)]
pub struct ValidatedDownloadRequest {
    pub source: String,
    pub filename: Option<String>,
    /// Relative to the application download root, never an absolute path.
    pub destination: Option<PathBuf>,
    pub protocol: DownloadProtocol,
}

impl CreateDownloadRequest {
    pub fn validate(self) -> Result<ValidatedDownloadRequest, ManagementError> {
        if self.source.is_empty()
            || self.source.len() > MAX_SOURCE_BYTES
            || self.source.chars().any(char::is_control)
        {
            return Err(ManagementError::invalid(
                "source is empty, too long, or contains controls",
            ));
        }
        let source_url = url::Url::parse(self.source.trim()).ok();
        if source_url
            .as_ref()
            .is_some_and(|url| url.scheme() == "file")
        {
            return Err(ManagementError::invalid(
                "filesystem sources are not accepted by the management API",
            ));
        }
        let inferred = DownloadProtocol::from_source_uri(&self.source).ok_or_else(|| {
            ManagementError::invalid("source must be HTTP, HTTPS, a magnet, or a torrent URL")
        })?;
        if let Some(protocol) = self.protocol
            && protocol != inferred
        {
            return Err(ManagementError::invalid(
                "protocol does not match the source",
            ));
        }
        if let Some(url) = source_url {
            if matches!(url.scheme(), "http" | "https") {
                if url.host_str().is_none_or(str::is_empty) {
                    return Err(ManagementError::invalid("source URL has no host"));
                }
                if !url.username().is_empty() || url.password().is_some() {
                    return Err(ManagementError::invalid(
                        "credentials in source URLs are not supported",
                    ));
                }
                if !nexus_core::is_public_http_url(&url) {
                    return Err(ManagementError::invalid(
                        "private, local, or ambiguous download URLs are not allowed",
                    ));
                }
            } else if inferred == DownloadProtocol::BitTorrent
                && url.scheme() == "magnet"
                && url.query_pairs().any(|(key, _)| key == "tr")
            {
                return Err(ManagementError::invalid(
                    "tracker-bearing torrent sources are not allowed for strict downloads",
                ));
            }
        }
        let filename = self
            .filename
            .map(|filename| validate_filename(&filename))
            .transpose()?;
        let destination = self
            .destination
            .map(validate_relative_destination)
            .transpose()?;
        Ok(ValidatedDownloadRequest {
            source: self.source,
            filename,
            destination,
            protocol: inferred,
        })
    }
}

fn validate_filename(filename: &str) -> Result<String, ManagementError> {
    if filename.is_empty()
        || filename.len() > 200
        || filename.contains(['/', '\\'])
        || filename.contains("..")
        || filename.chars().any(char::is_control)
        || filename.trim() != filename
    {
        return Err(ManagementError::invalid("filename is unsafe"));
    }
    Ok(filename.to_owned())
}

fn validate_relative_destination(destination: PathBuf) -> Result<PathBuf, ManagementError> {
    if destination.as_os_str().is_empty()
        || destination.is_absolute()
        || destination.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(ManagementError::invalid(
            "destination must be a safe relative path",
        ));
    }
    Ok(destination)
}

/// A deliberately reduced representation of a download. Source URLs and
/// destination paths are not returned because they can contain credentials or
/// disclose the user's filesystem layout.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DownloadView {
    pub id: Uuid,
    pub filename: String,
    pub protocol: DownloadProtocol,
    pub status: DownloadStatus,
    pub total_size: u64,
    pub downloaded_bytes: u64,
    pub progress_percent: u8,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub error_code: Option<String>,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
}

impl DownloadView {
    pub fn from_task(task: &DownloadTask) -> Self {
        Self {
            id: task.id,
            filename: task.filename.clone(),
            protocol: task.protocol,
            status: task.status,
            total_size: task.total_size,
            downloaded_bytes: task.downloaded_bytes,
            progress_percent: task.progress_percent(),
            created_at: task.created_at,
            updated_at: task.updated_at,
            error_code: task.error.as_ref().map(|error| error.code.clone()),
            download_speed_bps: 0,
            upload_speed_bps: 0,
        }
    }

    pub fn with_speeds(mut self, download_speed_bps: u64, upload_speed_bps: u64) -> Self {
        self.download_speed_bps = download_speed_bps;
        self.upload_speed_bps = upload_speed_bps;
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DownloadList {
    pub downloads: Vec<DownloadView>,
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CreatedDownload {
    pub download: DownloadView,
    pub duplicate: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OperationResponse {
    pub ok: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StatisticsView {
    pub downloads: DownloadStatistics,
    pub failed_tasks: u64,
    pub service_uptime_seconds: u64,
}

impl StatisticsView {
    pub fn from_tasks(tasks: &[DownloadTask]) -> Self {
        Self {
            downloads: calculate_statistics(tasks),
            failed_tasks: tasks
                .iter()
                .filter(|task| task.status == DownloadStatus::Failed)
                .count() as u64,
            service_uptime_seconds: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStatus {
    #[default]
    Disabled,
    Starting,
    Running,
    Stopped,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SettingsView {
    pub enabled: bool,
    pub listen_address: String,
    pub port: u16,
    pub allow_non_loopback: bool,
    pub status: ServiceStatus,
    pub dashboard_path: String,
}

impl SettingsView {
    pub fn new(settings: &RemoteManagementSettings, status: ServiceStatus) -> Self {
        Self {
            enabled: settings.enabled,
            listen_address: settings.listen_address.clone(),
            port: settings.port,
            allow_non_loopback: settings.allow_non_loopback,
            status,
            dashboard_path: "/dashboard".to_owned(),
        }
    }
}

/// A non-secret summary of a server-held import preview. Source URLs and
/// absolute destination paths are deliberately excluded from this response.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackupDownloadPreview {
    pub id: Uuid,
    pub filename: String,
    pub protocol: DownloadProtocol,
    pub status: DownloadStatus,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackupPreviewResponse {
    pub preview_id: Uuid,
    pub summary: RemoteBackupPreview,
    pub downloads: Vec<BackupDownloadPreview>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackupApplyResponse {
    pub summary: RemoteBackupPreview,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RuleAuditResponse {
    pub entries: Vec<RemoteRuleAuditEntry>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ExtensionListResponse {
    pub extensions: Vec<ExtensionManifest>,
}

/// Application-owned operations used by the transport. Implementations must
/// validate destinations against the configured download root and must not
/// accept arbitrary paths or commands from the API.
#[async_trait]
pub trait ManagementHandler: Send + Sync + 'static {
    async fn list_downloads(&self) -> Result<Vec<DownloadTask>, ManagementError>;

    /// Bounded listing hook. The default preserves compatibility for small
    /// embedders; the desktop repository implementation overrides it with SQL
    /// pagination so large histories are never fully materialized per request.
    async fn list_downloads_page(
        &self,
        status: Option<DownloadStatus>,
        limit: u16,
        offset: u32,
    ) -> Result<(Vec<DownloadTask>, usize), ManagementError> {
        let mut tasks = self.list_downloads().await?;
        if let Some(status) = status {
            tasks.retain(|task| task.status == status);
        }
        let total = tasks.len();
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let tasks = tasks
            .into_iter()
            .skip(start)
            .take(usize::from(limit))
            .collect();
        Ok((tasks, total))
    }

    async fn get_download(&self, id: Uuid) -> Result<DownloadTask, ManagementError>;

    async fn create_download(
        &self,
        request: ValidatedDownloadRequest,
    ) -> Result<(DownloadTask, bool), ManagementError>;

    async fn pause_download(&self, id: Uuid) -> Result<(), ManagementError>;
    async fn resume_download(&self, id: Uuid) -> Result<(), ManagementError>;
    async fn cancel_download(&self, id: Uuid) -> Result<(), ManagementError>;

    /// Engine-reported rates keyed by task. The default is zero rather than an
    /// invented measurement; engines can provide download and upload rates.
    async fn download_speeds(&self) -> Result<HashMap<Uuid, (u64, u64)>, ManagementError> {
        Ok(HashMap::new())
    }

    async fn statistics(&self) -> Result<StatisticsView, ManagementError> {
        let tasks = self.list_downloads().await?;
        Ok(StatisticsView::from_tasks(&tasks))
    }

    /// Export metadata only. Implementations must redact credentials and never
    /// include file contents, authentication tokens, or resume temp paths.
    async fn export_backup(
        &self,
        _selected: Option<Vec<Uuid>>,
        _include_history: bool,
    ) -> Result<RemoteBackup, ManagementError> {
        Err(ManagementError::Failed)
    }

    /// Build a side-effect-free plan. The transport keeps the returned plan
    /// server-side so a client cannot alter tasks during the apply step.
    async fn preview_backup_import(
        &self,
        _backup: RemoteBackup,
    ) -> Result<RemoteBackupImportPlan, ManagementError> {
        Err(ManagementError::Failed)
    }

    /// Apply exactly the server-held plan from a previous preview. Implementations
    /// must persist tasks/settings atomically and must not start transfers.
    async fn apply_backup_import(
        &self,
        _plan: RemoteBackupImportPlan,
    ) -> Result<RemoteBackupPreview, ManagementError> {
        Err(ManagementError::Failed)
    }

    async fn list_rules(&self) -> Result<Vec<RemoteRule>, ManagementError> {
        Err(ManagementError::Failed)
    }

    async fn save_rules(&self, _rules: Vec<RemoteRule>) -> Result<(), ManagementError> {
        Err(ManagementError::Failed)
    }

    async fn list_rule_audit(
        &self,
        _task_id: Option<Uuid>,
        _limit: usize,
    ) -> Result<Vec<RemoteRuleAuditEntry>, ManagementError> {
        Err(ManagementError::Failed)
    }

    async fn list_extensions(&self) -> Result<Vec<ExtensionManifest>, ManagementError> {
        Ok(nexus_core::builtin_extension_manifests())
    }
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum ManagementError {
    #[error("download not found")]
    NotFound,
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("download conflict: {0}")]
    Conflict(String),
    #[error("the requested operation could not be completed")]
    Failed,
}

impl ManagementError {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::Invalid(_) => "invalid_request",
            Self::Conflict(_) => "conflict",
            Self::Failed => "operation_failed",
        }
    }

    pub fn status(&self) -> axum::http::StatusCode {
        match self {
            Self::NotFound => axum::http::StatusCode::NOT_FOUND,
            Self::Invalid(_) => axum::http::StatusCode::BAD_REQUEST,
            Self::Conflict(_) => axum::http::StatusCode::CONFLICT,
            Self::Failed => axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Internal failures are intentionally not exposed to remote clients.
    pub fn public_message(&self) -> String {
        match self {
            Self::NotFound => "download not found".to_owned(),
            Self::Invalid(message) | Self::Conflict(message) => message.clone(),
            Self::Failed => "the requested operation could not be completed".to_owned(),
        }
    }
}

impl fmt::Debug for ValidatedDownloadRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ValidatedDownloadRequest")
            .field("source", &"<redacted>")
            .field("filename", &self.filename)
            .field("destination", &self.destination)
            .field("protocol", &self.protocol)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_requests_reject_traversal_and_credentials() {
        let request = CreateDownloadRequest {
            source: "https://user:secret@example.com/file.zip".to_owned(),
            filename: None,
            destination: None,
            protocol: None,
        };
        assert!(matches!(
            request.validate(),
            Err(ManagementError::Invalid(_))
        ));

        let request = CreateDownloadRequest {
            source: "https://example.com/file.zip".to_owned(),
            filename: Some("../../secret".to_owned()),
            destination: Some(PathBuf::from("../outside")),
            protocol: None,
        };
        assert!(matches!(
            request.validate(),
            Err(ManagementError::Invalid(_))
        ));
    }

    #[test]
    fn http_sources_reject_bracketed_private_ipv6() {
        for source in [
            "http://[::1]/file",
            "http://[::ffff:127.0.0.1]/file",
            "http://[2001:db8::1]/file",
        ] {
            let request = CreateDownloadRequest {
                source: source.to_owned(),
                filename: None,
                destination: None,
                protocol: None,
            };
            assert!(
                matches!(request.validate(), Err(ManagementError::Invalid(_))),
                "accepted {source}"
            );
        }
    }

    #[test]
    fn torrent_sources_use_the_untrusted_network_policy() {
        for source in [
            "http://127.0.0.1/file.torrent",
            "http://[::1]/file.torrent",
            "FILE:///tmp/secret.torrent",
            "magnet:?xt=urn:btih:abcdef&tr=http://127.0.0.1/announce",
        ] {
            let request = CreateDownloadRequest {
                source: source.to_owned(),
                filename: None,
                destination: None,
                protocol: None,
            };
            assert!(
                matches!(request.validate(), Err(ManagementError::Invalid(_))),
                "accepted {source}"
            );
        }
        for source in [
            "https://example.com/file.torrent",
            "magnet:?xt=urn:btih:abcdef",
        ] {
            let request = CreateDownloadRequest {
                source: source.to_owned(),
                filename: None,
                destination: None,
                protocol: None,
            };
            assert!(request.validate().is_ok(), "rejected {source}");
        }
    }

    #[test]
    fn torrent_sources_are_supported_without_filesystem_access() {
        let request = CreateDownloadRequest {
            source: "magnet:?xt=urn:btih:abcdef".to_owned(),
            filename: None,
            destination: Some(PathBuf::from("torrents")),
            protocol: None,
        };
        let validated = request.validate().unwrap();
        assert_eq!(validated.protocol, DownloadProtocol::BitTorrent);
        assert_eq!(validated.destination, Some(PathBuf::from("torrents")));
    }

    #[test]
    fn views_do_not_expose_source_or_destination() {
        let mut task = DownloadTask::new(
            "file.zip",
            "https://example.com/file.zip",
            DownloadProtocol::Https,
            "/private/downloads",
        )
        .unwrap();
        task.source_uri = "https://user:secret@example.com/file.zip".to_owned();
        let json = serde_json::to_string(&DownloadView::from_task(&task)).unwrap();
        assert!(!json.contains("secret"));
        assert!(!json.contains("private"));
        assert!(!json.contains("source_uri"));
    }
}
