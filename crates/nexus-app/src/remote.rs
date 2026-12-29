use crate::engines::WorkerEngines;
use async_trait::async_trait;
use nexus_core::{DownloadTask, RemoteManagementSettings, duplicate_key};
use nexus_platform::validate_destination;
use nexus_remote::{
    EventHub, ManagementError, ManagementHandler, RemoteConnection, RemoteError, RemoteService,
    StatisticsView, ValidatedDownloadRequest,
};
use nexus_storage::DownloadRepository;
use nexus_ui::{RemoteConnectionState, UiCommand};
use std::{
    collections::HashMap,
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
    default_directory: Arc<RwLock<PathBuf>>,
    commands: mpsc::Sender<UiCommand>,
    submissions: Mutex<()>,
}

impl DesktopRemoteHandler {
    pub fn new(
        engine: Arc<WorkerEngines>,
        downloads: Arc<DownloadRepository>,
        default_directory: PathBuf,
        commands: mpsc::Sender<UiCommand>,
    ) -> Self {
        Self {
            engine,
            downloads,
            default_directory: Arc::new(RwLock::new(default_directory)),
            commands,
            submissions: Mutex::new(()),
        }
    }

    pub async fn set_default_directory(&self, directory: PathBuf) {
        *self.default_directory.write().await = directory;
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
            RemoteOperation::Pause => self.engine.pause(id, tasks, &self.downloads).await,
            RemoteOperation::Resume => self.engine.resume(id, tasks, &self.downloads).await,
            RemoteOperation::Cancel => self.engine.cancel(id, tasks, &self.downloads).await,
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
            return Ok((existing, true));
        }
        let destination = self.destination(request.destination).await?;
        let filename = request.filename.unwrap_or_else(|| "download".to_owned());
        let task = DownloadTask::new(filename, request.source, request.protocol, destination)
            .map_err(|_| ManagementError::Invalid("invalid download task".to_owned()))?;
        let created = self.engine.create_task(task).await.map_err(|error| {
            tracing::warn!(error = %error, "remote download creation failed");
            ManagementError::Failed
        })?;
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
}

/// Resolve a user-supplied relative destination without following a symlink
/// outside the canonical download root. Each component is checked before any
/// further directory creation, which also protects against symlink races to a
/// reasonable extent without granting arbitrary filesystem access.
async fn resolve_destination(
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
