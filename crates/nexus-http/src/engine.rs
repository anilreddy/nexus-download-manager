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

use crate::client::{HttpError, Probe, build_client, probe as probe_url};
use crate::limiter::SharedLimiter;
use crate::range::{parse_content_length, parse_content_range, validate_content_range};
use crate::url::{redacted_url, validate_url};
use async_trait::async_trait;
use nexus_core::{
    DownloadEngine, DownloadProtocol, DownloadStatus, DownloadTask, DownloadsConfig, EngineError,
    EngineEvent, EngineEventKind, EventBus, RetryPolicy, Segment, SpeedTracker, segment_boundaries,
};
use nexus_platform::{
    atomic_finalize, safe_join, sanitize_filename, temp_path_for, unique_final_path,
};
use nexus_storage::DownloadRepository;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::fs::OpenOptions;
use tokio::io::{AsyncSeekExt, AsyncWriteExt, SeekFrom};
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
    per_download_speed_limit_bps: AtomicU64,
    max_retries: AtomicU32,
    retry_base_delay_ms: AtomicU64,
}

impl DynamicLimits {
    fn from_config(config: &HttpEngineConfig) -> Self {
        Self {
            max_segments_per_download: AtomicU32::new(config.max_segments_per_download),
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
    tracker: Mutex<SpeedTracker>,
    last_progress_emit: Mutex<Instant>,
    per_download_limiter: Arc<SharedLimiter>,
    queue_limiter: Arc<SharedLimiter>,
    queue_rate_bps: AtomicU64,
}

enum RunOutcome {
    Completed,
    Paused,
    Cancelled,
    Failed(HttpError),
}

/// A production HTTP/HTTPS download engine implementing
/// `nexus_core::DownloadEngine`.
pub struct HttpEngine {
    this: std::sync::Weak<HttpEngine>,
    config: HttpEngineConfig,
    client: reqwest::Client,
    repository: Option<Arc<DownloadRepository>>,
    events: EventBus,
    semaphore: Arc<Semaphore>,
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
        let dynamic = Arc::new(DynamicLimits::from_config(&config));
        Ok(Arc::new_cyclic(|weak| Self {
            this: weak.clone(),
            config,
            client,
            repository,
            events,
            semaphore,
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
            u32::from(config.max_segments_per_download),
            Ordering::SeqCst,
        );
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
            let temp = temp_path_for(&task.destination, &task.filename, &task.id.to_string());
            let on_disk = tokio::fs::metadata(&temp).await.ok().map(|meta| meta.len());
            match on_disk {
                Some(len) => {
                    let mut keep_temp = true;
                    if task.total_size != 0 && len > task.total_size {
                        let _ = tokio::fs::remove_file(&temp).await;
                        task.downloaded_bytes = 0;
                        task.resume.segments.clear();
                        task.resume.temp_path = None;
                        keep_temp = false;
                    } else if task.resume.segments.is_empty() {
                        task.downloaded_bytes = len;
                    } else {
                        task.downloaded_bytes = task.resume.total_segment_bytes().min(len);
                    }
                    task.resume.temp_path = keep_temp.then(|| temp.to_string_lossy().into_owned());
                }
                None => {
                    if task.downloaded_bytes > 0 {
                        task.downloaded_bytes = 0;
                        task.resume.segments.clear();
                        task.resume.temp_path = None;
                    }
                }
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
                    tracker: Mutex::new(SpeedTracker::default()),
                    last_progress_emit: Mutex::new(Instant::now()),
                    per_download_limiter: Arc::new(SharedLimiter::new(
                        self.dynamic
                            .per_download_speed_limit_bps
                            .load(Ordering::SeqCst),
                    )),
                    queue_limiter: Arc::new(SharedLimiter::unlimited()),
                    queue_rate_bps: AtomicU64::new(0),
                })
            })
            .clone()
    }

    async fn spawn_run(&self, handle: Arc<TaskHandle>) {
        if self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        if handle.running.swap(true, Ordering::SeqCst) {
            return;
        }
        handle.control.reset();
        let Some(engine) = self.this.upgrade() else {
            handle.running.store(false, Ordering::SeqCst);
            return;
        };
        let run_handle = handle.clone();
        let join = tokio::spawn(async move {
            engine.run_task(run_handle).await;
        });
        *handle.join.lock().await = Some(join);
    }

    async fn run_task(&self, handle: Arc<TaskHandle>) {
        // Acquire a global concurrency slot; queued tasks wait here.
        let permit = match self.semaphore.clone().acquire_owned().await {
            Ok(permit) => permit,
            Err(_) => {
                handle.running.store(false, Ordering::SeqCst);
                return;
            }
        };
        let outcome = self.run_with_retries(&handle).await;
        drop(permit);
        handle.running.store(false, Ordering::SeqCst);
        let mut task = handle.task.lock().await;
        match outcome {
            RunOutcome::Completed => {
                let _ = task.transition_to(DownloadStatus::Completed);
                self.emit(&task, EngineEventKind::Completed).await;
            }
            RunOutcome::Paused => {
                task.status = DownloadStatus::Paused;
                task.updated_at = nexus_core::Timestamp::now();
                self.emit_status(&task).await;
            }
            RunOutcome::Cancelled => {
                task.status = DownloadStatus::Cancelled;
                task.updated_at = nexus_core::Timestamp::now();
                self.emit_status(&task).await;
            }
            RunOutcome::Failed(error) => {
                let task_error = error.to_task_error();
                task.fail(task_error.clone());
                self.emit(&task, EngineEventKind::Error { error: task_error })
                    .await;
            }
        }
        self.speeds.write().await.remove(&task.id);
        if let Some(repository) = &self.repository {
            let _ = repository.save_resume_metadata(&task).await;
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
                    tokio::time::sleep(delay).await;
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
        let (url, destination, task_id) = {
            let task = handle.task.lock().await;
            (task.source_uri.clone(), task.destination.clone(), task.id)
        };
        self.set_status(handle, DownloadStatus::Initializing).await;
        let probe = probe_url(&self.client, &url).await?;
        // Revalidate against saved validators: a changed resource restarts.
        {
            let mut task = handle.task.lock().await;
            let saved = nexus_core::ResumeMetadata {
                etag: probe.etag.clone(),
                last_modified: probe.last_modified.clone(),
                ..Default::default()
            };
            if task.downloaded_bytes > 0 && !task.resume.matches(&saved) {
                tracing::info!(task_id = %task_id, "remote resource changed; restarting download");
                task.downloaded_bytes = 0;
                task.resume.segments.clear();
                task.resume.etag = None;
                task.resume.last_modified = None;
            }
            if let Some(total) = probe.total_size {
                task.total_size = total;
            }
            task.resume.etag = probe.etag.clone();
            task.resume.last_modified = probe.last_modified.clone();
            task.resume.accept_ranges = probe.accept_ranges;
            task.resume.content_md5 = probe.content_md5.clone();
            if task.filename == "download"
                && let Some(name) = probe.filename.clone()
            {
                task.filename = name;
            }
            let temp = temp_path_for(&destination, &task.filename, &task_id.to_string());
            task.resume.temp_path = Some(temp.to_string_lossy().into_owned());
            if let Some(repository) = &self.repository {
                let _ = repository.save_resume_metadata(&task).await;
            }
        }
        self.set_status(handle, DownloadStatus::Downloading).await;
        let segmented = probe.accept_ranges
            && probe
                .total_size
                .is_some_and(|total| total >= self.config.min_segment_size_bytes.saturating_mul(2))
            && self.config.max_segments_per_download > 1;
        let outcome = if segmented {
            self.run_segmented(handle, &probe).await?
        } else {
            self.run_single(handle, &probe).await?
        };
        if matches!(outcome, RunOutcome::Completed) {
            self.finalize(handle).await?;
        }
        Ok(outcome)
    }

    async fn finalize(&self, handle: &Arc<TaskHandle>) -> Result<(), HttpError> {
        self.set_status(handle, DownloadStatus::Initializing).await;
        let (temp, final_path, total, downloaded) = {
            let task = handle.task.lock().await;
            let temp = temp_path_for(&task.destination, &task.filename, &task.id.to_string());
            let joined = safe_join(&task.destination, &task.filename)
                .unwrap_or_else(|| task.destination.join(sanitize_filename(&task.filename)));
            let final_path = unique_final_path(&joined);
            (temp, final_path, task.total_size, task.downloaded_bytes)
        };
        if total != 0 && downloaded != total {
            return Err(HttpError::SizeMismatch {
                downloaded,
                expected: total,
            });
        }
        // Open for writing, not reading: on Windows `sync_all` maps to
        // `FlushFileBuffers`, which requires a handle with GENERIC_WRITE
        // access. A read-only handle fails here with "Access is denied"
        // (os error 5) even though the same call succeeds on Linux/macOS,
        // where fsync works on a read-only descriptor.
        let file = OpenOptions::new()
            .write(true)
            .open(&temp)
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        file.sync_all()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        drop(file);
        atomic_finalize(&temp, &final_path).map_err(|error| HttpError::Io(error.to_string()))?;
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
        let (url, temp, resume_from, total) = {
            let task = handle.task.lock().await;
            let temp = temp_path_for(&task.destination, &task.filename, &task.id.to_string());
            let resume_from = if probe.accept_ranges {
                task.downloaded_bytes
            } else {
                0
            };
            (task.source_uri.clone(), temp, resume_from, task.total_size)
        };
        // Validate the partial file before resuming into it.
        let existing = tokio::fs::metadata(&temp).await.ok().map(|meta| meta.len());
        let downloaded = match existing {
            Some(len) if len == resume_from => resume_from,
            Some(len) if len < resume_from => len,
            Some(_) => 0,
            None => 0,
        };
        if downloaded == 0 {
            // A missing, oversized, or otherwise inconsistent partial file is
            // never appended to. Remove it even when saved progress was zero;
            // otherwise a short replacement download could retain stale bytes.
            let _ = tokio::fs::remove_file(&temp).await;
        }
        let mut request = self.client.get(url.clone());
        if downloaded > 0 {
            request = request.header("Range", format!("bytes={downloaded}-"));
        }
        if let Ok(parsed) = validate_url(&url)
            && let Some(password) = parsed.password()
        {
            request = request.basic_auth(parsed.username(), Some(password));
        }
        let mut response = request
            .send()
            .await
            .map_err(|error| HttpError::Network(error.to_string()))?;
        let status = response.status();
        if status.as_u16() == 416 {
            let _ = tokio::fs::remove_file(&temp).await;
            return Box::pin(self.run_single_fresh(handle, probe)).await;
        }
        if status.is_client_error() || status.is_server_error() {
            return Err(HttpError::HttpStatus {
                status: status.as_u16(),
                url: redacted_url(
                    &validate_url(&url).unwrap_or_else(|_| Url::parse("http://invalid/").unwrap()),
                ),
            });
        }
        if downloaded > 0 {
            if status.as_u16() != 206 {
                // Server ignored the range: restart from the beginning.
                let _ = tokio::fs::remove_file(&temp).await;
                return Box::pin(self.run_single_fresh(handle, probe)).await;
            }
            if let Some(header) = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
            {
                let range = parse_content_range(header)?;
                validate_content_range(range, downloaded, total.saturating_sub(1), Some(total))?;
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
            validate_content_range(range, 0, range.end, range.total)?;
            if range.start != 0 {
                return Err(HttpError::InvalidContentRange(format!(
                    "206 response starts at {} for an un-ranged request",
                    range.start
                )));
            }
        }
        let total = parse_content_length(
            response
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok()),
        )
        .map(|length| length + downloaded)
        .or(Some(total))
        .unwrap_or(total);
        {
            let mut task = handle.task.lock().await;
            task.total_size = total;
            task.downloaded_bytes = downloaded;
        }
        self.stream_into_file(handle, &mut response, &temp, downloaded, total)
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
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(temp)
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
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
                self.cleanup_temp(handle).await;
                return Ok(RunOutcome::Cancelled);
            }
            if handle.control.pause.load(Ordering::SeqCst) {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                self.persist_progress(handle, downloaded, total).await;
                return Ok(RunOutcome::Paused);
            }
            let chunk = response
                .chunk()
                .await
                .map_err(|error| HttpError::Network(error.to_string()))?;
            let Some(chunk) = chunk else { break };
            if chunk.is_empty() {
                continue;
            }
            self.acquire_chunk_limits(handle, chunk.len() as u64).await;
            file.write_all(&chunk)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            downloaded = downloaded.saturating_add(chunk.len() as u64);
            tracker.record(chunk.len() as u64);
            since_flush += chunk.len() as u64;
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
                self.persist_progress(handle, downloaded, total).await;
                last_persist = Instant::now();
            }
        }
        file.sync_all()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        drop(file);
        self.persist_progress(handle, downloaded, total).await;
        self.emit_progress(handle, downloaded, total, &tracker)
            .await;
        if total != 0 && downloaded < total {
            return Err(HttpError::SizeMismatch {
                downloaded,
                expected: total,
            });
        }
        if total != 0 && downloaded > total {
            return Err(HttpError::SizeMismatch {
                downloaded,
                expected: total,
            });
        }
        Ok(RunOutcome::Completed)
    }

    async fn run_segmented(
        &self,
        handle: &Arc<TaskHandle>,
        probe: &Probe,
    ) -> Result<RunOutcome, HttpError> {
        let total = probe.total_size.ok_or(HttpError::RangeNotSupported)?;
        let (url, temp) = {
            let mut task = handle.task.lock().await;
            if task.resume.segments.is_empty()
                || task.resume.segments.iter().map(Segment::len).sum::<u64>() != total
            {
                task.resume.segments = segment_boundaries(
                    total,
                    self.dynamic
                        .max_segments_per_download
                        .load(Ordering::SeqCst),
                    self.config.min_segment_size_bytes,
                );
            }
            let temp = temp_path_for(&task.destination, &task.filename, &task.id.to_string());
            (task.source_uri.clone(), temp)
        };
        // Preallocate the temp file so segment writers can seek freely.
        {
            let file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&temp)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            file.set_len(total)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            file.sync_all()
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            drop(file);
        }
        let segments: Vec<Segment> = handle.task.lock().await.resume.segments.clone();
        if segments.is_empty() {
            return self.run_single(handle, probe).await;
        }
        let downloaded_total = Arc::new(AtomicU64::new(
            segments
                .iter()
                .map(|segment| segment.downloaded_bytes)
                .sum(),
        ));
        let segment_semaphore = Arc::new(Semaphore::new(
            usize::try_from(self.config.max_segments_per_download)
                .unwrap_or(4)
                .max(1),
        ));
        // JoinSet aborts outstanding segment writers if this parent task is
        // cancelled during shutdown or another segment fails.
        let mut joins = tokio::task::JoinSet::new();
        for segment in segments {
            if segment.is_complete() {
                continue;
            }
            let permit = segment_semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| HttpError::Cancelled)?;
            let engine = self.clone_for_segment();
            let handle = handle.clone();
            let url = url.clone();
            let temp = temp.clone();
            let downloaded_total = downloaded_total.clone();
            joins.spawn(async move {
                let result = engine
                    .download_segment(&handle, &url, &temp, segment, total, &downloaded_total)
                    .await;
                drop(permit);
                result
            });
        }
        let mut outcome = RunOutcome::Completed;
        while let Some(join) = joins.join_next().await {
            match join {
                Ok(Ok(segment_outcome)) => {
                    if matches!(segment_outcome, RunOutcome::Paused) {
                        outcome = RunOutcome::Paused;
                    } else if matches!(segment_outcome, RunOutcome::Cancelled) {
                        outcome = RunOutcome::Cancelled;
                    }
                }
                Ok(Err(error)) => return Err(error),
                Err(error) => {
                    return Err(HttpError::Network(format!("segment task failed: {error}")));
                }
            }
        }
        if matches!(outcome, RunOutcome::Completed) {
            let downloaded = downloaded_total.load(Ordering::SeqCst);
            self.persist_progress(handle, downloaded, total).await;
            if downloaded != total {
                return Err(HttpError::SizeMismatch {
                    downloaded,
                    expected: total,
                });
            }
        }
        Ok(outcome)
    }

    fn clone_for_segment(&self) -> Arc<Self> {
        self.this
            .upgrade()
            .expect("HttpEngine is always constructed inside an Arc")
    }

    async fn download_segment(
        &self,
        handle: &Arc<TaskHandle>,
        url: &str,
        temp: &Path,
        mut segment: Segment,
        total: u64,
        downloaded_total: &Arc<AtomicU64>,
    ) -> Result<RunOutcome, HttpError> {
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
            match self
                .download_segment_once(handle, url, temp, segment, total, downloaded_total)
                .await
            {
                Ok(outcome) => return Ok(outcome),
                Err(error) => {
                    if handle.control.cancel.load(Ordering::SeqCst) {
                        return Ok(RunOutcome::Cancelled);
                    }
                    if handle.control.pause.load(Ordering::SeqCst) {
                        return Ok(RunOutcome::Paused);
                    }
                    if !error.is_retryable() || policy.delay_before(attempt).is_none() {
                        return Err(error);
                    }
                    let delay = policy.delay_before(attempt).unwrap_or_default();
                    attempt += 1;
                    tokio::time::sleep(delay).await;
                    segment.downloaded_bytes = {
                        let task = handle.task.lock().await;
                        task.resume
                            .segments
                            .iter()
                            .find(|candidate| candidate.index == segment.index)
                            .map(|candidate| candidate.downloaded_bytes)
                            .unwrap_or(segment.downloaded_bytes)
                    };
                }
            }
        }
    }

    async fn download_segment_once(
        &self,
        handle: &Arc<TaskHandle>,
        url: &str,
        temp: &Path,
        segment: Segment,
        total: u64,
        downloaded_total: &Arc<AtomicU64>,
    ) -> Result<RunOutcome, HttpError> {
        let start = segment.next_offset();
        let mut response = self
            .client
            .get(url)
            .header("Range", format!("bytes={start}-{}", segment.end))
            .send()
            .await
            .map_err(|error| HttpError::Network(error.to_string()))?;
        if response.status().as_u16() != 206 {
            return Err(HttpError::RangeNotSupported);
        }
        if let Some(header) = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
        {
            let range = parse_content_range(header)?;
            validate_content_range(range, start, segment.end, Some(total))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(temp)
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        file.seek(SeekFrom::Start(start))
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        let mut downloaded = segment.downloaded_bytes;
        loop {
            if handle.control.cancel.load(Ordering::SeqCst) {
                return Ok(RunOutcome::Cancelled);
            }
            if handle.control.pause.load(Ordering::SeqCst) {
                file.sync_all()
                    .await
                    .map_err(|error| HttpError::Io(error.to_string()))?;
                self.record_segment(handle, segment.index, downloaded).await;
                return Ok(RunOutcome::Paused);
            }
            let chunk = response
                .chunk()
                .await
                .map_err(|error| HttpError::Network(error.to_string()))?;
            let Some(chunk) = chunk else { break };
            if chunk.is_empty() {
                continue;
            }
            self.acquire_chunk_limits(handle, chunk.len() as u64).await;
            file.write_all(&chunk)
                .await
                .map_err(|error| HttpError::Io(error.to_string()))?;
            downloaded = downloaded.saturating_add(chunk.len() as u64);
            downloaded_total.fetch_add(chunk.len() as u64, Ordering::SeqCst);
            self.record_segment(handle, segment.index, downloaded).await;
        }
        file.sync_all()
            .await
            .map_err(|error| HttpError::Io(error.to_string()))?;
        Ok(RunOutcome::Completed)
    }

    async fn record_segment(&self, handle: &Arc<TaskHandle>, index: u32, downloaded: u64) {
        let mut task = handle.task.lock().await;
        let mut delta: u64 = 0;
        if let Some(segment) = task
            .resume
            .segments
            .iter_mut()
            .find(|candidate| candidate.index == index)
        {
            delta = downloaded.saturating_sub(segment.downloaded_bytes);
            segment.downloaded_bytes = downloaded;
        }
        task.downloaded_bytes = task.resume.total_segment_bytes();
        task.updated_at = nexus_core::Timestamp::now();
        let total = task.total_size;
        let downloaded_total = task.downloaded_bytes;
        let segment_complete = task
            .resume
            .segments
            .iter()
            .find(|candidate| candidate.index == index)
            .is_some_and(Segment::is_complete);
        drop(task);
        if delta > 0 {
            handle.tracker.lock().await.record(delta);
        }
        let mut last_emit = handle.last_progress_emit.lock().await;
        if segment_complete || last_emit.elapsed() >= PROGRESS_INTERVAL {
            *last_emit = Instant::now();
            drop(last_emit);
            let tracker = handle.tracker.lock().await;
            self.emit_progress(handle, downloaded_total, total, &tracker)
                .await;
        }
    }

    async fn persist_progress(&self, handle: &Arc<TaskHandle>, downloaded: u64, total: u64) {
        let mut task = handle.task.lock().await;
        task.downloaded_bytes = downloaded;
        task.total_size = total;
        task.updated_at = nexus_core::Timestamp::now();
        if let Some(repository) = &self.repository {
            let _ = repository.save_resume_metadata(&task).await;
        }
    }

    async fn cleanup_temp(&self, handle: &Arc<TaskHandle>) {
        if !self.config.delete_temp_on_cancel {
            return;
        }
        let temp = {
            let task = handle.task.lock().await;
            temp_path_for(&task.destination, &task.filename, &task.id.to_string())
        };
        let _ = tokio::fs::remove_file(temp).await;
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
        let _ = self.events.try_emit(EngineEvent::new(task.id, kind));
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

    async fn set_status(&self, handle: &Arc<TaskHandle>, status: DownloadStatus) {
        let mut task = handle.task.lock().await;
        // Initializing/Downloading transitions are always legal from the
        // states the engine drives; ignore a redundant transition error
        // when the task is already in the target state.
        if task.status != status {
            let _ = task.transition_to(status);
        }
        task.updated_at = nexus_core::Timestamp::now();
        let status = task.status;
        drop(task);
        let task = handle.task.lock().await;
        self.emit(&task, EngineEventKind::StatusChanged { status })
            .await;
    }
    async fn checkpoint_for_shutdown(&self, task: &mut DownloadTask) -> Result<(), EngineError> {
        let temp = temp_path_for(&task.destination, &task.filename, &task.id.to_string());
        match tokio::fs::metadata(&temp).await {
            Ok(metadata) => {
                // A write handle is required by FlushFileBuffers on Windows.
                let file = OpenOptions::new()
                    .write(true)
                    .open(&temp)
                    .await
                    .map_err(|error| EngineError::Internal(error.to_string()))?;
                file.sync_all()
                    .await
                    .map_err(|error| EngineError::Internal(error.to_string()))?;
                drop(file);
                let len = metadata.len();
                if task.total_size != 0 && len > task.total_size {
                    let _ = tokio::fs::remove_file(&temp).await;
                    task.downloaded_bytes = 0;
                    task.resume.segments.clear();
                    task.resume.temp_path = None;
                } else {
                    task.downloaded_bytes = if task.resume.segments.is_empty() {
                        len
                    } else {
                        task.resume.total_segment_bytes().min(len)
                    };
                    task.resume.temp_path = Some(temp.to_string_lossy().into_owned());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if task.downloaded_bytes > 0 || !task.resume.segments.is_empty() {
                    task.downloaded_bytes = 0;
                    task.resume.segments.clear();
                }
                task.resume.temp_path = None;
            }
            Err(error) => return Err(EngineError::Internal(error.to_string())),
        }
        task.updated_at = nexus_core::Timestamp::now();
        Ok(())
    }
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
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EngineError::Shutdown("engine is shutting down".into()));
        }
        if let Some(repository) = &self.repository {
            repository
                .insert_task(&task)
                .await
                .map_err(|error| EngineError::Internal(error.to_string()))?;
        }
        let should_start = !matches!(task.status, DownloadStatus::Paused | DownloadStatus::Queued);
        let handle = self.handle_for(task).await;
        if should_start {
            self.spawn_run(handle).await;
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
        handle.control.request_pause();
        if !handle.running.load(Ordering::SeqCst) {
            let paused_task = {
                let mut task = handle.task.lock().await;
                if matches!(
                    task.status,
                    DownloadStatus::Queued
                        | DownloadStatus::Initializing
                        | DownloadStatus::Downloading
                ) {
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
        let handle = self.ensure_handle(task_id).await?;
        {
            let mut task = handle.task.lock().await;
            if matches!(
                task.status,
                DownloadStatus::Completed | DownloadStatus::Cancelled
            ) {
                return Err(EngineError::InvalidState);
            }
            // Recovery from Failed/Paused and scheduler-selected queued work
            // becomes active immediately. Active resumes remain idempotent so
            // the next scheduler tick cannot start or regress a running task.
            task.status = match task.status {
                DownloadStatus::Pending
                | DownloadStatus::Queued
                | DownloadStatus::Paused
                | DownloadStatus::Failed => DownloadStatus::Initializing,
                other => other,
            };
            task.error = None;
            task.resume.retry_count = 0;
            task.updated_at = nexus_core::Timestamp::now();
        }
        if let Some(repository) = &self.repository {
            let task = handle.task.lock().await;
            let _ = repository.save_resume_metadata(&task).await;
        }
        self.spawn_run(handle).await;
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
        handle.control.request_cancel();
        if !handle.running.load(Ordering::SeqCst) {
            let mut task = handle.task.lock().await;
            task.status = DownloadStatus::Cancelled;
            task.updated_at = nexus_core::Timestamp::now();
            drop(task);
            self.cleanup_temp(&handle).await;
            if let Some(repository) = &self.repository {
                let task = handle.task.lock().await;
                let _ = repository.save_resume_metadata(&task).await;
            }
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
                task.status = DownloadStatus::Paused;
                task.updated_at = nexus_core::Timestamp::now();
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
