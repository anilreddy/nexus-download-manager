//! The HTTP download engine: single-stream and segmented transfers with
//! pause/resume/cancel, retry with backoff, persistence and recovery.
//!
//! Status mapping (the domain keeps its eight Phase 1 states): probing,
//! verifying and finalizing are reported as `Initializing`; a retry loop
//! keeps the task `Downloading`; pausing flushes and lands in `Paused`;
//! resuming goes through `Initializing` again. A `Failed` task can be
//! retried by the engine, which resets it to `Queued` as a recovery
//! operation (the domain transition table keeps `Failed` terminal for
//! ordinary transitions).

use crate::adaptive::{
    AdaptiveController, GlobalConnectionBudget, GlobalConnectionPermit, HostLimits, HostPermit,
    SegmentTable, WorkerBudget,
};
use crate::client::{
    HttpClient, HttpError, Probe, build_client, network_error, probe_with_policy as probe_url,
};
use crate::limiter::SharedLimiter;
use crate::range::{parse_content_length, parse_content_range, validate_content_range};
use crate::url::{redacted_url, validate_url, validate_url_strict};
use async_trait::async_trait;
use nexus_core::{
    DownloadEngine, DownloadProtocol, DownloadStatus, DownloadTask, DownloadsConfig, EngineError,
    EngineEvent, EngineEventKind, EventBus, RetryPolicy, Segment, SpeedTracker, segment_boundaries,
};
use nexus_platform::{
    atomic_finalize, safe_join, sanitize_filename, temp_path_for, unique_final_path,
};
use nexus_storage::DownloadRepository;
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt, AsyncWriteExt, SeekFrom};
use tokio::sync::{Mutex, Notify, RwLock, Semaphore};
use tokio::task::JoinHandle;
use url::Url;
use uuid::Uuid;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
const PERSIST_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub struct HttpEngineConfig {
    pub user_agent: String,
    pub max_concurrent_downloads: usize,
    pub max_segments_per_download: u32,
    pub adaptive_connections: bool,
    pub max_global_connections: usize,
    pub min_segment_size_bytes: u64,
    pub global_speed_limit_bps: u64,
    pub per_download_speed_limit_bps: u64,
    pub max_retries: u32,
    pub retry_base_delay_ms: u64,
    pub delete_temp_on_cancel: bool,
    pub resume_on_startup: bool,
}

impl Default for HttpEngineConfig {
    fn default() -> Self {
        Self::from_downloads_config(&DownloadsConfig::default())
    }
}

impl HttpEngineConfig {
    pub fn from_downloads_config(config: &DownloadsConfig) -> Self {
        Self {
            user_agent: crate::client::DEFAULT_USER_AGENT.to_owned(),
            max_concurrent_downloads: usize::from(config.max_concurrent_downloads),
            max_segments_per_download: u32::from(config.max_segments_per_download),
            adaptive_connections: config.adaptive_connections,
            max_global_connections: usize::try_from(config.max_global_connections)
                .unwrap_or(usize::MAX)
                .max(1),
            min_segment_size_bytes: config.min_segment_size_bytes,
            global_speed_limit_bps: config.global_speed_limit_bps,
            per_download_speed_limit_bps: config.per_download_speed_limit_bps,
            max_retries: config.max_retries,
            retry_base_delay_ms: config.retry_base_delay_ms,
            delete_temp_on_cancel: config.delete_temp_on_cancel,
            resume_on_startup: config.resume_on_startup,
        }
    }
}

/// Settings that can change while the engine runs (applied from the
/// settings screen). Read at the start of each run/segment, never cached
/// in a running transfer.
#[derive(Debug)]
struct DynamicLimits {
    max_segments_per_download: AtomicU32,
    adaptive_connections: AtomicBool,
    delete_temp_on_cancel: AtomicBool,
    per_download_speed_limit_bps: AtomicU64,
    max_retries: AtomicU32,
    retry_base_delay_ms: AtomicU64,
}

impl DynamicLimits {
    fn from_config(config: &HttpEngineConfig) -> Self {
        Self {
            max_segments_per_download: AtomicU32::new(config.max_segments_per_download.min(32)),
            adaptive_connections: AtomicBool::new(config.adaptive_connections),
            delete_temp_on_cancel: AtomicBool::new(config.delete_temp_on_cancel),
            per_download_speed_limit_bps: AtomicU64::new(config.per_download_speed_limit_bps),
            max_retries: AtomicU32::new(config.max_retries),
            retry_base_delay_ms: AtomicU64::new(config.retry_base_delay_ms),
        }
    }
}

#[derive(Debug, Default)]
struct Control {
    pause: AtomicBool,
    cancel: AtomicBool,
    changed: Notify,
}

impl Control {
    fn request_pause(&self) {
        self.pause.store(true, Ordering::SeqCst);
        self.changed.notify_waiters();
    }

    fn request_cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.changed.notify_waiters();
    }

    fn reset(&self) {
        self.pause.store(false, Ordering::SeqCst);
        self.cancel.store(false, Ordering::SeqCst);
    }

    fn is_stopped(&self) -> bool {
        self.pause.load(Ordering::SeqCst) || self.cancel.load(Ordering::SeqCst)
    }

    async fn stopped(&self) {
        loop {
            if self.is_stopped() {
                return;
            }
            let notified = self.changed.notified();
            tokio::pin!(notified);
            let _ = notified.as_mut().enable();
            if self.is_stopped() {
                return;
            }
            notified.await;
        }
    }
}

struct TaskHandle {
    task: Mutex<DownloadTask>,
    control: Arc<Control>,
    running: AtomicBool,
    join: Mutex<Option<JoinHandle<()>>>,
    /// Serializes user operations with terminal persistence. A run remains
    /// `running` while holding this gate through its final checkpoint/event.
    operation: Mutex<()>,
    /// Serializes spawn attempts and replacement of completed join handles.
    run_start: Mutex<()>,
    per_download_limiter: Arc<SharedLimiter>,
    queue_limiter: Arc<SharedLimiter>,
    queue_rate_bps: AtomicU64,
    /// Serializes SQLite checkpoints so an older range snapshot cannot
    /// overwrite a newer one from another worker.
    checkpoint: Mutex<()>,
}

struct RunningGuard(Arc<TaskHandle>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        // Also releases the flag on an unexpected task panic. Normal terminal
        // persistence happens before this guard is dropped.
        self.0.running.store(false, Ordering::SeqCst);
    }
}

enum RunOutcome {
    Completed,
    Paused,
    Cancelled,
    Failed(HttpError),
}

/// Legacy records with only `final_path` wrote directly to the final name.
/// New staged records have both paths: `temp_path` is the writable file and
/// `final_path` is the intended publication name.
fn is_direct_task(task: &DownloadTask) -> bool {
    task.resume.final_path.is_some() && task.resume.temp_path.is_none()
}

fn transfer_path(task: &DownloadTask) -> PathBuf {
    if let Some(path) = task
        .resume
        .temp_path
        .as_ref()
        .or(task.resume.final_path.as_ref())
    {
        PathBuf::from(path)
    } else {
        temp_path_for(&task.destination, &task.filename, &task.id.to_string())
    }
}

struct AdaptiveShared {
    table: Mutex<SegmentTable>,
    /// Serializes positioned writes with file sync + SQLite checkpoints.
    write_gate: Mutex<()>,
    budget: WorkerBudget,
    controller: std::sync::Mutex<AdaptiveController>,
    observation: std::sync::Mutex<(Instant, u64)>,
    server_limit: std::sync::Mutex<Option<u32>>,
    tracker: Mutex<SpeedTracker>,
}

impl AdaptiveShared {
    fn new(table: SegmentTable, controller: AdaptiveController, server_limit: Option<u32>) -> Self {
        let downloaded = table.total_downloaded();
        let target = controller.target();
        Self {
            table: Mutex::new(table),
            write_gate: Mutex::new(()),
            budget: WorkerBudget::new(target),
            controller: std::sync::Mutex::new(controller),
            observation: std::sync::Mutex::new((Instant::now(), downloaded)),
            server_limit: std::sync::Mutex::new(server_limit),
            tracker: Mutex::new(SpeedTracker::default()),
        }
    }

    fn observe(&self, downloaded: u64) {
        let mut observation = std_lock(&self.observation);
        let now = Instant::now();
        let elapsed = now.duration_since(observation.0);
        if elapsed < Duration::from_secs(1) {
            return;
        }
        let bytes = downloaded.saturating_sub(observation.1);
        *observation = (now, downloaded);
        let target = std_lock(&self.controller).sample(bytes, elapsed);
        self.budget.set_target(target);
    }

    fn set_host_limit(&self, limit: u32) {
        let target = {
            let mut controller = std_lock(&self.controller);
            controller.set_max(limit);
            controller.target()
        };
        *std_lock(&self.server_limit) = Some(limit);
        self.budget.set_target(target);
    }

    fn host_limit(&self) -> Option<u32> {
        *std_lock(&self.server_limit)
    }
}

fn std_lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

enum AdaptiveAssignmentOutcome {
    Complete,
    Split,
    Paused,
    Cancelled,
}

/// A production HTTP/HTTPS download engine implementing
/// `nexus_core::DownloadEngine`.
pub struct HttpEngine {
    this: std::sync::Weak<HttpEngine>,
    config: HttpEngineConfig,
    client: HttpClient,
    repository: Option<Arc<DownloadRepository>>,
    events: EventBus,
    semaphore: Arc<Semaphore>,
    /// Active range workers across all downloads, independent of idle tasks.
    worker_slots: Arc<GlobalConnectionBudget>,
    host_limits: Arc<HostLimits>,
    global_limiter: Arc<SharedLimiter>,
    handles: RwLock<HashMap<Uuid, Arc<TaskHandle>>>,
    speeds: RwLock<HashMap<Uuid, u64>>,
    shutting_down: AtomicBool,
    dynamic: Arc<DynamicLimits>,
}

impl HttpEngine {
    pub fn new(
        config: HttpEngineConfig,
        downloads_config: DownloadsConfig,
        repository: Option<Arc<DownloadRepository>>,
        events: EventBus,
    ) -> Result<Arc<Self>, HttpError> {
        let client = build_client(&downloads_config)?;
        let semaphore = Arc::new(Semaphore::new(
            usize::from(downloads_config.max_concurrent_downloads).max(1),
        ));
        let global_limiter = Arc::new(SharedLimiter::new(downloads_config.global_speed_limit_bps));
        let worker_slots = Arc::new(GlobalConnectionBudget::new(
            usize::try_from(downloads_config.max_global_connections)
                .unwrap_or(usize::MAX)
                .max(1),
        ));
        let host_limits = Arc::new(HostLimits::new());
        let dynamic = Arc::new(DynamicLimits::from_config(&config));
        Ok(Arc::new_cyclic(|weak| Self {
            this: weak.clone(),
            config,
            client,
            repository,
            events,
            semaphore,
            worker_slots,
            host_limits,
            global_limiter,
            handles: RwLock::new(HashMap::new()),
            speeds: RwLock::new(HashMap::new()),
            shutting_down: AtomicBool::new(false),
            dynamic,
        }))
    }

    pub fn with_defaults(
        downloads_config: DownloadsConfig,
        repository: Option<Arc<DownloadRepository>>,
        events: EventBus,
    ) -> Result<Arc<Self>, HttpError> {
        let config = HttpEngineConfig::from_downloads_config(&downloads_config);
        Self::new(config, downloads_config, repository, events)
    }

    /// Start a download from a URL, deriving the filename when the caller
    /// does not override it. Returns the created task.
    pub async fn start_url(
        &self,
        raw_url: &str,
        destination: &Path,
        filename_override: Option<&str>,
    ) -> Result<DownloadTask, HttpError> {
        let url =
            validate_url(raw_url).map_err(|error| HttpError::InvalidUrl(error.to_string()))?;
        let protocol = if url.scheme() == "https" {
            DownloadProtocol::Https
        } else {
            DownloadProtocol::Http
        };
        let filename = filename_override
            .filter(|name| !name.trim().is_empty())
            .map(sanitize_filename)
            // Placeholder: probing replaces it with the Content-Disposition
            // filename, falling back to the URL-derived name.
            .unwrap_or_else(|| "download".to_owned());
        let task = DownloadTask::new(filename, raw_url, protocol, destination)
            .map_err(|error| HttpError::InvalidUrl(error.to_string()))?;
        self.create_task(task.clone())
            .await
            .map_err(|error| match error {
                EngineError::Internal(message) => HttpError::Network(message),
                EngineError::InvalidState => HttpError::InvalidUrl("invalid task state".into()),
                other => HttpError::Network(other.to_string()),
            })?;
        Ok(task)
    }

    pub async fn speeds(&self) -> HashMap<Uuid, u64> {
        self.speeds.read().await.clone()
    }

    /// Apply settings changed at runtime. Segment count, speed limits and
    /// retry policy take effect for downloads started afterwards; the
    /// global concurrent-download limit is fixed at engine construction
    /// and applies after restart.
    pub async fn apply_settings(&self, config: &DownloadsConfig) {
        self.dynamic.max_segments_per_download.store(
            u32::from(config.max_segments_per_download).min(32),
            Ordering::SeqCst,
        );
        self.dynamic
            .adaptive_connections
            .store(config.adaptive_connections, Ordering::SeqCst);
        self.dynamic
            .delete_temp_on_cancel
            .store(config.delete_temp_on_cancel, Ordering::SeqCst);
        self.worker_slots
            .set_limit(usize::try_from(config.max_global_connections).unwrap_or(usize::MAX));
        self.dynamic
            .per_download_speed_limit_bps
            .store(config.per_download_speed_limit_bps, Ordering::SeqCst);
        self.dynamic
            .max_retries
            .store(config.max_retries, Ordering::SeqCst);
        self.dynamic
            .retry_base_delay_ms
            .store(config.retry_base_delay_ms, Ordering::SeqCst);
        self.global_limiter.set_rate(config.global_speed_limit_bps);
        let handles = self
            .handles
            .read()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for handle in handles {
            handle
                .per_download_limiter
                .set_rate(config.per_download_speed_limit_bps);
        }
    }

    /// Validate partial files for incomplete tasks and restore them to a
    /// safe state: interrupted active downloads become Paused, queued and
    /// paused tasks are kept, and progress that does not match the partial
    /// file on disk is reset. Returns the recovered tasks.
    pub async fn recover(&self, tasks: Vec<DownloadTask>) -> Result<Vec<DownloadTask>, HttpError> {
        let mut recovered = Vec::with_capacity(tasks.len());
        for mut task in tasks {
            if task.resume.temp_path.is_some() {
                self.recover_staged_task(&mut task).await?;
            } else if task.resume.final_path.is_some() {
                self.recover_direct_task(&mut task).await?;
            } else {
                self.recover_legacy_task(&mut task).await?;
            }
            if matches!(
                task.status,
                DownloadStatus::Downloading | DownloadStatus::Initializing
            ) {
                task.status = DownloadStatus::Paused;
            }
            task.updated_at = nexus_core::Timestamp::now();
            if let Some(repository) = &self.repository {
                repository
                    .save_resume_metadata(&task)
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
            }
            recovered.push(task);
        }
        Ok(recovered)
    }

    async fn recover_staged_task(&self, task: &mut DownloadTask) -> Result<(), HttpError> {
        let final_path = task.resume.final_path.clone().map(PathBuf::from);
        if let Some(final_path) = final_path.as_ref()
            && self.final_file_is_complete(task, final_path).await
        {
            match tokio::fs::remove_file(transfer_path(task)).await {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    // The final file is already complete. Leave any staging
                    // cleanup for a later pass without discarding publication.
                    tracing::warn!(task_id = %task.id, "could not remove reconciled staging file: {error}");
                }
            }
            task.downloaded_bytes = task.total_size;
            // Recovery is an explicit reconciliation operation: a complete
            // published file is terminal even if its last metadata checkpoint
            // was interrupted. Do not probe/reset it on a later resume.
            if !task.resume.segments.is_empty() {
                for segment in &mut task.resume.segments {
                    segment.downloaded_bytes = segment.len();
                    segment.worker_id = None;
                    segment.speed_bps = 0;
                }
            }
            task.resume.temp_path = None;
            task.status = DownloadStatus::Completed;
            task.error = None;
            return Ok(());
        }

        self.recover_legacy_task(task).await?;
        if task.resume.temp_path.is_none() && final_path.is_some() {
            // The intended final name was not proven complete. Leave any
            // unrelated file untouched and select a fresh name next run.
            task.resume.final_path = None;
        }
        Ok(())
    }

    async fn final_file_is_complete(&self, task: &DownloadTask, path: &Path) -> bool {
        if task.total_size == 0 || task.downloaded_bytes != task.total_size {
            return false;
        }
        if !task.resume.segments.is_empty()
            && (!task.resume.segments_complete()
                || task.resume.total_segment_bytes() != task.total_size)
        {
            return false;
        }
        let Ok(metadata) = tokio::fs::metadata(path).await else {
            return false;
        };
        if metadata.len() != task.total_size {
            return false;
        }
        self.verify_checksum(path, task.resume.expected_sha256.as_deref())
            .await
            .is_ok()
    }

    async fn recover_legacy_task(&self, task: &mut DownloadTask) -> Result<(), HttpError> {
        let temp = transfer_path(task);
        match tokio::fs::metadata(&temp).await {
            Ok(metadata) => {
                let len = metadata.len();
                let segmented = !task.resume.segments.is_empty();
                let valid_segmented = !segmented
                    || (task.total_size != 0
                        && len == task.total_size
                        && SegmentTable::new(task.resume.segments.clone()).covers(task.total_size));
                let invalid = (task.total_size != 0 && len > task.total_size) || !valid_segmented;
                if invalid {
                    let _ = tokio::fs::remove_file(&temp).await;
                    task.downloaded_bytes = 0;
                    task.resume.segments.clear();
                    task.resume.temp_path = None;
                } else {
                    task.downloaded_bytes = if segmented {
                        task.resume.total_segment_bytes()
                    } else {
                        len
                    };
                    task.resume.temp_path = Some(temp.to_string_lossy().into_owned());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                task.downloaded_bytes = 0;
                task.resume.segments.clear();
                task.resume.temp_path = None;
            }
            Err(error) => return Err(HttpError::Io(error.to_string())),
        }
        Ok(())
    }

    async fn recover_direct_task(&self, task: &mut DownloadTask) -> Result<(), HttpError> {
        let path = PathBuf::from(
            task.resume
                .final_path
                .clone()
                .expect("direct recovery requires a final path"),
        );
        match tokio::fs::metadata(&path).await {
            Ok(metadata) => {
                let len = metadata.len();
                let invalid_size = task.total_size != 0 && len > task.total_size;
                let segmented = !task.resume.segments.is_empty();
                let valid_partition = segmented
                    && SegmentTable::new(task.resume.segments.clone()).covers(task.total_size);
                let invalid_preallocation =
                    segmented && task.total_size != 0 && len != task.total_size;
                if invalid_size || (segmented && (!valid_partition || invalid_preallocation)) {
                    task.downloaded_bytes = 0;
                    task.resume.segments.clear();
                } else if segmented {
                    for segment in &mut task.resume.segments {
                        segment.worker_id = None;
                        segment.speed_bps = 0;
                    }
                    task.downloaded_bytes = task.resume.total_segment_bytes();
                } else {
                    // Single-stream direct files are not preallocated. The
                    // durable offset is authoritative; a longer file may contain
                    // uncheckpointed bytes and is truncated on the next write.
                    task.downloaded_bytes = task.downloaded_bytes.min(len);
                    if task.total_size != 0 {
                        task.downloaded_bytes = task.downloaded_bytes.min(task.total_size);
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                task.downloaded_bytes = 0;
                task.resume.segments.clear();
                // Do not reuse a path that may have been claimed by another
                // file while the application was stopped.
                task.resume.final_path = None;
            }
            Err(error) => return Err(HttpError::Io(error.to_string())),
        }
        task.resume.temp_path = None;
        Ok(())
    }

    async fn ensure_handle(&self, task_id: Uuid) -> Result<Arc<TaskHandle>, EngineError> {
        if let Some(handle) = self.handles.read().await.get(&task_id).cloned() {
            return Ok(handle);
        }
        if let Some(repository) = &self.repository
            && let Some(task) = repository
                .get_task_with_segments(task_id)
                .await
                .map_err(|error| EngineError::Internal(error.to_string()))?
        {
            return Ok(self.handle_for(task).await);
        }
        Err(EngineError::TaskNotFound(task_id))
    }

    async fn handle_for(&self, task: DownloadTask) -> Arc<TaskHandle> {
        let mut handles = self.handles.write().await;
        handles
            .entry(task.id)
            .or_insert_with(|| {
                Arc::new(TaskHandle {
                    task: Mutex::new(task),
                    control: Arc::new(Control::default()),
                    running: AtomicBool::new(false),
                    join: Mutex::new(None),
                    operation: Mutex::new(()),
                    run_start: Mutex::new(()),
                    per_download_limiter: Arc::new(SharedLimiter::new(
                        self.dynamic
                            .per_download_speed_limit_bps
                            .load(Ordering::SeqCst),
                    )),
                    queue_limiter: Arc::new(SharedLimiter::unlimited()),
                    queue_rate_bps: AtomicU64::new(0),
                    checkpoint: Mutex::new(()),
                })
            })
            .clone()
    }

    async fn spawn_run(&self, handle: Arc<TaskHandle>) -> Result<(), EngineError> {
        let _start = handle.run_start.lock().await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EngineError::Shutdown("engine is shutting down".into()));
        }
        if handle.running.load(Ordering::SeqCst) {
            return Ok(());
        }
        // A completed run can leave its join slot behind. Reap it before
        // replacing the slot; never overwrite a still-active run's handle.
        let previous = handle.join.lock().await.take();
        if let Some(previous) = previous
            && !previous.is_finished()
            && let Err(error) = previous.await
        {
            tracing::warn!(error = %error, "previous HTTP run ended unexpectedly");
        }
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EngineError::Shutdown("engine is shutting down".into()));
        }
        if handle.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        handle.control.reset();
        let Some(engine) = self.this.upgrade() else {
            handle.running.store(false, Ordering::SeqCst);
            return Err(EngineError::Internal(
                "HTTP engine is no longer available".into(),
            ));
        };
        let run_handle = handle.clone();
        let join = tokio::spawn(async move {
            engine.run_task(run_handle).await;
        });
        *handle.join.lock().await = Some(join);
        Ok(())
    }

    async fn run_task(&self, handle: Arc<TaskHandle>) {
        // The flag stays set through terminal persistence and event delivery.
        // The guard is a panic-safe backstop, not a substitute for that order.
        let _running = RunningGuard(handle.clone());
        let permit = self.semaphore.clone().acquire_owned().await.ok();
        let outcome = if let Some(permit) = permit {
            let outcome = self.run_with_retries(&handle).await;
            drop(permit);
            outcome
        } else {
            RunOutcome::Failed(HttpError::Network("engine is shutting down".to_owned()))
        };
        self.finish_run(handle, outcome).await;
    }

    async fn finish_run(&self, handle: Arc<TaskHandle>, outcome: RunOutcome) {
        let _operation = handle.operation.lock().await;
        if matches!(&outcome, RunOutcome::Cancelled) {
            self.cleanup_temp(&handle).await;
        }
        let task_id = handle.task.lock().await.id;
        let (task, event_kind, persistence_failure) = {
            let mut task = handle.task.lock().await;
            // A control request can win before run_once performs its first
            // status transition. Use the legal queued/intermediate states so
            // the terminal outcome does not become a spurious failure.
            if matches!(&outcome, RunOutcome::Paused) && task.status == DownloadStatus::Pending {
                let _ = task.transition_to(DownloadStatus::Queued);
            }
            if matches!(&outcome, RunOutcome::Completed)
                && task.status == DownloadStatus::Initializing
            {
                let _ = task.transition_to(DownloadStatus::Downloading);
            }
            let (transition, mut event_kind) = match outcome {
                RunOutcome::Completed => (
                    task.transition_to(DownloadStatus::Completed),
                    EngineEventKind::Completed,
                ),
                RunOutcome::Paused => (
                    task.transition_to(DownloadStatus::Paused),
                    EngineEventKind::StatusChanged {
                        status: DownloadStatus::Paused,
                    },
                ),
                RunOutcome::Cancelled => (
                    task.transition_to(DownloadStatus::Cancelled),
                    EngineEventKind::StatusChanged {
                        status: DownloadStatus::Cancelled,
                    },
                ),
                RunOutcome::Failed(error) => {
                    let task_error = error.to_task_error();
                    let transition = task.transition_to(DownloadStatus::Failed);
                    if transition.is_ok() {
                        task.error = Some(task_error.clone());
                    }
                    (transition, EngineEventKind::Error { error: task_error })
                }
            };
            if transition.is_err() {
                let error = nexus_core::TaskError::new(
                    "invalid_transition",
                    "could not apply the terminal download state",
                );
                // Terminal states are final. In particular, a late error from
                // an old run must never resurrect a completed/cancelled task.
                if !task.status.is_terminal() {
                    task.fail(error.clone());
                }
                event_kind = EngineEventKind::Error { error };
            }

            let mut persistence_failure = None;
            if let Some(repository) = &self.repository
                && let Err(error) = repository.save_resume_metadata(&task).await
            {
                tracing::warn!(task_id = %task.id, "could not persist terminal download state: {error}");
                let task_error = nexus_core::TaskError::new(
                    "persistence",
                    "could not persist the terminal download state",
                );
                if !task.status.is_terminal() || task.status == DownloadStatus::Failed {
                    task.fail(task_error.clone());
                } else {
                    task.error = Some(task_error.clone());
                }
                event_kind = EngineEventKind::Error {
                    error: task_error.clone(),
                };
                persistence_failure = Some(task_error);
                // Retry the failed-state snapshot once, but never hide a
                // second database failure behind a discarded result.
                if let Some(repository) = &self.repository
                    && let Err(second_error) = repository.save_resume_metadata(&task).await
                {
                    tracing::warn!(task_id = %task.id, "could not persist terminal failure state: {second_error}");
                }
            }
            (task.clone(), event_kind, persistence_failure)
        };
        self.speeds.write().await.remove(&task_id);
        // Terminal delivery is awaited. A closed/full event channel is logged
        // explicitly instead of being silently discarded.
        if let Err(error) = self
            .events
            .emit(EngineEvent::new(task_id, event_kind))
            .await
        {
            tracing::warn!(task_id = %task_id, "could not deliver terminal download event: {error}");
        }
        if persistence_failure.is_some() {
            tracing::warn!(task_id = %task.id, "terminal persistence requires attention");
        }
    }

    async fn run_with_retries(&self, handle: &Arc<TaskHandle>) -> RunOutcome {
        let policy = RetryPolicy::new(
            self.dynamic.max_retries.load(Ordering::SeqCst),
            Duration::from_millis(
                self.dynamic
                    .retry_base_delay_ms
                    .load(Ordering::SeqCst)
                    .max(1),
            ),
            Duration::from_secs(30),
        );
        let mut attempt: u32 = 0;
        loop {
            {
                let mut task = handle.task.lock().await;
                task.resume.retry_count = attempt;
                task.updated_at = nexus_core::Timestamp::now();
            }
            match self.run_once(handle).await {
                Ok(outcome) => return outcome,
                Err(error) => {
                    if handle.control.cancel.load(Ordering::SeqCst) {
                        return RunOutcome::Cancelled;
                    }
                    if handle.control.pause.load(Ordering::SeqCst) {
                        return RunOutcome::Paused;
                    }
                    if !error.is_retryable() || policy.delay_before(attempt).is_none() {
                        return RunOutcome::Failed(error);
                    }
                    let delay = policy.delay_before(attempt).unwrap_or_default();
                    let task_id = handle.task.lock().await.id;
                    tracing::warn!(
                        task_id = %task_id,
                        attempt,
                        delay_ms = delay.as_millis(),
                        error = %error,
                        "transient download failure; retrying"
                    );
                    attempt += 1;
                    tokio::select! {
                        _ = tokio::time::sleep(delay) => {}
                        _ = handle.control.stopped() => {
                            return stopped_run_outcome(handle);
                        }
                    }
                    if handle.control.cancel.load(Ordering::SeqCst) {
                        return RunOutcome::Cancelled;
                    }
                }
            }
        }
    }

    async fn run_once(&self, handle: &Arc<TaskHandle>) -> Result<RunOutcome, HttpError> {
        if handle.control.cancel.load(Ordering::SeqCst) {
            return Ok(RunOutcome::Cancelled);
        }
        if handle.control.pause.load(Ordering::SeqCst) {
            return Ok(RunOutcome::Paused);
        }
        let (url, destination, strict_network) = {
            let task = handle.task.lock().await;
            (
                task.source_uri.clone(),
                task.destination.clone(),
                task.resume.strict_network,
            )
        };
        // A retry resumes an active transfer, so it must not regress the
        // legal Downloading state back to Initializing. Initial attempts still
        // follow the normal Pending/Queued/Paused initialization transition.
        let needs_initialization = {
            let task = handle.task.lock().await;
            task.status != DownloadStatus::Downloading
        };
        if needs_initialization {
            self.set_status(handle, DownloadStatus::Initializing)
                .await?;
        }
        let probe = tokio::select! {
            result = probe_url(&self.client, &url, strict_network) => result?,
            _ = handle.control.stopped() => return Ok(stopped_run_outcome(handle)),
        };
        let mut changed_resource = false;
        // Revalidate against saved validators: a changed resource restarts.
        {
            let mut task = handle.task.lock().await;
            let has_progress = task.downloaded_bytes > 0 || !task.resume.segments.is_empty();
            let current = nexus_core::ResumeMetadata {
                etag: probe.etag.clone(),
                last_modified: probe.last_modified.clone(),
                ..Default::default()
            };
            let identity_known = current.etag.is_some() || current.last_modified.is_some();
            let identity_changed =
                has_progress && (!identity_known || !task.resume.matches(&current));
            let size_changed = has_progress
                && task.total_size != 0
                && probe
                    .total_size
                    .is_some_and(|total| total != task.total_size);
            let checksum_changed = has_progress
                && match (&task.resume.expected_sha256, &probe.expected_sha256) {
                    (Some(saved), Some(current)) => !saved.eq_ignore_ascii_case(current),
                    _ => false,
                };
            if identity_changed || size_changed || checksum_changed {
                tracing::info!(task_id = %task.id, "remote resource changed; restarting download");
                changed_resource = true;
                task.downloaded_bytes = 0;
                task.resume.segments.clear();
                task.resume.etag = None;
                task.resume.last_modified = None;
                task.resume.expected_sha256 = None;
            }
            if let Some(total) = probe.total_size {
                task.total_size = total;
            }
            task.resume.etag = probe.etag.clone();
            task.resume.last_modified = probe.last_modified.clone();
            task.resume.accept_ranges = probe.accept_ranges;
            task.resume.content_md5 = probe.content_md5.clone();
            task.resume.expected_sha256 = if changed_resource {
                probe.expected_sha256.clone()
            } else {
                probe
                    .expected_sha256
                    .clone()
                    .or_else(|| task.resume.expected_sha256.clone())
            };
            task.resume.final_url = Some(probe.final_url.to_string());
            if task.filename == "download"
                && let Some(name) = probe.filename.clone()
            {
                task.filename = name;
            }
            if let Some(repository) = &self.repository {
                repository
                    .save_resume_metadata(&task)
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
            }
        }
        if changed_resource {
            self.reset_direct_file(handle).await?;
        }
        let direct = self.prepare_transfer(handle, &destination).await?;
        self.set_status(handle, DownloadStatus::Downloading).await?;
        let max_connections = self
            .dynamic
            .max_segments_per_download
            .load(Ordering::SeqCst)
            .min(32);
        let segmented = probe.accept_ranges
            && strong_probe_validator(&probe).is_some()
            && probe
                .total_size
                .is_some_and(|total| total >= self.config.min_segment_size_bytes.saturating_mul(2))
            && max_connections > 1;
        let outcome = if segmented {
            match self.run_adaptive(handle, &probe, direct).await {
                Err(HttpError::RangeNotSupported) => {
                    // A server can advertise ranges on HEAD and ignore them on
                    // GET. Never retain bytes written under a different
                    // interpretation of the response; restart cleanly in
                    // single-stream mode.
                    self.reset_direct_file(handle).await?;
                    let mut fallback = probe.clone();
                    fallback.accept_ranges = false;
                    {
                        let mut task = handle.task.lock().await;
                        task.resume.accept_ranges = false;
                        task.resume.segments.clear();
                        task.downloaded_bytes = 0;
                    }
                    self.run_single(handle, &fallback).await?
                }
                result => result?,
            }
        } else {
            self.run_single(handle, &probe).await?
        };
        if matches!(outcome, RunOutcome::Completed) {
            self.finalize(handle).await?;
        }
        Ok(outcome)
    }

    /// Reconcile a publication that reached the filesystem but whose metadata
    /// checkpoint did not complete. The final name is authoritative only when
    /// its length/partition and optional checksum prove the completed file.
    async fn reconcile_staged_publication(
        &self,
        handle: &Arc<TaskHandle>,
    ) -> Result<bool, HttpError> {
        let mut task = handle.task.lock().await;
        let (Some(temp), Some(final_path)) = (
            task.resume.temp_path.clone(),
            task.resume.final_path.clone(),
        ) else {
            return Ok(false);
        };
        let final_path = PathBuf::from(final_path);
        if !self.final_file_is_complete(&task, &final_path).await {
            return Ok(false);
        }
        let temp = PathBuf::from(temp);
        match tokio::fs::remove_file(&temp).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(HttpError::Io(error.to_string())),
        }
        task.resume.temp_path = None;
        task.downloaded_bytes = task.total_size;
        task.updated_at = nexus_core::Timestamp::now();
        Ok(true)
    }

    /// Prepare a task-owned staging file and record its intended final name
    /// before any bytes are written. The final name is never created here.
    /// Legacy direct records remain supported for recovery only.
    async fn prepare_transfer(
        &self,
        handle: &Arc<TaskHandle>,
        destination: &Path,
    ) -> Result<bool, HttpError> {
        if self.reconcile_staged_publication(handle).await? {
            return Ok(true);
        }
        let mut task = handle.task.lock().await;
        if is_direct_task(&task) {
            return Ok(true);
        }
        if task.resume.temp_path.is_some() {
            return Ok(false);
        }

        let temp = temp_path_for(destination, &task.filename, &task.id.to_string());
        let joined = safe_join(destination, &task.filename)
            .unwrap_or_else(|| destination.join(sanitize_filename(&task.filename)));
        // This is only a candidate. atomic_finalize performs the actual
        // no-replace publication later, after the complete file is synced.
        let final_path = unique_final_path(&joined);
        task.destination = final_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| destination.to_path_buf());
        task.filename = final_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or(task.filename.clone());
        task.resume.final_path = Some(final_path.to_string_lossy().into_owned());
        task.resume.temp_path = Some(temp.to_string_lossy().into_owned());
        task.updated_at = nexus_core::Timestamp::now();
        if let Some(repository) = &self.repository {
            repository
                .save_resume_metadata(&task)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
        }
        Ok(false)
    }

    async fn reset_direct_file(&self, handle: &Arc<TaskHandle>) -> Result<(), HttpError> {
        let (path, direct) = {
            let task = handle.task.lock().await;
            (transfer_path(&task), is_direct_task(&task))
        };
        if direct {
            let file = open_owned_file(&path).await?;
            file.set_len(0)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            file.sync_all()
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
        } else {
            match tokio::fs::remove_file(&path).await {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(HttpError::Io(error.to_string())),
            }
        }
        let mut task = handle.task.lock().await;
        task.downloaded_bytes = 0;
        task.resume.segments.clear();
        if direct {
            task.resume.temp_path = None;
        } else {
            // Keep the legacy recovery marker so this task remains on its
            // compatibility path; the next run recreates the temporary file.
            task.resume.temp_path = Some(path.to_string_lossy().into_owned());
        }
        task.updated_at = nexus_core::Timestamp::now();
        if let Some(repository) = &self.repository {
            repository
                .save_resume_metadata(&task)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
        }
        Ok(())
    }

    async fn finalize(&self, handle: &Arc<TaskHandle>) -> Result<(), HttpError> {
        // If publication finished before a checkpoint failure, reconcile it
        // and continue through the normal metadata update.
        self.reconcile_staged_publication(handle).await?;
        // Keep the task in Downloading while the file is verified and published.
        // Initializing is only the pre-transfer state; Downloading -> Completed
        // is the legal terminal transition in the domain model.
        let (temp, mut final_path, total, downloaded, direct, expected_sha256) = {
            let task = handle.task.lock().await;
            let direct = is_direct_task(&task);
            let temp = transfer_path(&task);
            let final_path = if let Some(path) = task.resume.final_path.as_ref() {
                PathBuf::from(path)
            } else {
                let joined = safe_join(&task.destination, &task.filename)
                    .unwrap_or_else(|| task.destination.join(sanitize_filename(&task.filename)));
                unique_final_path(&joined)
            };
            (
                temp,
                final_path,
                task.total_size,
                task.downloaded_bytes,
                direct,
                task.resume.expected_sha256.clone(),
            )
        };
        if total != 0 && downloaded != total {
            return Err(HttpError::SizeMismatch {
                downloaded,
                expected: total,
            });
        }
        let sync_path = if direct { &final_path } else { &temp };
        // A writable handle is required by FlushFileBuffers on Windows.
        let file = open_owned_file(sync_path).await?;
        file.sync_all()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        drop(file);
        let actual_length = tokio::fs::metadata(sync_path)
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?
            .len();
        if total != 0 && actual_length != total {
            return Err(HttpError::SizeMismatch {
                downloaded: actual_length,
                expected: total,
            });
        }
        self.verify_checksum(sync_path, expected_sha256.as_deref())
            .await?;
        if !direct {
            loop {
                match atomic_finalize(&temp, &final_path) {
                    Ok(()) => break,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        // Another task or process claimed the candidate after
                        // it was selected. Keep the complete staging file and
                        // choose a fresh no-replace destination.
                        final_path = unique_final_path(&final_path);
                    }
                    Err(error) => return Err(HttpError::Io(error.to_string())),
                }
            }
        }
        let mut task = handle.task.lock().await;
        task.destination = final_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or(task.destination.clone());
        task.filename = final_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or(task.filename.clone());
        task.resume.temp_path = None;
        task.resume.final_path = Some(final_path.to_string_lossy().into_owned());
        task.updated_at = nexus_core::Timestamp::now();
        if let Some(repository) = &self.repository
            && let Err(error) = repository.save_resume_metadata(&task).await
        {
            // The bytes are already published. Do not turn this into a
            // retryable transfer error that could truncate/redownload them;
            // finish_run performs the terminal checkpoint and reports failure.
            tracing::warn!(task_id = %task.id, "could not checkpoint published download: {error}");
        }
        Ok(())
    }

    async fn verify_checksum(&self, path: &Path, expected: Option<&str>) -> Result<(), HttpError> {
        let Some(expected) = expected else {
            return Ok(());
        };
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        let mut hasher = Sha256::new();
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let read = file
                .read(&mut buffer)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            return Err(HttpError::Integrity(format!(
                "expected SHA-256 {expected}, computed {actual}"
            )));
        }
        Ok(())
    }

    /// Apply all three nested budgets before a received chunk is written. If
    /// pause/cancel arrives while a limiter is waiting, stop waiting and let
    /// the caller flush this already-read chunk before observing the control
    /// flag on the next loop iteration. This bounds pause latency without
    /// discarding network bytes or leaving token-bucket state inconsistent.
    async fn acquire_chunk_limits(&self, handle: &TaskHandle, bytes: u64) {
        for limiter in [
            &self.global_limiter,
            &handle.per_download_limiter,
            &handle.queue_limiter,
        ] {
            if handle.control.is_stopped() {
                return;
            }
            tokio::select! {
                _ = limiter.acquire(bytes) => {}
                _ = handle.control.stopped() => return,
            }
        }
    }

    async fn run_single(
        &self,
        handle: &Arc<TaskHandle>,
        probe: &Probe,
    ) -> Result<RunOutcome, HttpError> {
        let (url, path, resume_from, total, direct, if_range, saved_downloaded, strict_network) = {
            let task = handle.task.lock().await;
            let direct = is_direct_task(&task);
            let path = transfer_path(&task);
            let if_range = if probe.accept_ranges {
                task.resume
                    .strong_etag()
                    .map(str::to_owned)
                    .or_else(|| task.resume.last_modified.clone())
            } else {
                None
            };
            // A range without If-Range cannot authenticate the existing
            // prefix. Start at zero and replace the partial file instead.
            let resume_from = if probe.accept_ranges && if_range.is_some() {
                task.downloaded_bytes
            } else {
                0
            };
            let url = task
                .resume
                .final_url
                .clone()
                .unwrap_or_else(|| task.source_uri.clone());
            let saved_downloaded = task.downloaded_bytes;
            let strict_network = task.resume.strict_network;
            (
                url,
                path,
                resume_from,
                task.total_size,
                direct,
                if_range,
                saved_downloaded,
                strict_network,
            )
        };
        let worker_slots = self.worker_slots.clone();
        let global_permit = tokio::select! {
            permit = worker_slots.acquire() => permit,
            _ = handle.control.stopped() => return Ok(stopped_run_outcome(handle)),
        };
        let mut global_permit = Some(global_permit);
        // A direct single-stream file is not preallocated: its length is a
        // useful cross-check, while the persisted offset remains authoritative
        // after a crash between a write and its checkpoint.
        let existing = tokio::fs::metadata(&path).await.ok().map(|meta| meta.len());
        let downloaded = if direct {
            match existing {
                Some(len) if len >= resume_from => resume_from,
                Some(len) => len.min(resume_from),
                None => 0,
            }
        } else {
            match existing {
                Some(len) if len == resume_from => resume_from,
                Some(len) if len < resume_from => len,
                Some(_) => 0,
                None => 0,
            }
        };
        // A paused task can already have a complete file when the process
        // stopped between the final write and finalization. Do not issue a
        // range request at EOF (which would trigger a destructive 416 reset).
        if total > 0 && saved_downloaded == total && existing == Some(total) {
            let file = open_owned_file(&path).await?;
            file.sync_all()
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            drop(file);
            self.persist_progress(handle, total, total).await?;
            return Ok(RunOutcome::Completed);
        }

        // Single-stream requests use the same per-authority budget as range
        // workers. The host's learned limit is applied inside `acquire`.
        let host = host_key(&url)?;
        let host_limits = self.host_limits.clone();
        let host_permit = tokio::select! {
            permit = host_limits.acquire(host, 32) => permit,
            _ = handle.control.stopped() => return Ok(stopped_run_outcome(handle)),
        };
        let mut host_permit = Some(host_permit);
        if downloaded == 0 {
            // Never append to a missing, oversized, or inconsistent partial
            // file. Direct paths are task-owned unique destinations and must
            // remain reserved; legacy temporary files can be removed.
            reset_partial_file(&path, direct).await?;
            let mut task = handle.task.lock().await;
            task.downloaded_bytes = 0;
            task.resume.segments.clear();
        }
        let mut request = self.client.get_with_policy(url.clone(), strict_network);
        if downloaded > 0 {
            request = request.header("Range", format!("bytes={downloaded}-"));
            if let Some(validator) = if_range.as_ref() {
                request = request.header("If-Range", validator.clone());
            }
        }
        if let Ok(parsed) = validate_url(&url)
            && let Some(password) = parsed.password()
        {
            request = request.basic_auth(parsed.username(), Some(password));
        }
        let response_result = tokio::select! {
            result = request.send() => result,
            _ = handle.control.stopped() => return Ok(stopped_run_outcome(handle)),
        };
        let mut response = response_result.map_err(|error| error.into_http_error())?;
        let status = response.status();
        if status.as_u16() == 416 && downloaded > 0 {
            reset_partial_file(&path, direct).await?;
            drop(host_permit.take());
            drop(global_permit.take());
            return Box::pin(self.run_single_fresh(handle, probe)).await;
        }
        if status.as_u16() == 416 {
            return Err(HttpError::HttpStatus {
                status: status.as_u16(),
                url: redacted_url(&validate_url(&url).unwrap_or_else(|_| {
                    Url::parse("http://invalid/").expect("fallback URL is valid")
                })),
            });
        }
        if !status.is_success() {
            return Err(HttpError::HttpStatus {
                status: status.as_u16(),
                url: redacted_url(
                    &validate_url(&url).unwrap_or_else(|_| Url::parse("http://invalid/").unwrap()),
                ),
            });
        }
        if downloaded > 0 {
            if status.as_u16() != 206 {
                // The server ignored If-Range/Range. Restart instead of
                // appending a full representation to an older prefix.
                reset_partial_file(&path, direct).await?;
                drop(host_permit.take());
                drop(global_permit.take());
                return Box::pin(self.run_single_fresh(handle, probe)).await;
            }
            let header = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| {
                    HttpError::InvalidContentRange("206 response without Content-Range".to_owned())
                })?;
            let range = parse_content_range(header)?;
            if total > 0 && range.total != Some(total) {
                return Err(HttpError::InvalidContentRange(
                    "206 response total does not match the probed size".to_owned(),
                ));
            }
            let expected_end = if total > 0 { total - 1 } else { range.end };
            validate_content_range(
                range,
                downloaded,
                expected_end,
                (total > 0).then_some(total),
            )?;
            if !response_validators_match(&response, if_range.as_deref()) {
                reset_partial_file(&path, direct).await?;
                drop(host_permit.take());
                drop(global_permit.take());
                return Box::pin(self.run_single_fresh(handle, probe)).await;
            }
        } else if status.as_u16() == 206 {
            // A 206 response to an un-ranged request is invalid; validate
            // its range before trusting any byte of it.
            let Some(header) = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
            else {
                return Err(HttpError::InvalidContentRange(
                    "206 response without Content-Range".to_owned(),
                ));
            };
            let range = parse_content_range(header)?;
            let response_total = range.total.ok_or_else(|| {
                HttpError::InvalidContentRange(
                    "206 response to an un-ranged request has no total size".to_owned(),
                )
            })?;
            if range.start != 0 || range.end.checked_add(1) != Some(response_total) {
                return Err(HttpError::InvalidContentRange(
                    "206 response to an un-ranged request is not the complete representation"
                        .to_string(),
                ));
            }
            validate_content_range(range, 0, response_total - 1, Some(response_total))?;
        }
        let content_length = parse_content_length(
            response
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok()),
        );
        if let (Some(body_length), Some(expected_total)) =
            (content_length, (total > 0).then_some(total))
        {
            let expected_body = if downloaded > 0 {
                expected_total.saturating_sub(downloaded)
            } else {
                expected_total
            };
            if body_length != expected_body {
                return Err(HttpError::InvalidContentRange(format!(
                    "Content-Length {body_length} does not match expected body length {expected_body}"
                )));
            }
        }
        let total = content_length
            .map(|length| length.saturating_add(downloaded))
            .or(Some(total))
            .unwrap_or(total);
        {
            let mut task = handle.task.lock().await;
            task.total_size = total;
            task.downloaded_bytes = downloaded;
        }
        self.stream_into_file(handle, &mut response, &path, downloaded, total)
            .await
    }

    async fn run_single_fresh(
        &self,
        handle: &Arc<TaskHandle>,
        probe: &Probe,
    ) -> Result<RunOutcome, HttpError> {
        {
            let mut task = handle.task.lock().await;
            task.downloaded_bytes = 0;
            task.resume.segments.clear();
        }
        // Re-run without a range by clearing the saved progress first.
        let mut probe = probe.clone();
        probe.accept_ranges = false;
        Box::pin(self.run_single(handle, &probe)).await
    }

    async fn stream_into_file(
        &self,
        handle: &Arc<TaskHandle>,
        response: &mut reqwest::Response,
        temp: &Path,
        start: u64,
        total: u64,
    ) -> Result<RunOutcome, HttpError> {
        // Both legacy staging files and new task-owned staging files use
        // create_new when absent; never follow a caller-created symlink at the
        // staging pathname.
        let mut file = open_owned_file(temp).await?;
        let length = file
            .metadata()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?
            .len();
        if length < start {
            return Err(HttpError::Network(format!(
                "partial file length {length} is behind checkpoint {start}"
            )));
        }
        if total != 0 && start > total {
            return Err(HttpError::SizeMismatch {
                downloaded: start,
                expected: total,
            });
        }
        file.seek(SeekFrom::Start(start))
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        // The single-stream file contains only bytes before `start`; truncate
        // any stale tail before writing the replacement response.
        file.set_len(start)
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        let mut tracker = SpeedTracker::default();
        let mut downloaded = start;
        let mut last_emit = Instant::now();
        let mut last_persist = Instant::now();
        let mut since_flush: u64 = 0;
        loop {
            if handle.control.cancel.load(Ordering::SeqCst) {
                let _ = file.sync_all().await;
                self.cleanup_temp(handle).await;
                return Ok(RunOutcome::Cancelled);
            }
            if handle.control.pause.load(Ordering::SeqCst) {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                self.persist_progress(handle, downloaded, total).await?;
                return Ok(RunOutcome::Paused);
            }
            let chunk_result = tokio::select! {
                result = response.chunk() => result,
                _ = handle.control.stopped() => {
                    let _ = file.sync_all().await;
                    self.persist_progress(handle, downloaded, total).await?;
                    return Ok(stopped_run_outcome(handle));
                }
            };
            let chunk = match chunk_result {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(error) => {
                    let _ = file.sync_all().await;
                    self.persist_progress(handle, downloaded, total).await?;
                    return Err(HttpError::Network(network_error(&error)));
                }
            };
            if chunk.is_empty() {
                continue;
            }
            let allowed = if total == 0 {
                chunk.len()
            } else {
                usize::try_from(total.saturating_sub(downloaded))
                    .unwrap_or(usize::MAX)
                    .min(chunk.len())
            };
            if allowed == 0 {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                self.persist_progress(handle, downloaded, total).await?;
                return Err(HttpError::SizeMismatch {
                    downloaded,
                    expected: total,
                });
            }
            self.acquire_chunk_limits(handle, allowed as u64).await;
            if let Err(error) = file.write_all(&chunk[..allowed]).await {
                let _ = file.sync_all().await;
                self.persist_progress(handle, downloaded, total).await?;
                return Err(HttpError::Io(error.to_string()));
            }
            downloaded = downloaded.saturating_add(allowed as u64);
            {
                let mut task = handle.task.lock().await;
                task.downloaded_bytes = downloaded;
                task.total_size = total;
            }
            tracker.record(allowed as u64);
            since_flush = since_flush.saturating_add(allowed as u64);
            if allowed < chunk.len() {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                self.persist_progress(handle, downloaded, total).await?;
                return Err(HttpError::SizeMismatch {
                    downloaded,
                    expected: total,
                });
            }
            if since_flush >= 1_048_576 {
                file.flush()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                since_flush = 0;
            }
            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                self.emit_progress(handle, downloaded, total, &tracker)
                    .await;
                last_emit = Instant::now();
            }
            if last_persist.elapsed() >= PERSIST_INTERVAL {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                self.persist_progress(handle, downloaded, total).await?;
                last_persist = Instant::now();
            }
        }
        file.sync_all()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        drop(file);
        self.persist_progress(handle, downloaded, total).await?;
        self.emit_progress(handle, downloaded, total, &tracker)
            .await;
        if total != 0 && downloaded < total {
            return Err(HttpError::Network(format!(
                "short response: downloaded {downloaded} of {total} bytes"
            )));
        }
        if total != 0 && downloaded > total {
            return Err(HttpError::SizeMismatch {
                downloaded,
                expected: total,
            });
        }
        Ok(RunOutcome::Completed)
    }

    async fn run_adaptive(
        &self,
        handle: &Arc<TaskHandle>,
        probe: &Probe,
        direct: bool,
    ) -> Result<RunOutcome, HttpError> {
        let (url, path, total, mut segments, saved_limit) = {
            let task = handle.task.lock().await;
            let total = probe.total_size.unwrap_or(task.total_size);
            debug_assert_eq!(direct, is_direct_task(&task));
            let path = transfer_path(&task);
            let url = task
                .resume
                .final_url
                .clone()
                .unwrap_or_else(|| task.source_uri.clone());
            (
                url,
                path,
                total,
                task.resume.segments.clone(),
                task.resume.server_connection_limit,
            )
        };
        if total == 0 {
            return self.run_single(handle, probe).await;
        }
        let max_connections = self
            .dynamic
            .max_segments_per_download
            .load(Ordering::SeqCst)
            .clamp(1, 32);
        if segments.is_empty() || !SegmentTable::new(segments.clone()).covers(total) {
            segments =
                segment_boundaries(total, max_connections, self.config.min_segment_size_bytes);
        }
        if segments.is_empty() {
            return self.run_single(handle, probe).await;
        }
        let host = host_key(&url)?;
        let shared_limit = self.host_limits.limit(&host);
        let server_limit = match (saved_limit, shared_limit) {
            (Some(saved), Some(shared)) => Some(saved.min(shared)),
            (Some(saved), None) => Some(saved),
            (None, shared) => shared,
        };
        if let Some(limit) = server_limit {
            self.host_limits.set_limit(&host, limit);
        }
        let adaptive = self.dynamic.adaptive_connections.load(Ordering::SeqCst);
        let mut controller = AdaptiveController::new(max_connections, adaptive);
        if let Some(limit) = server_limit {
            controller.set_max(limit);
        }
        let table = SegmentTable::new(segments);
        if !table.covers(total) {
            return Err(HttpError::InvalidContentRange(
                "saved segments do not cover the expected file".to_owned(),
            ));
        }
        let shared = Arc::new(AdaptiveShared::new(table, controller, server_limit));

        // Preallocate only the segmented direct file. A length mismatch means
        // the previous checkpoint cannot be trusted (for example, a crash
        // during preallocation), so restart the range partition safely.
        let file = open_owned_file(&path).await?;
        let length = file
            .metadata()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?
            .len();
        if length != total {
            file.set_len(total)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            // A crash during preallocation can leave a file whose length no
            // longer proves which bytes were checkpointed. Discard all range
            // progress rather than carrying it into a new partition.
            let fresh = SegmentTable::new(segment_boundaries(
                total,
                max_connections,
                self.config.min_segment_size_bytes,
            ));
            if fresh.snapshot().is_empty() || !fresh.covers(total) {
                return Err(HttpError::RangeNotSupported);
            }
            *shared.table.lock().await = fresh;
        }
        file.sync_all()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        drop(file);
        {
            let segments = shared.table.lock().await.snapshot();
            let downloaded = shared.table.lock().await.total_downloaded();
            let mut task = handle.task.lock().await;
            task.resume.segments = segments;
            task.downloaded_bytes = downloaded;
            task.resume.server_connection_limit = shared.host_limit();
            task.updated_at = nexus_core::Timestamp::now();
        }
        self.persist_adaptive(handle, &shared).await?;

        let probe = Arc::new(probe.clone());
        let mut joins = tokio::task::JoinSet::new();
        for worker_id in 0..max_connections {
            let engine = self.clone_for_segment();
            let handle = handle.clone();
            let shared = shared.clone();
            let probe = probe.clone();
            let url = url.clone();
            let path = path.clone();
            let host = host.clone();
            joins.spawn(async move {
                engine
                    .adaptive_worker(
                        handle,
                        shared,
                        probe.as_ref(),
                        &url,
                        &path,
                        &host,
                        total,
                        worker_id,
                    )
                    .await
            });
        }

        let mut outcome = RunOutcome::Completed;
        while let Some(join) = joins.join_next().await {
            match join {
                Ok(Ok(RunOutcome::Completed)) => {}
                Ok(Ok(RunOutcome::Paused)) => {
                    if matches!(&outcome, RunOutcome::Completed) {
                        outcome = RunOutcome::Paused;
                    }
                }
                Ok(Ok(RunOutcome::Cancelled)) => outcome = RunOutcome::Cancelled,
                Ok(Ok(RunOutcome::Failed(error))) => {
                    joins.abort_all();
                    while joins.join_next().await.is_some() {}
                    let _ = self.persist_adaptive(handle, &shared).await;
                    return Err(error);
                }
                Ok(Err(error)) => {
                    joins.abort_all();
                    while joins.join_next().await.is_some() {}
                    let _ = self.persist_adaptive(handle, &shared).await;
                    return Err(error);
                }
                Err(error) => {
                    joins.abort_all();
                    while joins.join_next().await.is_some() {}
                    let _ = self.persist_adaptive(handle, &shared).await;
                    return Err(HttpError::Network(format!(
                        "adaptive worker failed: {error}"
                    )));
                }
            }
        }
        if !matches!(outcome, RunOutcome::Completed) {
            self.persist_adaptive(handle, &shared).await?;
            return Ok(outcome);
        }
        let (complete, covers, downloaded) = {
            let table = shared.table.lock().await;
            (
                table.all_complete(),
                table.covers(total),
                table.total_downloaded(),
            )
        };
        if !complete || !covers || downloaded != total {
            return Err(HttpError::SizeMismatch {
                downloaded,
                expected: total,
            });
        }
        self.persist_adaptive(handle, &shared).await?;
        self.emit_adaptive_progress(handle, &shared).await;
        Ok(RunOutcome::Completed)
    }

    #[allow(clippy::too_many_arguments)]
    async fn adaptive_worker(
        &self,
        handle: Arc<TaskHandle>,
        shared: Arc<AdaptiveShared>,
        probe: &Probe,
        url: &str,
        path: &Path,
        host: &str,
        total: u64,
        worker_id: u32,
    ) -> Result<RunOutcome, HttpError> {
        let mut tracker = SpeedTracker::default();
        loop {
            if handle.control.cancel.load(Ordering::SeqCst) {
                return Ok(RunOutcome::Cancelled);
            }
            if handle.control.pause.load(Ordering::SeqCst) {
                return Ok(RunOutcome::Paused);
            }
            let (complete, downloaded) = {
                let table = shared.table.lock().await;
                (table.all_complete(), table.total_downloaded())
            };
            if complete {
                return Ok(RunOutcome::Completed);
            }
            shared.observe(downloaded);
            if !shared.budget.try_enter() {
                Self::wait_for_adaptive_change(&handle, &shared).await;
                continue;
            }
            let assignment = shared
                .table
                .lock()
                .await
                .claim(worker_id, self.config.min_segment_size_bytes);
            let Some(segment) = assignment else {
                shared.budget.exit();
                Self::wait_for_adaptive_change(&handle, &shared).await;
                continue;
            };
            let result = self
                .download_adaptive_assignment(
                    &handle,
                    &shared,
                    probe,
                    url,
                    path,
                    host,
                    total,
                    segment,
                    worker_id,
                    &mut tracker,
                )
                .await;
            shared.budget.exit();
            match result {
                Ok(AdaptiveAssignmentOutcome::Complete) => {
                    shared.table.lock().await.complete(segment.index, worker_id);
                    self.sync_adaptive_task(&handle, &shared).await;
                }
                Ok(AdaptiveAssignmentOutcome::Split) => {
                    shared.table.lock().await.release(worker_id);
                    self.sync_adaptive_task(&handle, &shared).await;
                }
                Ok(AdaptiveAssignmentOutcome::Paused) => {
                    shared.table.lock().await.release(worker_id);
                    self.persist_adaptive(&handle, &shared).await?;
                    return Ok(RunOutcome::Paused);
                }
                Ok(AdaptiveAssignmentOutcome::Cancelled) => {
                    shared.table.lock().await.release(worker_id);
                    self.persist_adaptive(&handle, &shared).await?;
                    return Ok(RunOutcome::Cancelled);
                }
                Err(error) => {
                    let retry = {
                        let mut table = shared.table.lock().await;
                        table.release(worker_id);
                        if !error.is_retryable() {
                            None
                        } else {
                            let count = table
                                .record_retry(segment.index)
                                .unwrap_or(segment.retry_count.saturating_add(1));
                            let max_retries = self.dynamic.max_retries.load(Ordering::SeqCst);
                            if count > max_retries {
                                None
                            } else {
                                let policy = RetryPolicy::new(
                                    max_retries,
                                    Duration::from_millis(
                                        self.dynamic
                                            .retry_base_delay_ms
                                            .load(Ordering::SeqCst)
                                            .max(1),
                                    ),
                                    Duration::from_secs(30),
                                );
                                let mut delay = policy
                                    .delay_before(count.saturating_sub(1))
                                    .unwrap_or(Duration::from_millis(1));
                                if let Some(host_delay) = self.host_limits.retry_delay(host) {
                                    delay = delay.max(host_delay);
                                }
                                table.defer(segment.index, delay);
                                Some(delay)
                            }
                        }
                    };
                    let _ = self.persist_adaptive(&handle, &shared).await;
                    if retry.is_some() {
                        continue;
                    }
                    return Err(error);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_adaptive_assignment(
        &self,
        handle: &Arc<TaskHandle>,
        shared: &Arc<AdaptiveShared>,
        probe: &Probe,
        url: &str,
        path: &Path,
        host: &str,
        total: u64,
        assignment: Segment,
        worker_id: u32,
        tracker: &mut SpeedTracker,
    ) -> Result<AdaptiveAssignmentOutcome, HttpError> {
        let start = assignment.next_offset();
        let end = assignment.end;
        let validator = Some(
            strong_probe_validator(probe)
                .ok_or(HttpError::ResourceChanged)?
                .to_owned(),
        );
        let strict_network = handle.task.lock().await.resume.strict_network;
        let mut request = self
            .client
            .get_with_policy(url, strict_network)
            .header("Range", format!("bytes={start}-{end}"));
        if let Some(validator) = validator.as_ref() {
            request = request.header("If-Range", validator.clone());
        }
        if let Ok(parsed) = validate_url(url)
            && let Some(password) = parsed.password()
        {
            request = request.basic_auth(parsed.username(), Some(password));
        }

        let worker_slots = self.worker_slots.clone();
        let _global_permit: GlobalConnectionPermit = tokio::select! {
            permit = worker_slots.acquire() => permit,
            _ = handle.control.stopped() => {
                return Ok(stopped_assignment(handle));
            }
        };
        let _host_permit: HostPermit = tokio::select! {
            permit = self.host_limits.acquire(host.to_owned(), shared.budget.target()) => permit,
            _ = handle.control.stopped() => {
                return Ok(stopped_assignment(handle));
            }
        };
        let response_result = tokio::select! {
            result = request.send() => result,
            _ = handle.control.stopped() => return Ok(stopped_assignment(handle)),
        };
        let mut response = match response_result {
            Ok(response) => response,
            Err(error) => {
                if worker_id != 0 && error.is_connect() {
                    let limit = self.host_limits.reject(host, None);
                    shared.set_host_limit(limit);
                }
                return Err(error.into_http_error());
            }
        };
        let status = response.status();
        if matches!(status.as_u16(), 403 | 429 | 503) && worker_id != 0 {
            let limit = self.host_limits.reject(host, retry_after(&response));
            shared.set_host_limit(limit);
        }
        if status.as_u16() == 200 || status.as_u16() == 416 {
            return Err(HttpError::RangeNotSupported);
        }
        if status.as_u16() == 403 {
            return Err(HttpError::ConnectionRejected {
                status: status.as_u16(),
                url: redacted_url(&validate_url(url).unwrap_or_else(|_| {
                    Url::parse("http://invalid/").expect("fallback URL is valid")
                })),
            });
        }
        if status.as_u16() != 206 {
            return Err(HttpError::HttpStatus {
                status: status.as_u16(),
                url: redacted_url(
                    &validate_url(url).unwrap_or_else(|_| Url::parse("http://invalid/").unwrap()),
                ),
            });
        }
        let header = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| {
                HttpError::InvalidContentRange("206 response without Content-Range".to_owned())
            })?;
        let range = parse_content_range(header)?;
        if range.total != Some(total) {
            return Err(HttpError::InvalidContentRange(
                "206 response total does not match the expected size".to_owned(),
            ));
        }
        validate_content_range(range, start, end, Some(total))?;
        if let Some(length) = parse_content_length(
            response
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok()),
        ) && length != assignment.remaining()
        {
            return Err(HttpError::InvalidContentRange(format!(
                "partial response length {length} does not match requested range {}",
                assignment.remaining()
            )));
        }
        if !response_validators_match(&response, validator.as_deref()) {
            return Err(HttpError::ResourceChanged);
        }

        let mut file = open_owned_file(path).await?;
        let mut downloaded = assignment.downloaded_bytes;
        let mut position = start;
        let mut last_emit = Instant::now();
        let mut last_persist = Instant::now();
        let mut since_flush = 0_u64;
        loop {
            if handle.control.cancel.load(Ordering::SeqCst) {
                let _ = file.sync_all().await;
                let _ = self.persist_adaptive(handle, shared).await;
                return Ok(AdaptiveAssignmentOutcome::Cancelled);
            }
            if handle.control.pause.load(Ordering::SeqCst) {
                let _ = file.sync_all().await;
                let _ = self.persist_adaptive(handle, shared).await;
                return Ok(AdaptiveAssignmentOutcome::Paused);
            }
            let (window, complete) = {
                let table = shared.table.lock().await;
                let complete = table
                    .snapshot()
                    .into_iter()
                    .find(|segment| segment.index == assignment.index)
                    .is_some_and(|segment| segment.is_complete());
                (table.write_window(assignment.index, worker_id), complete)
            };
            if complete {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                return Ok(AdaptiveAssignmentOutcome::Complete);
            }
            let Some((offset, _)) = window else {
                return Ok(AdaptiveAssignmentOutcome::Split);
            };
            if offset != position {
                return Ok(AdaptiveAssignmentOutcome::Split);
            }
            let chunk_result = tokio::select! {
                result = response.chunk() => result,
                _ = handle.control.stopped() => {
                    let _ = file.sync_all().await;
                    let _ = self.persist_adaptive(handle, shared).await;
                    return Ok(stopped_assignment(handle));
                }
            };
            let chunk = match chunk_result {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(error) => {
                    let _ = file.sync_all().await;
                    let _ = self.persist_adaptive(handle, shared).await;
                    return Err(HttpError::Network(network_error(&error)));
                }
            };
            if chunk.is_empty() {
                continue;
            }
            self.acquire_chunk_limits(handle, chunk.len() as u64).await;
            let (progress, allowed) = {
                let _write_gate = shared.write_gate.lock().await;
                let current_end = {
                    let mut table = shared.table.lock().await;
                    match table.begin_write(assignment.index, worker_id, position) {
                        Some(end) => end,
                        None => return Ok(AdaptiveAssignmentOutcome::Split),
                    }
                };
                let available = current_end.saturating_sub(offset).saturating_add(1);
                let allowed = usize::try_from(available)
                    .unwrap_or(usize::MAX)
                    .min(chunk.len());
                if allowed == 0 {
                    return Ok(AdaptiveAssignmentOutcome::Split);
                }
                if let Err(error) = file.seek(SeekFrom::Start(offset)).await {
                    return Err(HttpError::Io(error.to_string()));
                }
                if let Err(error) = file.write_all(&chunk[..allowed]).await {
                    return Err(HttpError::Io(error.to_string()));
                }
                downloaded = downloaded.saturating_add(allowed as u64);
                position = position.saturating_add(allowed as u64);
                tracker.record(allowed as u64);
                shared.tracker.lock().await.record(allowed as u64);
                since_flush = since_flush.saturating_add(allowed as u64);
                let speed = tracker.bytes_per_second();
                let progress = shared.table.lock().await.record_progress(
                    assignment.index,
                    worker_id,
                    downloaded,
                    speed,
                );
                (progress, allowed)
            };
            let Some(total_downloaded) = progress else {
                return Ok(AdaptiveAssignmentOutcome::Split);
            };
            shared.observe(total_downloaded);
            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                self.sync_adaptive_task(handle, shared).await;
                self.emit_adaptive_progress(handle, shared).await;
                last_emit = Instant::now();
            }
            if since_flush >= 1_048_576 || last_persist.elapsed() >= PERSIST_INTERVAL {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                self.persist_adaptive(handle, shared).await?;
                since_flush = 0;
                last_persist = Instant::now();
            }
            let complete = shared
                .table
                .lock()
                .await
                .snapshot()
                .into_iter()
                .find(|segment| segment.index == assignment.index)
                .is_some_and(|segment| segment.is_complete());
            if complete {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                return Ok(AdaptiveAssignmentOutcome::Complete);
            }
            if allowed < chunk.len() {
                // The victim's range was shrunk after this response arrived.
                // Extra bytes are discarded; the new suffix owner will fetch
                // them, so no overlap or gap is introduced.
                return Ok(AdaptiveAssignmentOutcome::Split);
            }
        }
        file.sync_all()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        let (complete, downloaded_total) = {
            let table = shared.table.lock().await;
            let complete = table
                .snapshot()
                .into_iter()
                .find(|segment| segment.index == assignment.index)
                .is_some_and(|segment| segment.is_complete());
            (complete, table.total_downloaded())
        };
        if complete {
            return Ok(AdaptiveAssignmentOutcome::Complete);
        }
        let _ = self.persist_adaptive(handle, shared).await;
        Err(HttpError::Network(format!(
            "short range response: downloaded {downloaded_total} of {total} bytes"
        )))
    }

    async fn sync_adaptive_task(&self, handle: &Arc<TaskHandle>, shared: &AdaptiveShared) {
        let (segments, downloaded) = {
            let table = shared.table.lock().await;
            (table.snapshot(), table.total_downloaded())
        };
        let mut task = handle.task.lock().await;
        task.resume.segments = segments;
        task.downloaded_bytes = downloaded;
        task.resume.server_connection_limit = shared.host_limit();
        task.updated_at = nexus_core::Timestamp::now();
    }

    async fn persist_adaptive(
        &self,
        handle: &Arc<TaskHandle>,
        shared: &AdaptiveShared,
    ) -> Result<(), HttpError> {
        let (path, expected_total) = {
            let task = handle.task.lock().await;
            (transfer_path(&task), task.total_size)
        };
        let _checkpoint = handle.checkpoint.lock().await;
        let _write_gate = shared.write_gate.lock().await;
        let file = open_owned_file(&path).await?;
        let length = file
            .metadata()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?
            .len();
        if expected_total != 0 && length != expected_total {
            return Err(HttpError::ResourceChanged);
        }
        file.sync_all()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        drop(file);
        self.sync_adaptive_task(handle, shared).await;
        let task = handle.task.lock().await;
        if let Some(repository) = &self.repository {
            repository
                .save_resume_metadata(&task)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
        }
        Ok(())
    }

    async fn emit_adaptive_progress(&self, handle: &Arc<TaskHandle>, shared: &AdaptiveShared) {
        let (downloaded, total) = {
            let downloaded = shared.table.lock().await.total_downloaded();
            let total = handle.task.lock().await.total_size;
            (downloaded, total)
        };
        let tracker = shared.tracker.lock().await;
        self.emit_progress(handle, downloaded, total, &tracker)
            .await;
    }

    async fn wait_for_adaptive_change(handle: &TaskHandle, shared: &AdaptiveShared) {
        tokio::select! {
            _ = handle.control.stopped() => {}
            _ = shared.budget.changed.notified() => {}
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
    }

    fn clone_for_segment(&self) -> Arc<Self> {
        self.this
            .upgrade()
            .expect("HttpEngine is always constructed inside an Arc")
    }

    async fn persist_progress(
        &self,
        handle: &Arc<TaskHandle>,
        downloaded: u64,
        total: u64,
    ) -> Result<(), HttpError> {
        let mut task = handle.task.lock().await;
        task.downloaded_bytes = downloaded;
        task.total_size = total;
        task.updated_at = nexus_core::Timestamp::now();
        if let Some(repository) = &self.repository {
            repository
                .save_resume_metadata(&task)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
        }
        Ok(())
    }

    async fn cleanup_temp(&self, handle: &Arc<TaskHandle>) {
        if !self.dynamic.delete_temp_on_cancel.load(Ordering::SeqCst) {
            return;
        }
        let (path, direct) = {
            let task = handle.task.lock().await;
            (transfer_path(&task), is_direct_task(&task))
        };
        let _ = tokio::fs::remove_file(path).await;
        let mut task = handle.task.lock().await;
        task.resume.temp_path = None;
        task.resume.final_path = None;
        task.downloaded_bytes = 0;
        task.resume.segments.clear();
        if direct {
            task.updated_at = nexus_core::Timestamp::now();
        }
    }

    async fn emit_progress(
        &self,
        handle: &Arc<TaskHandle>,
        downloaded: u64,
        total: u64,
        tracker: &SpeedTracker,
    ) {
        let speed = tracker.bytes_per_second();
        self.speeds
            .write()
            .await
            .insert(handle.task.lock().await.id, speed);
        let task = handle.task.lock().await;
        self.emit(
            &task,
            EngineEventKind::Progress {
                downloaded_bytes: downloaded,
                total_size: total,
                speed_bps: speed,
                eta_seconds: tracker.eta_seconds(downloaded, total),
            },
        )
        .await;
    }

    async fn emit(&self, task: &DownloadTask, kind: EngineEventKind) {
        if self
            .events
            .emit(EngineEvent::new(task.id, kind))
            .await
            .is_err()
        {
            tracing::warn!(task_id = %task.id, "engine event receiver is closed");
        }
    }

    async fn emit_status(&self, task: &DownloadTask) {
        self.emit(
            task,
            EngineEventKind::StatusChanged {
                status: task.status,
            },
        )
        .await;
    }

    async fn set_status(
        &self,
        handle: &Arc<TaskHandle>,
        status: DownloadStatus,
    ) -> Result<(), HttpError> {
        let task = {
            let mut task = handle.task.lock().await;
            if task.status != status {
                task.transition_to(status)
                    .map_err(|error| HttpError::InvalidState(error.to_string()))?;
            }
            task.updated_at = nexus_core::Timestamp::now();
            task.clone()
        };
        self.emit(&task, EngineEventKind::StatusChanged { status })
            .await;
        Ok(())
    }
    async fn checkpoint_for_shutdown(&self, task: &mut DownloadTask) -> Result<(), EngineError> {
        let path = transfer_path(task);
        match tokio::fs::metadata(&path).await {
            Ok(_) => {
                let file = open_owned_file(&path)
                    .await
                    .map_err(|error| EngineError::Internal(error.to_string()))?;
                file.sync_all()
                    .await
                    .map_err(|error| EngineError::Internal(error.to_string()))?;
                drop(file);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(EngineError::Internal(error.to_string())),
        }
        if task.resume.temp_path.is_some() {
            self.recover_staged_task(task).await
        } else if is_direct_task(task) {
            self.recover_direct_task(task).await
        } else {
            self.recover_legacy_task(task).await
        }
        .map_err(|error| EngineError::Internal(error.to_string()))?;
        task.updated_at = nexus_core::Timestamp::now();
        Ok(())
    }
}

async fn open_owned_file(path: &Path) -> Result<tokio::fs::File, HttpError> {
    open_owned_file_with_truncation(path, false).await
}

async fn open_owned_file_with_truncation(
    path: &Path,
    truncate: bool,
) -> Result<tokio::fs::File, HttpError> {
    let create_new = match tokio::fs::symlink_metadata(path).await {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(HttpError::Io(
                    "refusing to open a non-regular transfer file".to_owned(),
                ));
            }
            false
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) => return Err(HttpError::Io(error.to_string())),
    };

    let mut options = std::fs::OpenOptions::new();
    options.write(true).truncate(truncate);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // Do not follow a reparse point if it is swapped in after the metadata
        // check. The subsequent file operation must fail rather than write
        // through an attacker-controlled link.
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    if create_new {
        options.create_new(true);
    }
    let file = options
        .open(path)
        .map_err(|error| HttpError::Io(error.to_string()))?;
    Ok(tokio::fs::File::from_std(file))
}

async fn reset_partial_file(path: &Path, direct: bool) -> Result<(), HttpError> {
    if !direct {
        match tokio::fs::remove_file(path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(HttpError::Io(error.to_string())),
        }
        return Ok(());
    }

    // The direct path was reserved with create_new. Truncate that owned file
    // rather than unlinking it and accidentally making its name available to
    // another task. If it disappeared externally, recreate it atomically and
    // fail if somebody else claimed the name first.
    let file = open_owned_file_with_truncation(path, true).await?;
    file.sync_all()
        .await
        .map_err(|error| HttpError::Io(error.to_string()))?;
    Ok(())
}

fn stopped_run_outcome(handle: &TaskHandle) -> RunOutcome {
    if handle.control.cancel.load(Ordering::SeqCst) {
        RunOutcome::Cancelled
    } else {
        RunOutcome::Paused
    }
}

fn stopped_assignment(handle: &TaskHandle) -> AdaptiveAssignmentOutcome {
    if handle.control.cancel.load(Ordering::SeqCst) {
        AdaptiveAssignmentOutcome::Cancelled
    } else {
        AdaptiveAssignmentOutcome::Paused
    }
}

fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    let value = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())?;
    if let Ok(seconds) = value.trim().parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let date = httpdate::parse_http_date(value).ok()?;
    Some(
        date.duration_since(SystemTime::now())
            .unwrap_or(Duration::ZERO),
    )
}

fn strong_probe_validator(probe: &Probe) -> Option<&str> {
    probe
        .etag
        .as_deref()
        .filter(|etag| !etag.trim_start().starts_with("W/"))
        .or(probe.last_modified.as_deref())
}

fn host_key(raw_url: &str) -> Result<String, HttpError> {
    let url = validate_url(raw_url).map_err(|error| HttpError::InvalidUrl(error.to_string()))?;
    let host = url
        .host_str()
        .ok_or_else(|| HttpError::InvalidUrl("URL has no host".to_owned()))?;
    let port = url.port_or_known_default().unwrap_or(0);
    Ok(format!("{}://{host}:{port}", url.scheme()))
}

fn response_validators_match(response: &reqwest::Response, expected: Option<&str>) -> bool {
    let Some(expected) = expected else {
        // A missing expected validator cannot authenticate a resumed or
        // segmented representation. Never fail open for range requests.
        return false;
    };
    let etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|value| value.to_str().ok());
    let last_modified = response
        .headers()
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|value| value.to_str().ok());
    if expected.trim_start().starts_with('"') {
        // A strong ETag is the only matching validator for an ETag-based
        // If-Range request. In particular, a different Last-Modified value
        // cannot substitute for it.
        return etag.is_some_and(|actual| actual == expected);
    }
    // Last-Modified is used only when no strong ETag was available. If the
    // server omits it on a 206, the saved prefix cannot be authenticated.
    last_modified.is_some_and(|actual| actual == expected)
}

#[async_trait]
impl DownloadEngine for HttpEngine {
    fn protocol(&self) -> DownloadProtocol {
        DownloadProtocol::Http
    }

    async fn create_task(&self, task: DownloadTask) -> Result<(), EngineError> {
        if !matches!(
            task.protocol,
            DownloadProtocol::Http | DownloadProtocol::Https
        ) {
            return Err(EngineError::UnsupportedProtocol(task.protocol));
        }
        let source_validation = if task.resume.strict_network {
            validate_url_strict(&task.source_uri)
        } else {
            validate_url(&task.source_uri)
        };
        source_validation.map_err(|error| {
            EngineError::Internal(format!("download source failed validation: {error}"))
        })?;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EngineError::Shutdown("engine is shutting down".into()));
        }
        if let Some(repository) = &self.repository {
            repository
                .insert_task(&task)
                .await
                .map_err(|error| EngineError::Internal(error.to_string()))?;
        }
        // Only a new/pending task may be started by creation. Persisted
        // active/failed/terminal records must go through recovery or the
        // explicit resume/retry operation, never an illegal status transition.
        let should_start = task.status == DownloadStatus::Pending;
        let handle = self.handle_for(task).await;
        let _operation = handle.operation.lock().await;
        if should_start {
            self.spawn_run(handle.clone()).await?;
        }
        Ok(())
    }

    async fn inspect(&self, task_id: Uuid) -> Result<DownloadTask, EngineError> {
        if let Some(handle) = self.handles.read().await.get(&task_id) {
            return Ok(handle.task.lock().await.clone());
        }
        if let Some(repository) = &self.repository
            && let Some(task) = repository
                .get_task_with_segments(task_id)
                .await
                .map_err(|error| EngineError::Internal(error.to_string()))?
        {
            return Ok(task);
        }
        Err(EngineError::TaskNotFound(task_id))
    }

    async fn pause(&self, task_id: Uuid) -> Result<(), EngineError> {
        let handle = self.ensure_handle(task_id).await?;
        let _operation = handle.operation.lock().await;
        handle.control.request_pause();
        if !handle.running.load(Ordering::SeqCst) {
            let paused_task = {
                let mut task = handle.task.lock().await;
                if matches!(
                    task.status,
                    DownloadStatus::Pending
                        | DownloadStatus::Queued
                        | DownloadStatus::Initializing
                        | DownloadStatus::Downloading
                ) {
                    if task.status == DownloadStatus::Pending {
                        task.transition_to(DownloadStatus::Queued)
                            .map_err(|error| EngineError::Internal(error.to_string()))?;
                    }
                    task.transition_to(DownloadStatus::Paused)
                        .map_err(|error| EngineError::Internal(error.to_string()))?;
                    task.updated_at = nexus_core::Timestamp::now();
                    Some(task.clone())
                } else {
                    None
                }
            };
            if let Some(task) = paused_task {
                // Persist the user-visible paused state even when no run loop
                // exists for a rule-queued task.
                if let Some(repository) = &self.repository {
                    repository
                        .save_resume_metadata(&task)
                        .await
                        .map_err(|error| EngineError::Internal(error.to_string()))?;
                }
                self.emit_status(&task).await;
            }
        }
        Ok(())
    }

    async fn resume(&self, task_id: Uuid) -> Result<(), EngineError> {
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EngineError::Shutdown("engine is shutting down".into()));
        }
        let handle = self.ensure_handle(task_id).await?;
        let _operation = handle.operation.lock().await;
        // An active adaptive worker owns the authoritative in-memory range
        // table. An active resume is idempotent and cannot overlap finalization.
        if handle.running.load(Ordering::SeqCst) {
            return Ok(());
        }
        let previous_task = handle.task.lock().await.clone();
        let task = {
            let mut task = handle.task.lock().await;
            match task.status {
                DownloadStatus::Pending | DownloadStatus::Queued => {
                    task.transition_to(DownloadStatus::Initializing)
                        .map_err(|error| EngineError::Internal(error.to_string()))?;
                }
                DownloadStatus::Paused => {
                    task.transition_to(DownloadStatus::Queued)
                        .and_then(|()| task.transition_to(DownloadStatus::Initializing))
                        .map_err(|error| EngineError::Internal(error.to_string()))?;
                }
                DownloadStatus::Failed => {
                    // Failed is terminal for ordinary transitions. This is an
                    // explicit user/engine retry operation, not a status edit.
                    task.status = DownloadStatus::Initializing;
                }
                DownloadStatus::Initializing => {}
                DownloadStatus::Downloading
                | DownloadStatus::Completed
                | DownloadStatus::Cancelled => return Err(EngineError::InvalidState),
            }
            task.error = None;
            task.resume.retry_count = 0;
            task.updated_at = nexus_core::Timestamp::now();
            task.clone()
        };
        if let Some(repository) = &self.repository {
            repository
                .save_resume_metadata(&task)
                .await
                .map_err(|error| EngineError::Internal(error.to_string()))?;
        }
        if let Err(error) = self.spawn_run(handle.clone()).await {
            // spawn_run fails before creating a task. Restore the pre-resume
            // snapshot so a concurrent shutdown cannot leave a stuck
            // Initializing record in the repository.
            let mut task = handle.task.lock().await;
            *task = previous_task;
            task.updated_at = nexus_core::Timestamp::now();
            if let Some(repository) = &self.repository
                && let Err(save_error) = repository.save_resume_metadata(&task).await
            {
                tracing::warn!(task_id = %task.id, "could not restore resume state: {save_error}");
            }
            return Err(error);
        }
        Ok(())
    }

    async fn set_task_rate_limit(&self, task_id: Uuid, rate_bps: u64) -> Result<(), EngineError> {
        let handle = self.ensure_handle(task_id).await?;
        if handle.queue_rate_bps.load(Ordering::SeqCst) == rate_bps {
            return Ok(());
        }
        handle.queue_limiter.set_rate(rate_bps);
        handle.queue_rate_bps.store(rate_bps, Ordering::SeqCst);
        Ok(())
    }

    async fn task_rate_limit(&self, task_id: Uuid) -> Result<u64, EngineError> {
        let handle = self.ensure_handle(task_id).await?;
        Ok(handle.queue_rate_bps.load(Ordering::SeqCst))
    }

    async fn cancel(&self, task_id: Uuid) -> Result<(), EngineError> {
        let handle = self.ensure_handle(task_id).await?;
        let _operation = handle.operation.lock().await;
        handle.control.request_cancel();
        if !handle.running.load(Ordering::SeqCst) {
            {
                let mut task = handle.task.lock().await;
                if task.status == DownloadStatus::Cancelled {
                    return Ok(());
                }
                task.transition_to(DownloadStatus::Cancelled)
                    .map_err(|error| EngineError::Internal(error.to_string()))?;
                task.updated_at = nexus_core::Timestamp::now();
            }
            self.cleanup_temp(&handle).await;
            let task = handle.task.lock().await.clone();
            if let Some(repository) = &self.repository {
                repository
                    .save_resume_metadata(&task)
                    .await
                    .map_err(|error| EngineError::Internal(error.to_string()))?;
            }
            self.emit_status(&task).await;
        }
        Ok(())
    }

    async fn shutdown(&self) -> Result<(), EngineError> {
        self.shutting_down.store(true, Ordering::SeqCst);
        let handles: Vec<Arc<TaskHandle>> = self.handles.read().await.values().cloned().collect();
        // Pause rather than cancel: active streams flush their partial file and
        // persist resumable progress before the worker closes SQLite.
        for handle in &handles {
            handle.control.request_pause();
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut errors = Vec::new();
        for handle in handles {
            // Wait for any in-flight spawn to publish its join slot before
            // taking it for shutdown. spawn_run rechecks shutting_down.
            {
                let _start = handle.run_start.lock().await;
            }
            let mut slot = handle.join.lock().await;
            if let Some(mut join) = slot.take() {
                match tokio::time::timeout_at(deadline, &mut join).await {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        tracing::warn!(error = %error, "HTTP task ended during shutdown");
                    }
                    Err(_) => {
                        tracing::warn!("HTTP task did not pause within the shutdown deadline");
                        join.abort();
                        let _ = join.await;
                    }
                }
            }
            drop(slot);
            let _operation = handle.operation.lock().await;
            let mut task = handle.task.lock().await;
            let checkpoint = matches!(
                task.status,
                DownloadStatus::Queued
                    | DownloadStatus::Initializing
                    | DownloadStatus::Downloading
                    | DownloadStatus::Paused
            );
            if matches!(
                task.status,
                DownloadStatus::Queued | DownloadStatus::Initializing | DownloadStatus::Downloading
            ) {
                if let Err(error) = task.transition_to(DownloadStatus::Paused) {
                    errors.push(error.to_string());
                } else {
                    task.updated_at = nexus_core::Timestamp::now();
                }
            }
            if checkpoint && let Err(error) = self.checkpoint_for_shutdown(&mut task).await {
                errors.push(error.to_string());
            }
            if let Some(repository) = &self.repository
                && let Err(error) = repository.save_resume_metadata(&task).await
            {
                errors.push(error.to_string());
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(EngineError::Internal(errors.join("; ")))
        }
    }
}

impl Drop for HttpEngine {
    fn drop(&mut self) {
        self.shutting_down.store(true, Ordering::SeqCst);
    }
}
