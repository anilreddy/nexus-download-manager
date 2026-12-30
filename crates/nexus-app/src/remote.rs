use crate::{engines::WorkerEngines, rule_application::RuleApplication, scheduling::resume_task};
use async_trait::async_trait;
use nexus_core::{
    DownloadStatus, DownloadTask, ExtensionManifest, RemoteBackup, RemoteManagementSettings,
    RemoteRule, RemoteRuleAuditEntry, RemoteRuleEvaluation, Timestamp, UserSettings, duplicate_key,
};
use nexus_platform::validate_destination;
use nexus_remote::{
    EventHub, ManagementError, ManagementHandler, RemoteBackupImportPlan, RemoteConnection,
    RemoteError, RemoteService, StatisticsView, ValidatedDownloadRequest, create_backup,
    encode_backup, plan_import,
};
use nexus_storage::{
    Database, DownloadRepository, Phase4Repository, RuleAuditRepository, SettingsRepository,
};
use nexus_ui::{RemoteConnectionState, UiCommand};
use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Mutex, RwLock, mpsc, watch},
    task::JoinHandle,
};
use uuid::Uuid;

/// Adapts the versioned transport to the existing worker engines and SQLite
/// repository. No independent download state or engine is introduced here.
pub struct DesktopRemoteHandler {
    engine: Arc<WorkerEngines>,
    downloads: Arc<DownloadRepository>,
    settings_repository: SettingsRepository,
    phase4: Phase4Repository,
    audit: RuleAuditRepository,
    settings_state: Arc<RwLock<UserSettings>>,
    default_directory: Arc<RwLock<PathBuf>>,
    commands: mpsc::Sender<UiCommand>,
    submissions: Mutex<()>,
}

fn ensure_strict_duplicate(task: &DownloadTask) -> Result<(), ManagementError> {
    if task.resume.strict_network {
        Ok(())
    } else {
        Err(ManagementError::Conflict(
            "existing download does not use the strict network policy".to_owned(),
        ))
    }
}

fn prepare_imported_tasks(tasks: &mut [DownloadTask]) -> Result<(), ManagementError> {
    for task in tasks {
        if !task.protocol.accepts_source(&task.source_uri) {
            return Err(ManagementError::invalid(
                "import contains a mismatched source and protocol",
            ));
        }
        let source = url::Url::parse(&task.source_uri)
            .map_err(|_| ManagementError::invalid("import contains an invalid source"))?;
        if source.scheme() == "file" {
            return Err(ManagementError::invalid(
                "import contains a filesystem source",
            ));
        }
        if matches!(source.scheme(), "http" | "https") && !nexus_core::is_public_http_url(&source) {
            return Err(ManagementError::invalid(
                "import contains an unsafe download source",
            ));
        }
        if task.protocol == nexus_core::DownloadProtocol::BitTorrent
            && source.scheme() == "magnet"
            && source.query_pairs().any(|(key, _)| key == "tr")
        {
            return Err(ManagementError::invalid(
                "import contains a tracker-bearing strict torrent source",
            ));
        }
        if nexus_remote::redact_source(&task.source_uri).1 {
            return Err(ManagementError::invalid(
                "import contains a redacted source",
            ));
        }
        if !task.status.is_terminal() {
            // Imported partial metadata is never resumed automatically.
            task.status = DownloadStatus::Paused;
            task.resume = Default::default();
            task.updated_at = Timestamp::now();
        }
        // Resetting imported resume metadata must not reset the trust
        // boundary either. Every remote-imported task remains strict,
        // including terminal history that may be resumed later.
        task.resume.strict_network = true;
    }
    Ok(())
}

fn ensure_import_is_new(
    tasks: &[DownloadTask],
    existing: &[DownloadTask],
) -> Result<(), ManagementError> {
    let ids = existing.iter().map(|task| task.id).collect::<HashSet<_>>();
    let keys = existing
        .iter()
        .map(|task| duplicate_key(&task.source_uri))
        .collect::<HashSet<_>>();
    let mut planned_ids = HashSet::new();
    let mut planned_keys = HashSet::new();
    for task in tasks {
        let key = duplicate_key(&task.source_uri);
        if ids.contains(&task.id)
            || keys.contains(&key)
            || !planned_ids.insert(task.id)
            || !planned_keys.insert(key)
        {
            return Err(ManagementError::Conflict(
                "the import now contains a duplicate; preview it again".to_owned(),
            ));
        }
    }
    Ok(())
}

async fn validate_import_destinations(
    tasks: &[DownloadTask],
    root: &Path,
) -> Result<(), ManagementError> {
    let canonical_root = resolve_destination(root, None).await?;
    for task in tasks {
        // The configured root itself may be reached through a platform symlink
        // (notably /var on macOS). Normalize that prefix without canonicalizing
        // the destination's own components, which must still reject symlinks.
        let relative = task
            .destination
            .strip_prefix(root)
            .or_else(|_| task.destination.strip_prefix(&canonical_root))
            .map_err(|_| {
                ManagementError::invalid("import destination escapes the download root")
            })?;
        let normalized_destination = if relative.as_os_str().is_empty() {
            canonical_root.clone()
        } else {
            canonical_root.join(relative)
        };
        let resolved = if relative.as_os_str().is_empty() {
            canonical_root.clone()
        } else {
            resolve_destination(&canonical_root, Some(relative.to_path_buf())).await?
        };
        if resolved != normalized_destination {
            return Err(ManagementError::Conflict(
                "import destination changed or contains a symlink; preview it again".to_owned(),
            ));
        }
    }
    Ok(())
}

impl DesktopRemoteHandler {
    pub fn new(
        engine: Arc<WorkerEngines>,
        downloads: Arc<DownloadRepository>,
        database: Database,
        settings: UserSettings,
        commands: mpsc::Sender<UiCommand>,
    ) -> Self {
        Self {
            engine,
            downloads,
            settings_repository: SettingsRepository::new(database.clone()),
            phase4: Phase4Repository::new(database.clone()),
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

    async fn current_settings(&self) -> UserSettings {
        self.settings_state.read().await.clone()
    }

    async fn download_root(&self) -> Result<PathBuf, ManagementError> {
        let root = self.default_directory.read().await.clone();
        let root = validate_destination(&root).map_err(|_| {
            ManagementError::Invalid("the configured download root is unavailable".to_owned())
        })?;
        tokio::fs::canonicalize(root).await.map_err(|_| {
            ManagementError::Invalid("the download root cannot be canonicalized".to_owned())
        })
    }

    fn rule_application(&self) -> RuleApplication<'_> {
        RuleApplication::new(&self.phase4, &self.audit)
    }

    async fn evaluate_task(
        &self,
        task: &DownloadTask,
    ) -> Result<RemoteRuleEvaluation, ManagementError> {
        let settings = self.current_settings().await;
        self.rule_application()
            .evaluate(task, &settings.remote_rules)
            .map_err(ManagementError::invalid)
    }

    async fn cleanup_failed_task(&self, task_id: Uuid) {
        let _ = self.engine.cancel(task_id, &[], &self.downloads).await;
        let _ = self.downloads.delete_task(task_id).await;
    }

    async fn refresh(&self) {
        if self.commands.try_send(UiCommand::RefreshTasks).is_err() {
            tracing::warn!("remote task refresh queue is full");
        }
    }

    async fn destination(&self, relative: Option<PathBuf>) -> Result<PathBuf, ManagementError> {
        let root = self.default_directory.read().await.clone();
        resolve_destination(&root, relative).await
    }

    async fn operate(&self, id: Uuid, operation: RemoteOperation) -> Result<(), ManagementError> {
        let task = self
            .downloads
            .get_task(id)
            .await
            .map_err(|_| ManagementError::Failed)?
            .ok_or(ManagementError::NotFound)?;
        let tasks = std::slice::from_ref(&task);
        let result = match operation {
            RemoteOperation::Pause => self
                .engine
                .pause(id, tasks, &self.downloads)
                .await
                .map_err(|error| error.to_string()),
            RemoteOperation::Resume => {
                if !task.resume.strict_network {
                    return Err(ManagementError::Conflict(
                        "legacy downloads must be resumed from the desktop explicitly".to_owned(),
                    ));
                }
                let global_limit =
                    u32::from(self.current_settings().await.max_concurrent_downloads);
                resume_task(
                    &self.engine,
                    id,
                    tasks,
                    &self.downloads,
                    &self.phase4,
                    global_limit,
                )
                .await
            }
            RemoteOperation::Cancel => self
                .engine
                .cancel(id, tasks, &self.downloads)
                .await
                .map_err(|error| error.to_string()),
        };
        result.map_err(|error| {
            tracing::warn!(error = %error, "remote engine operation failed");
            ManagementError::Failed
        })?;
        self.refresh().await;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum RemoteOperation {
    Pause,
    Resume,
    Cancel,
}

#[async_trait]
impl ManagementHandler for DesktopRemoteHandler {
    async fn list_downloads(&self) -> Result<Vec<DownloadTask>, ManagementError> {
        self.downloads
            .list_tasks()
            .await
            .map_err(|_| ManagementError::Failed)
    }

    async fn list_downloads_page(
        &self,
        status: Option<DownloadStatus>,
        limit: u16,
        offset: u32,
    ) -> Result<(Vec<DownloadTask>, usize), ManagementError> {
        self.downloads
            .list_tasks_page(status, limit, offset)
            .await
            .map_err(|_| ManagementError::Failed)
    }

    async fn get_download(&self, id: Uuid) -> Result<DownloadTask, ManagementError> {
        self.downloads
            .get_task(id)
            .await
            .map_err(|_| ManagementError::Failed)?
            .ok_or(ManagementError::NotFound)
    }

    async fn create_download(
        &self,
        request: ValidatedDownloadRequest,
    ) -> Result<(DownloadTask, bool), ManagementError> {
        let _submission_guard = self.submissions.lock().await;
        let key = duplicate_key(&request.source);
        let existing = self
            .downloads
            .list_tasks()
            .await
            .map_err(|_| ManagementError::Failed)?
            .into_iter()
            .find(|task| duplicate_key(&task.source_uri) == key);
        if let Some(existing) = existing {
            ensure_strict_duplicate(&existing)?;
            return Ok((existing, true));
        }
        let destination = self.destination(request.destination).await?;
        let filename = request.filename.unwrap_or_else(|| "download".to_owned());
        let mut task = DownloadTask::new(filename, request.source, request.protocol, destination)
            .map_err(|_| ManagementError::Invalid("invalid download task".to_owned()))?;
        task.resume.strict_network = true;
        let evaluation = self.evaluate_task(&task).await?;
        if let Some(relative) = evaluation.destination.clone() {
            let root = self.download_root().await?;
            task.destination = resolve_destination(&root, Some(relative)).await?;
        }
        if evaluation.priority_queue_id.is_some() || evaluation.bandwidth_queue_id.is_some() {
            task.status = DownloadStatus::Queued;
        }
        self.rule_application()
            .validate_references(&evaluation)
            .await
            .map_err(ManagementError::invalid)?;
        let created = self.engine.create_task(task).await.map_err(|error| {
            tracing::warn!(error = %error, "remote download creation failed");
            ManagementError::Failed
        })?;
        if let Err(error) = self
            .rule_application()
            .apply_metadata(created.id, &evaluation)
            .await
        {
            tracing::warn!(error = %error, "remote rule application failed");
            self.cleanup_failed_task(created.id).await;
            return Err(ManagementError::Failed);
        }
        self.refresh().await;
        Ok((created, false))
    }

    async fn pause_download(&self, id: Uuid) -> Result<(), ManagementError> {
        self.operate(id, RemoteOperation::Pause).await
    }

    async fn resume_download(&self, id: Uuid) -> Result<(), ManagementError> {
        self.operate(id, RemoteOperation::Resume).await
    }

    async fn cancel_download(&self, id: Uuid) -> Result<(), ManagementError> {
        self.operate(id, RemoteOperation::Cancel).await
    }

    async fn download_speeds(&self) -> Result<HashMap<Uuid, (u64, u64)>, ManagementError> {
        Ok(self.engine.speed_details().await)
    }

    async fn statistics(&self) -> Result<StatisticsView, ManagementError> {
        let tasks = self.list_downloads().await?;
        let mut statistics = StatisticsView::from_tasks(&tasks);
        let speeds = self.engine.speed_details().await;
        statistics.downloads.download_speed_bps = speeds
            .values()
            .fold(0_u64, |total, rates| total.saturating_add(rates.0));
        statistics.downloads.upload_speed_bps = speeds
            .values()
            .fold(0_u64, |total, rates| total.saturating_add(rates.1));
        Ok(statistics)
    }

    async fn export_backup(
        &self,
        selected: Option<Vec<Uuid>>,
        include_history: bool,
    ) -> Result<RemoteBackup, ManagementError> {
        let tasks = self.list_downloads().await?;
        let settings = self.current_settings().await;
        let selected = selected.map(|ids| ids.into_iter().collect::<HashSet<_>>());
        let backup = create_backup(&tasks, &settings, selected.as_ref(), include_history);
        encode_backup(&backup).map_err(|error| {
            tracing::warn!(error = %error, "remote backup could not be encoded");
            ManagementError::Failed
        })?;
        Ok(backup)
    }

    async fn preview_backup_import(
        &self,
        backup: RemoteBackup,
    ) -> Result<RemoteBackupImportPlan, ManagementError> {
        let existing = self.list_downloads().await?;
        let current = self.current_settings().await;
        let root = self.download_root().await?;
        plan_import(&backup, &existing, &root, &current)
            .map_err(|error| ManagementError::invalid(error.to_string()))
    }

    async fn apply_backup_import(
        &self,
        plan: RemoteBackupImportPlan,
    ) -> Result<nexus_core::RemoteBackupPreview, ManagementError> {
        let _submission_guard = self.submissions.lock().await;
        let root = self.download_root().await?;
        if root != plan.current_root {
            return Err(ManagementError::Conflict(
                "the download root changed; preview the import again".to_owned(),
            ));
        }
        let existing = self.list_downloads().await?;
        ensure_import_is_new(&plan.tasks, &existing)?;
        let mut tasks = plan.tasks.clone();
        prepare_imported_tasks(&mut tasks)?;
        validate_import_destinations(&tasks, &root).await?;
        let next_settings = plan.settings.clone();
        self.downloads
            .import_tasks_and_settings(&tasks, &next_settings)
            .await
            .map_err(|error| {
                tracing::warn!(error = %error, "atomic remote import failed");
                ManagementError::Failed
            })?;
        self.set_settings(next_settings).await;
        self.refresh().await;
        Ok(plan.preview)
    }

    async fn list_rules(&self) -> Result<Vec<RemoteRule>, ManagementError> {
        Ok(self.current_settings().await.remote_rules)
    }

    async fn save_rules(&self, rules: Vec<RemoteRule>) -> Result<(), ManagementError> {
        let _submission_guard = self.submissions.lock().await;
        let mut next = self.current_settings().await;
        next.remote_rules = rules;
        next.validate()
            .map_err(|error| ManagementError::invalid(error.to_string()))?;
        self.settings_repository
            .save_settings(&next)
            .await
            .map_err(|error| {
                tracing::warn!(error = %error, "could not persist remote rules");
                ManagementError::Failed
            })?;
        self.set_settings(next).await;
        Ok(())
    }

    async fn list_rule_audit(
        &self,
        task_id: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<RemoteRuleAuditEntry>, ManagementError> {
        self.audit
            .list(task_id, limit)
            .await
            .map(|records| records.into_iter().map(|record| record.entry).collect())
            .map_err(|error| {
                tracing::warn!(error = %error, "could not read remote rule audit");
                ManagementError::Failed
            })
    }

    async fn list_extensions(&self) -> Result<Vec<ExtensionManifest>, ManagementError> {
        let configured = self.current_settings().await.extensions;
        if configured.is_empty() {
            Ok(nexus_core::builtin_extension_manifests())
        } else {
            Ok(configured)
        }
    }
}

/// Resolve a user-supplied relative destination without following a symlink
/// outside the canonical download root. Each component is checked before any
/// further directory creation, which also protects against symlink races to a
/// reasonable extent without granting arbitrary filesystem access.
pub(crate) async fn resolve_destination(
    root: &Path,
    relative: Option<PathBuf>,
) -> Result<PathBuf, ManagementError> {
    let root = validate_destination(root).map_err(|_| {
        ManagementError::Invalid("the configured download root is unavailable".to_owned())
    })?;
    let root = tokio::fs::canonicalize(root).await.map_err(|_| {
        ManagementError::Invalid("the download root cannot be canonicalized".to_owned())
    })?;
    let Some(relative) = relative else {
        return Ok(root);
    };
    if relative.as_os_str().is_empty()
        || relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return Err(ManagementError::invalid(
            "destination must be a safe relative path",
        ));
    }
    let mut current = root.clone();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            continue;
        };
        current.push(part);
        match tokio::fs::canonicalize(&current).await {
            Ok(canonical) => {
                if !canonical.starts_with(&root) {
                    return Err(ManagementError::invalid(
                        "destination escapes the download root",
                    ));
                }
                current = canonical;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                tokio::fs::create_dir(&current).await.map_err(|_| {
                    ManagementError::Invalid("destination cannot be created".to_owned())
                })?;
                let canonical = tokio::fs::canonicalize(&current).await.map_err(|_| {
                    ManagementError::Invalid("destination cannot be inspected".to_owned())
                })?;
                if !canonical.starts_with(&root) {
                    return Err(ManagementError::invalid(
                        "destination escapes the download root",
                    ));
                }
                current = canonical;
            }
            Err(_) => {
                return Err(ManagementError::Invalid(
                    "destination cannot be inspected".to_owned(),
                ));
            }
        }
    }
    Ok(current)
}

/// Owns the optional listener and its owner-only connection file. Stopping
/// signals graceful shutdown, closes SSE through the event hub, and bounds the
/// wait before aborting a stuck task.
pub struct RemoteRuntime {
    task: Option<JoinHandle<()>>,
    shutdown: Option<watch::Sender<bool>>,
    requested: Option<RemoteManagementSettings>,
    connection: Option<RemoteConnection>,
    token_path: PathBuf,
    connection_path: PathBuf,
    events: EventHub,
}

impl RemoteRuntime {
    pub fn new(token_path: PathBuf, connection_path: PathBuf) -> Self {
        Self {
            task: None,
            shutdown: None,
            requested: None,
            connection: None,
            token_path,
            connection_path,
            events: EventHub::with_default_capacity(),
        }
    }

    pub fn events(&self) -> EventHub {
        self.events.clone()
    }

    pub fn connection(&self) -> Option<RemoteConnection> {
        self.connection.clone()
    }

    pub fn status(&self) -> RemoteConnectionState {
        if self.requested.is_none() {
            return RemoteConnectionState::Disabled;
        }
        match &self.task {
            Some(task) if !task.is_finished() && self.connection.is_some() => {
                RemoteConnectionState::Running
            }
            Some(task) if task.is_finished() => RemoteConnectionState::Error,
            _ => RemoteConnectionState::Stopped,
        }
    }

    pub async fn configure(
        &mut self,
        settings: &RemoteManagementSettings,
        handler: Arc<DesktopRemoteHandler>,
    ) -> Result<Option<RemoteConnection>, RemoteError> {
        if !settings.enabled {
            self.stop().await;
            return Ok(None);
        }
        if self.requested.as_ref() == Some(settings)
            && self.connection.is_some()
            && self.task.as_ref().is_some_and(|task| !task.is_finished())
        {
            return Ok(self.connection.clone());
        }
        self.stop().await;
        let running = RemoteService::new(
            handler,
            settings.clone(),
            self.token_path.clone(),
            self.events.clone(),
        )
        .bind()
        .await?;
        let connection = running.connection()?;
        let _ = tokio::fs::remove_file(&self.connection_path).await;
        connection
            .write_to(&self.connection_path)
            .map_err(RemoteError::Io)?;
        let (shutdown, receiver) = watch::channel(false);
        let task = tokio::spawn(async move {
            if running.serve(receiver).await.is_err() {
                tracing::warn!("remote management listener stopped unexpectedly");
            }
        });
        self.requested = Some(settings.clone());
        self.connection = Some(connection.clone());
        self.shutdown = Some(shutdown);
        self.task = Some(task);
        Ok(Some(connection))
    }

    pub async fn stop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            shutdown.send_replace(true);
        }
        if let Some(mut task) = self.task.take() {
            tokio::select! {
                _ = &mut task => {}
                _ = tokio::time::sleep(Duration::from_secs(2)) => {
                    task.abort();
                    let _ = task.await;
                }
            }
        }
        let _ = tokio::fs::remove_file(&self.connection_path).await;
        self.requested = None;
        self.connection = None;
        self.shutdown = None;
    }
}

impl Drop for RemoteRuntime {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            shutdown.send_replace(true);
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
        let _ = std::fs::remove_file(&self.connection_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_submission_requires_an_already_strict_task() {
        let mut task = DownloadTask::new(
            "file.bin",
            "https://example.com/file.bin",
            nexus_core::DownloadProtocol::Https,
            "/tmp",
        )
        .unwrap();
        assert!(ensure_strict_duplicate(&task).is_err());
        task.resume.strict_network = true;
        assert!(ensure_strict_duplicate(&task).is_ok());
    }

    #[test]
    fn import_rejects_existing_and_internal_duplicates() {
        let task = DownloadTask::new(
            "file.bin",
            "https://example.com/file.bin",
            nexus_core::DownloadProtocol::Https,
            "/tmp",
        )
        .unwrap();
        assert!(
            ensure_import_is_new(std::slice::from_ref(&task), std::slice::from_ref(&task)).is_err()
        );
        assert!(ensure_import_is_new(&[task.clone(), task], &[]).is_err());
    }

    #[test]
    fn imported_tasks_keep_strict_network_after_resume_metadata_reset() {
        let mut task = DownloadTask::new(
            "file.bin",
            "https://example.com/file.bin",
            nexus_core::DownloadProtocol::Https,
            "/tmp",
        )
        .unwrap();
        task.status = DownloadStatus::Downloading;
        task.resume.etag = Some("\"old\"".to_owned());
        let mut tasks = vec![task];

        prepare_imported_tasks(&mut tasks).unwrap();

        assert_eq!(tasks[0].status, DownloadStatus::Paused);
        assert!(tasks[0].resume.strict_network);
        assert!(tasks[0].resume.etag.is_none());
    }

    #[test]
    fn imported_tasks_reject_unsafe_or_redacted_sources() {
        for source in [
            "https://127.0.0.1/file.bin",
            "https://[::1]/file.bin",
            "https://user:secret@example.com/file.bin",
            "https://example.com/file.bin?token=secret",
        ] {
            let mut task = DownloadTask::new(
                "file.bin",
                "https://example.com/file.bin",
                nexus_core::DownloadProtocol::Https,
                "/tmp",
            )
            .unwrap();
            task.source_uri = source.to_owned();
            task.resume.strict_network = false;
            let mut tasks = vec![task];
            assert!(
                prepare_imported_tasks(&mut tasks).is_err(),
                "accepted {source}"
            );
        }
    }

    #[test]
    fn imported_torrent_sources_cannot_bypass_strict_policy() {
        for source in [
            "http://127.0.0.1/file.torrent",
            "FILE:///tmp/secret.torrent",
            "magnet:?xt=urn:btih:cfe1119f124881ca70f7306f32e292194c88c195&tr=http://127.0.0.1/announce",
        ] {
            let task = DownloadTask::new(
                "file.torrent",
                source,
                nexus_core::DownloadProtocol::BitTorrent,
                "/tmp",
            )
            .unwrap();
            let mut tasks = vec![task];
            assert!(
                prepare_imported_tasks(&mut tasks).is_err(),
                "accepted {source}"
            );
        }
    }

    #[tokio::test]
    async fn import_destinations_are_rechecked_against_the_root() {
        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let mut task = DownloadTask::new(
            "file.bin",
            "https://example.com/file.bin",
            nexus_core::DownloadProtocol::Https,
            outside.path(),
        )
        .unwrap();
        task.resume.strict_network = true;
        assert!(
            validate_import_destinations(std::slice::from_ref(&task), directory.path())
                .await
                .is_err()
        );

        task.destination = directory.path().join("nested");
        validate_import_destinations(std::slice::from_ref(&task), directory.path())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn destination_resolution_creates_only_relative_subdirectories() {
        let directory = tempfile::tempdir().unwrap();
        let resolved =
            resolve_destination(directory.path(), Some(PathBuf::from("nested/downloads")))
                .await
                .unwrap();
        let canonical_root = tokio::fs::canonicalize(directory.path()).await.unwrap();
        assert!(resolved.starts_with(canonical_root));
        assert!(resolved.is_dir());
    }

    #[tokio::test]
    async fn destination_resolution_rejects_parent_and_absolute_paths() {
        let directory = tempfile::tempdir().unwrap();
        assert!(
            resolve_destination(directory.path(), Some(PathBuf::from("../outside")))
                .await
                .is_err()
        );
        assert!(
            resolve_destination(directory.path(), Some(PathBuf::from("/tmp/outside")))
                .await
                .is_err()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn destination_resolution_rejects_symlink_escape() {
        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), directory.path().join("escape")).unwrap();
        assert!(
            resolve_destination(directory.path(), Some(PathBuf::from("escape/file")))
                .await
                .is_err()
        );
    }
}
