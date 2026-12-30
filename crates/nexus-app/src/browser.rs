use crate::{
    engines::WorkerEngines, remote::resolve_destination, rule_application::RuleApplication,
};
use async_trait::async_trait;
use nexus_browser::{
    BridgeError, BrowserBridge, BrowserConnection, BrowserHandler, SubmissionResponse,
    ValidatedCapture, ValidatedDownload,
};
use nexus_core::{
    DownloadProtocol, DownloadStatus, DownloadTask, Phase4Settings, QueueItem,
    RemoteRuleEvaluation, TaskOrganisation, UserSettings,
    duplicate_key as normalized_duplicate_key,
};
use nexus_platform::validate_destination;
use nexus_storage::{Database, DownloadRepository, Phase4Repository, RuleAuditRepository};
use nexus_ui::UiCommand;
use std::{
    io::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{
    sync::{Mutex, RwLock, mpsc},
    task::JoinHandle,
};
use uuid::Uuid;

/// Connects validated browser requests to the existing download engines and
/// Phase 4 metadata repositories. No request URL, header value or bridge token
/// is logged by this handler.
pub struct DesktopBrowserHandler {
    engine: Arc<WorkerEngines>,
    downloads: Arc<DownloadRepository>,
    phase4: Phase4Repository,
    audit: RuleAuditRepository,
    settings_state: Arc<RwLock<UserSettings>>,
    default_directory: Arc<RwLock<PathBuf>>,
    commands: mpsc::Sender<UiCommand>,
    submissions: Mutex<()>,
}

fn ensure_strict_duplicate(task: &DownloadTask) -> Result<(), BridgeError> {
    if task.resume.strict_network {
        Ok(())
    } else {
        Err(BridgeError::InvalidPayload(
            "existing download does not use the strict network policy".to_owned(),
        ))
    }
}

impl DesktopBrowserHandler {
    pub fn new(
        engine: Arc<WorkerEngines>,
        downloads: Arc<DownloadRepository>,
        phase4: Phase4Repository,
        database: Database,
        settings: UserSettings,
        commands: mpsc::Sender<UiCommand>,
    ) -> Self {
        Self {
            engine,
            downloads,
            phase4,
            audit: RuleAuditRepository::new(database),
            settings_state: Arc::new(RwLock::new(settings.clone())),
            default_directory: Arc::new(RwLock::new(settings.default_directory.clone())),
            commands,
            submissions: Mutex::new(()),
        }
    }

    pub async fn set_settings(&self, settings: UserSettings) {
        *self.default_directory.write().await = settings.default_directory.clone();
        *self.settings_state.write().await = settings;
    }

    fn rule_application(&self) -> RuleApplication<'_> {
        RuleApplication::new(&self.phase4, &self.audit)
    }

    async fn cleanup_task(&self, task_id: Uuid) {
        let _ = self.engine.cancel(task_id, &[], &self.downloads).await;
        let _ = self.downloads.delete_task(task_id).await;
    }

    fn publish_task(&self, task: &DownloadTask) {
        let _ = self
            .commands
            .try_send(UiCommand::TaskCreated(Box::new(task.clone())));
    }
}

#[async_trait]
impl BrowserHandler for DesktopBrowserHandler {
    async fn capture(&self, _request: ValidatedCapture) -> Result<(), BridgeError> {
        // Navigation capture is deliberately bounded and does not create a
        // download. The explicit context-menu submission uses `submit`.
        Ok(())
    }

    async fn submit(&self, request: ValidatedDownload) -> Result<SubmissionResponse, BridgeError> {
        let _submission_guard = self.submissions.lock().await;
        let ValidatedDownload {
            url,
            filename,
            queue_id,
            category_id,
            destination,
            tags,
            duplicate_key,
            headers,
        } = request;
        if !headers.is_empty() {
            return Err(BridgeError::InvalidPayload(
                "desktop browser header forwarding is not supported".to_owned(),
            ));
        }
        // A validated browser request never carries a caller-selected key;
        // ignore one if another embedder constructs the type directly. The
        // core helper derives a non-reversible key from safe URL components.
        let _ = duplicate_key;
        let key = normalized_duplicate_key(url.as_str());
        if let Some(task_id) = self
            .phase4
            .get_browser_submission(&key)
            .await
            .map_err(|_| BridgeError::SubmissionFailed)?
        {
            let existing = self
                .downloads
                .get_task(task_id)
                .await
                .map_err(|_| BridgeError::SubmissionFailed)?
                .ok_or(BridgeError::SubmissionFailed)?;
            ensure_strict_duplicate(&existing)?;
            return Ok(SubmissionResponse {
                task_id,
                duplicate: true,
            });
        }

        // Also suppress a URL that predates the browser-submission table.
        let existing_tasks = self
            .downloads
            .list_tasks()
            .await
            .map_err(|_| BridgeError::SubmissionFailed)?;
        if let Some(existing) = existing_tasks
            .iter()
            .find(|task| normalized_duplicate_key(task.source_uri.as_str()) == key)
        {
            ensure_strict_duplicate(existing)?;
            let _ = self
                .phase4
                .record_browser_submission(&key, existing.id)
                .await;
            self.publish_task(existing);
            return Ok(SubmissionResponse {
                task_id: existing.id,
                duplicate: true,
            });
        }

        if let Some(queue_id) = queue_id {
            self.phase4
                .get_queue(queue_id)
                .await
                .map_err(|_| BridgeError::SubmissionFailed)?
                .ok_or_else(|| BridgeError::InvalidPayload("unknown queue".to_owned()))?;
        }
        let mut category = match category_id {
            Some(category_id) => Some(
                self.phase4
                    .list_categories()
                    .await
                    .map_err(|_| BridgeError::SubmissionFailed)?
                    .into_iter()
                    .find(|category| category.id == category_id)
                    .ok_or_else(|| BridgeError::InvalidPayload("unknown category".to_owned()))?,
            ),
            None => None,
        };
        let default_directory = self.default_directory.read().await.clone();
        let destination = if let Some(relative) = destination {
            // Browser-supplied destinations are relative to the approved
            // download root. Configured category/default directories remain
            // explicit desktop settings and are handled separately below.
            let root = validate_destination(&default_directory)
                .map_err(|_| BridgeError::InvalidPayload("invalid download root".to_owned()))?;
            let root = tokio::fs::canonicalize(root)
                .await
                .map_err(|_| BridgeError::InvalidPayload("invalid download root".to_owned()))?;
            resolve_destination(&root, Some(relative))
                .await
                .map_err(|_| BridgeError::InvalidPayload("invalid destination".to_owned()))?
        } else {
            let destination = category
                .as_ref()
                .map(|category| category.destination.clone())
                .unwrap_or_else(|| default_directory.clone());
            validate_destination(&destination)
                .map_err(|_| BridgeError::InvalidPayload("invalid destination".to_owned()))?
        };
        let protocol = match url.scheme() {
            "http" => DownloadProtocol::Http,
            "https" => DownloadProtocol::Https,
            _ => {
                return Err(BridgeError::InvalidPayload(
                    "only HTTP and HTTPS downloads are supported".to_owned(),
                ));
            }
        };
        let mut task = DownloadTask::new(
            filename.unwrap_or_else(|| "download".to_owned()),
            url.as_str(),
            protocol,
            destination,
        )
        .map_err(|_| BridgeError::InvalidPayload("invalid download task".to_owned()))?;
        task.resume.strict_network = true;
        let evaluation: RemoteRuleEvaluation = {
            let settings = self.settings_state.read().await.clone();
            self.rule_application()
                .evaluate(&task, &settings.remote_rules)
                .map_err(|_| {
                    BridgeError::InvalidPayload("invalid remote rule evaluation".to_owned())
                })?
        };
        if let Some(relative) = evaluation.destination.clone() {
            let root = validate_destination(&default_directory)
                .map_err(|_| BridgeError::InvalidPayload("invalid download root".to_owned()))?;
            let root = tokio::fs::canonicalize(root)
                .await
                .map_err(|_| BridgeError::InvalidPayload("invalid download root".to_owned()))?;
            task.destination = resolve_destination(&root, Some(relative))
                .await
                .map_err(|_| BridgeError::InvalidPayload("invalid rule destination".to_owned()))?;
        } else if let Some(category_id) = evaluation.category_id {
            let rule_category = self
                .phase4
                .list_categories()
                .await
                .map_err(|_| BridgeError::SubmissionFailed)?
                .into_iter()
                .find(|category| category.id == category_id)
                .ok_or_else(|| BridgeError::InvalidPayload("unknown category".to_owned()))?;
            task.destination = validate_destination(&rule_category.destination).map_err(|_| {
                BridgeError::InvalidPayload("invalid category destination".to_owned())
            })?;
            category = Some(rule_category);
        }
        let queue_id = evaluation
            .priority_queue_id
            .or(evaluation.bandwidth_queue_id)
            .or(queue_id);
        self.rule_application()
            .validate_references(&evaluation)
            .await
            .map_err(|_| BridgeError::InvalidPayload("invalid rule reference".to_owned()))?;
        if queue_id.is_some() {
            task.status = DownloadStatus::Queued;
        }
        let task_id = task.id;
        let created = match self.engine.create_task(task).await {
            Ok(created) => created,
            Err(_) => {
                self.cleanup_task(task_id).await;
                return Err(BridgeError::SubmissionFailed);
            }
        };

        let metadata_result = async {
            let mut organisation = TaskOrganisation::new(created.id);
            organisation.category_id = category.as_ref().map(|category| category.id);
            organisation.tags = tags.clone();
            self.phase4
                .upsert_organisation(&organisation)
                .await
                .map_err(|_| BridgeError::SubmissionFailed)?;
            if let Some(queue_id) = queue_id {
                let items = self
                    .phase4
                    .list_queue_items_for(queue_id)
                    .await
                    .map_err(|_| BridgeError::SubmissionFailed)?;
                let position =
                    u32::try_from(items.len()).map_err(|_| BridgeError::SubmissionFailed)?;
                self.phase4
                    .put_queue_item(&QueueItem::new(created.id, queue_id, position))
                    .await
                    .map_err(|_| BridgeError::SubmissionFailed)?;
            }
            self.phase4
                .record_browser_submission(&key, created.id)
                .await
                .map_err(|_| BridgeError::SubmissionFailed)
        }
        .await;
        let owner = match metadata_result {
            Ok(owner) => owner,
            Err(error) => {
                self.cleanup_task(created.id).await;
                return Err(error);
            }
        };
        if owner != created.id {
            self.cleanup_task(created.id).await;
            return Ok(SubmissionResponse {
                task_id: owner,
                duplicate: true,
            });
        }
        if let Err(error) = self
            .rule_application()
            .apply_metadata(created.id, &evaluation)
            .await
        {
            tracing::warn!(error = %error, "browser rule application failed");
            self.cleanup_task(created.id).await;
            return Err(BridgeError::SubmissionFailed);
        }
        self.publish_task(&created);
        Ok(SubmissionResponse {
            task_id: created.id,
            duplicate: false,
        })
    }
}

/// Owns the optional loopback listener and its user-only connection file.
/// Dropping the runtime aborts the server task and removes stale connection
/// details, while the token file remains available for the next launch.
pub struct BrowserRuntime {
    task: Option<JoinHandle<()>>,
    requested_port: u16,
    connection: Option<BrowserConnection>,
    token_path: PathBuf,
    connection_path: PathBuf,
}

impl BrowserRuntime {
    pub fn new(token_path: PathBuf, connection_path: PathBuf) -> Self {
        Self {
            task: None,
            requested_port: 0,
            connection: None,
            token_path,
            connection_path,
        }
    }

    pub async fn configure(
        &mut self,
        settings: &Phase4Settings,
        handler: Arc<DesktopBrowserHandler>,
    ) -> Result<Option<BrowserConnection>, BridgeError> {
        if !settings.browser_integration_enabled {
            self.stop();
            return Ok(None);
        }
        if self.requested_port == settings.browser_bridge_port
            && self.connection.is_some()
            && self.task.as_ref().is_some_and(|task| !task.is_finished())
        {
            return Ok(self.connection.clone());
        }
        self.stop();

        let token = load_or_create_browser_token(&self.token_path).map_err(BridgeError::Io)?;
        let bridge = BrowserBridge::new(handler, token.clone(), settings.browser_bridge_port)?
            .with_allowed_extension_origins(settings.browser_extension_origins.clone())?;
        let running = bridge.bind().await?;
        let connection = BrowserConnection::new(token, running.address.port())?;
        connection
            .write_to(&self.connection_path)
            .map_err(BridgeError::Io)?;
        let task = tokio::spawn(async move {
            if let Err(error) = running.serve().await {
                tracing::warn!(error = %error, "browser bridge stopped");
            }
        });
        self.requested_port = settings.browser_bridge_port;
        self.connection = Some(connection.clone());
        self.task = Some(task);
        Ok(Some(connection))
    }

    pub fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.connection = None;
        let _ = std::fs::remove_file(&self.connection_path);
    }
}

impl Drop for BrowserRuntime {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Load a token from a separate, user-only data file or create one once. The
/// token is never written to Phase 4 settings JSON or included in log messages.
pub fn load_or_create_browser_token(path: &Path) -> std::io::Result<String> {
    if let Ok(existing) = std::fs::read_to_string(path)
        && valid_token(existing.trim())
    {
        restrict_file_permissions(path)?;
        return Ok(existing.trim().to_owned());
    }
    let token = BrowserBridge::generate_token();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    restrict_file_permissions(path)?;
    file.write_all(token.as_bytes())?;
    file.sync_all()?;
    Ok(token)
}

fn restrict_file_permissions(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

fn valid_token(token: &str) -> bool {
    (32..=256).contains(&token.len())
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_submission_requires_an_already_strict_task() {
        let mut task = DownloadTask::new(
            "file.bin",
            "https://example.com/file.bin",
            DownloadProtocol::Https,
            "/tmp",
        )
        .unwrap();
        assert!(ensure_strict_duplicate(&task).is_err());
        task.resume.strict_network = true;
        assert!(ensure_strict_duplicate(&task).is_ok());
    }

    #[test]
    fn token_validation_matches_bridge_constraints() {
        assert!(valid_token(&"a".repeat(32)));
        assert!(!valid_token("short"));
        assert!(!valid_token(&"a".repeat(257)));
        assert!(!valid_token(&format!("{}!", "a".repeat(32))));
    }

    #[test]
    fn token_file_is_reused_and_has_restrictive_permissions() {
        let path = std::env::temp_dir().join(format!("nexus-browser-token-{}", Uuid::new_v4()));
        let first = load_or_create_browser_token(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let second = load_or_create_browser_token(&path).unwrap();
        assert_eq!(first, second);
        assert!(valid_token(&first));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_file(path);
    }
}
