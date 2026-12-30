use crate::{DownloadEngine, DownloadStatus, DownloadTask, EngineError};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::Mutex;
use uuid::Uuid;

/// Provider/runtime lifecycle shared by optional engine integrations. Download task lifecycle
/// continues to use [`DownloadStatus`] until a provider can execute real transfers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineProviderState {
    Uninitialized,
    Initializing,
    Ready,
    Running,
    Pausing,
    Paused,
    Resuming,
    Completed,
    Failed,
    Cancelling,
    Cancelled,
    ShuttingDown,
}

/// Stable, safe error crossing an engine-provider boundary.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

impl ProviderError {
    pub fn new(code: impl Into<String>, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            retryable,
        }
    }

    fn unavailable() -> Self {
        Self::new(
            "provider_unavailable",
            "engine provider has not been initialized",
            true,
        )
    }
}

impl From<EngineError> for ProviderError {
    fn from(error: EngineError) -> Self {
        match error {
            EngineError::UnsupportedProtocol(_) => Self::new(
                "unsupported_protocol",
                "the selected engine does not support this protocol",
                false,
            ),
            EngineError::TaskNotFound(_) => {
                Self::new("not_found", "download task was not found", false)
            }
            EngineError::InvalidState => Self::new(
                "invalid_state",
                "download task is in an invalid state for this operation",
                false,
            ),
            EngineError::Shutdown(_) => Self::new(
                "shutdown",
                "engine provider is shutting down",
                true,
            ),
            EngineError::Internal(_) => Self::new(
                "internal",
                "engine provider reported an internal error",
                false,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderCommandOutcome {
    Applied,
    AlreadyApplied,
}

/// Authoritative task snapshot plus a provider-local monotonic command revision. Existing Rust
/// progress events remain authoritative between commands; Phase 2 must advance this revision for
/// Blood progress snapshots too.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderTaskSnapshot {
    pub task: DownloadTask,
    pub revision: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderTaskStatistics {
    pub revision: u64,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub download_rate_bps: Option<u64>,
    pub upload_rate_bps: Option<u64>,
    pub configured_download_limit_bps: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderShutdownReport {
    pub clean: bool,
    pub tasks_reported: u64,
}

/// App-facing coexistence contract from the Phase 0 design. It separates registration from start,
/// while preserving [`DownloadEngine`] as the production Rust contract during migration.
#[async_trait]
pub trait CoexistingDownloadEngine: Send + Sync {
    async fn initialize(&self) -> Result<ProviderCommandOutcome, ProviderError>;
    async fn create_download(
        &self,
        task: DownloadTask,
    ) -> Result<ProviderTaskSnapshot, ProviderError>;
    async fn start(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError>;
    async fn pause(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError>;
    async fn resume(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError>;
    async fn cancel(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError>;
    async fn get_status(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError>;
    async fn get_statistics(
        &self,
        task_id: Uuid,
    ) -> Result<ProviderTaskStatistics, ProviderError>;
    async fn shutdown(&self) -> Result<ProviderShutdownReport, ProviderError>;
}

/// Compatibility adapter proving the explicit create/start contract without changing production
/// routing. New pending tasks are registered as paused, so current Rust engines cannot start them
/// until [`CoexistingDownloadEngine::start`] is called.
pub struct RustEngineProviderAdapter {
    inner: Arc<dyn DownloadEngine>,
    initialized: AtomicBool,
    revisions: Mutex<HashMap<Uuid, u64>>,
}

impl RustEngineProviderAdapter {
    pub fn new(inner: Arc<dyn DownloadEngine>) -> Self {
        Self {
            inner,
            initialized: AtomicBool::new(false),
            revisions: Mutex::new(HashMap::new()),
        }
    }

    fn ensure_initialized(&self) -> Result<(), ProviderError> {
        if self.initialized.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(ProviderError::unavailable())
        }
    }

    async fn bump_revision(&self, task_id: Uuid) -> u64 {
        let mut revisions = self.revisions.lock().await;
        let revision = revisions.entry(task_id).or_insert(0);
        *revision = revision.saturating_add(1);
        *revision
    }

    async fn revision(&self, task_id: Uuid) -> u64 {
        self.revisions
            .lock()
            .await
            .get(&task_id)
            .copied()
            .unwrap_or(0)
    }

    async fn snapshot(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError> {
        let task = self.inner.inspect(task_id).await?;
        Ok(ProviderTaskSnapshot {
            task,
            revision: self.revision(task_id).await,
        })
    }
}

#[async_trait]
impl CoexistingDownloadEngine for RustEngineProviderAdapter {
    async fn initialize(&self) -> Result<ProviderCommandOutcome, ProviderError> {
        Ok(
            if self
                .initialized
                .swap(true, Ordering::AcqRel)
            {
                ProviderCommandOutcome::AlreadyApplied
            } else {
                ProviderCommandOutcome::Applied
            },
        )
    }

    async fn create_download(
        &self,
        mut task: DownloadTask,
    ) -> Result<ProviderTaskSnapshot, ProviderError> {
        self.ensure_initialized()?;
        if task.status == DownloadStatus::Pending {
            // Both current engines suppress automatic transfer for paused tasks.
            task.status = DownloadStatus::Paused;
        } else if !matches!(task.status, DownloadStatus::Paused | DownloadStatus::Queued) {
            return Err(ProviderError::new(
                "invalid_state",
                "new downloads must be pending, paused, or queued",
                false,
            ));
        }
        let task_id = task.id;
        self.inner.create_task(task).await?;
        self.bump_revision(task_id).await;
        self.snapshot(task_id).await
    }

    async fn start(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError> {
        self.ensure_initialized()?;
        self.inner.resume(task_id).await?;
        self.bump_revision(task_id).await;
        self.snapshot(task_id).await
    }

    async fn pause(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError> {
        self.ensure_initialized()?;
        self.inner.pause(task_id).await?;
        self.bump_revision(task_id).await;
        self.snapshot(task_id).await
    }

    async fn resume(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError> {
        self.start(task_id).await
    }

    async fn cancel(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError> {
        self.ensure_initialized()?;
        self.inner.cancel(task_id).await?;
        self.bump_revision(task_id).await;
        self.snapshot(task_id).await
    }

    async fn get_status(&self, task_id: Uuid) -> Result<ProviderTaskSnapshot, ProviderError> {
        self.ensure_initialized()?;
        self.snapshot(task_id).await
    }

    async fn get_statistics(
        &self,
        task_id: Uuid,
    ) -> Result<ProviderTaskStatistics, ProviderError> {
        self.ensure_initialized()?;
        let task = self.inner.inspect(task_id).await?;
        let configured_download_limit_bps = self.inner.task_rate_limit(task_id).await?;
        Ok(ProviderTaskStatistics {
            revision: self.revision(task_id).await,
            downloaded_bytes: task.downloaded_bytes,
            total_bytes: (task.total_size != 0).then_some(task.total_size),
            download_rate_bps: None,
            upload_rate_bps: None,
            configured_download_limit_bps,
        })
    }

    async fn shutdown(&self) -> Result<ProviderShutdownReport, ProviderError> {
        self.inner.shutdown().await?;
        self.initialized.store(false, Ordering::Release);
        Ok(ProviderShutdownReport {
            clean: true,
            tasks_reported: self.revisions.lock().await.len() as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DownloadProtocol;

    struct RecordingEngine {
        task: Mutex<Option<DownloadTask>>,
        starts: Mutex<u64>,
    }

    impl RecordingEngine {
        fn new() -> Self {
            Self {
                task: Mutex::new(None),
                starts: Mutex::new(0),
            }
        }
    }

    #[async_trait]
    impl DownloadEngine for RecordingEngine {
        fn protocol(&self) -> DownloadProtocol {
            DownloadProtocol::Http
        }

        async fn create_task(&self, task: DownloadTask) -> Result<(), EngineError> {
            *self.task.lock().await = Some(task);
            Ok(())
        }

        async fn inspect(&self, task_id: Uuid) -> Result<DownloadTask, EngineError> {
            self.task
                .lock()
                .await
                .clone()
                .filter(|task| task.id == task_id)
                .ok_or(EngineError::TaskNotFound(task_id))
        }

        async fn pause(&self, task_id: Uuid) -> Result<(), EngineError> {
            let mut task = self.task.lock().await;
            let task = task.as_mut().ok_or(EngineError::TaskNotFound(task_id))?;
            task.status = DownloadStatus::Paused;
            Ok(())
        }

        async fn resume(&self, task_id: Uuid) -> Result<(), EngineError> {
            let mut task = self.task.lock().await;
            let task = task.as_mut().ok_or(EngineError::TaskNotFound(task_id))?;
            task.status = DownloadStatus::Downloading;
            *self.starts.lock().await += 1;
            Ok(())
        }

        async fn set_task_rate_limit(
            &self,
            _task_id: Uuid,
            _rate_bps: u64,
        ) -> Result<(), EngineError> {
            Ok(())
        }

        async fn task_rate_limit(&self, _task_id: Uuid) -> Result<u64, EngineError> {
            Ok(0)
        }

        async fn cancel(&self, task_id: Uuid) -> Result<(), EngineError> {
            let mut task = self.task.lock().await;
            let task = task.as_mut().ok_or(EngineError::TaskNotFound(task_id))?;
            task.status = DownloadStatus::Cancelled;
            Ok(())
        }

        async fn shutdown(&self) -> Result<(), EngineError> {
            Ok(())
        }
    }

    fn pending_task() -> DownloadTask {
        DownloadTask::new_with_id(
            Uuid::nil(),
            "fixture.bin",
            "https://example.test/fixture.bin",
            DownloadProtocol::Https,
            "/tmp",
        )
        .expect("valid fixture task")
    }

    #[tokio::test]
    async fn adapter_separates_registration_from_start() {
        let engine = Arc::new(RecordingEngine::new());
        let adapter = RustEngineProviderAdapter::new(engine.clone());
        assert_eq!(
            adapter.initialize().await.unwrap(),
            ProviderCommandOutcome::Applied
        );
        assert_eq!(
            adapter.initialize().await.unwrap(),
            ProviderCommandOutcome::AlreadyApplied
        );

        let created = adapter.create_download(pending_task()).await.unwrap();
        assert_eq!(created.task.status, DownloadStatus::Paused);
        assert_eq!(*engine.starts.lock().await, 0);
        assert_eq!(created.revision, 1);

        let started = adapter.start(created.task.id).await.unwrap();
        assert_eq!(started.task.status, DownloadStatus::Downloading);
        assert_eq!(*engine.starts.lock().await, 1);
        assert_eq!(started.revision, 2);
    }

    #[tokio::test]
    async fn adapter_rejects_commands_before_initialization() {
        let adapter = RustEngineProviderAdapter::new(Arc::new(RecordingEngine::new()));
        let error = adapter.create_download(pending_task()).await.unwrap_err();
        assert_eq!(error.code, "provider_unavailable");
        assert!(error.retryable);
    }

    #[test]
    fn internal_engine_details_are_not_exposed_across_provider_boundary() {
        let error = ProviderError::from(EngineError::Internal(
            "secret URL and local path must not cross".to_owned(),
        ));
        assert_eq!(error.code, "internal");
        assert!(!error.message.contains("secret"));
        assert!(!error.message.contains("path"));
    }
}
