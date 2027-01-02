//! Asynchronous BloodFlow adapter for the maintained `librqbit` engine.
//!
//! The adapter owns BloodFlow task identity, SQLite snapshots, bounded events,
//! and lifecycle operations. `librqbit` owns tracker/DHT discovery, peer wire
//! protocol, piece verification/scheduling, and upload traffic.

use crate::source::{
    SourceError, TorrentSource, parse_metainfo_with_policy, parse_source_with_policy,
    read_source_bytes_with_policy,
};
use crate::storage::NexusStorageFactory;
use async_trait::async_trait;
use librqbit::dht::DhtPersistenceConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ListenerOptions,
    ManagedTorrent, Session, SessionOptions, SessionPersistenceConfig, api::TorrentIdOrHash,
    limits::LimitsConfig, storage::StorageFactoryExt as _,
};
use nexus_core::{
    DownloadEngine, DownloadProtocol, DownloadStatus, DownloadTask, DownloadsConfig, EngineError,
    EngineEvent, EngineEventKind, EventBus, InfoHash, TorrentConfig, TorrentMetadata,
    TorrentStatistics,
};
use nexus_http::HttpClient;
use nexus_storage::DownloadRepository;
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use thiserror::Error;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    sync::{Mutex, RwLock},
};
use uuid::Uuid;

const MONITOR_INTERVAL: Duration = Duration::from_millis(500);
const PERSIST_INTERVAL: Duration = Duration::from_secs(5);
const MAX_SESSION_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAGNET_RESOLUTION_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Error)]
pub enum TorrentEngineError {
    #[error("could not start the BitTorrent engine: {0}")]
    Start(String),
    #[error(transparent)]
    Source(#[from] SourceError),
}

/// A running BitTorrent engine. Cloning this value is not required; the
/// application shares one `Arc<TorrentEngine>`.
pub struct TorrentEngine {
    this: Weak<TorrentEngine>,
    session: Arc<Session>,
    storage: NexusStorageFactory,
    config: RwLock<TorrentConfig>,
    repository: Option<Arc<DownloadRepository>>,
    events: EventBus,
    client: HttpClient,
    handles: RwLock<HashMap<Uuid, Arc<ManagedTorrent>>>,
    add_lock: Mutex<()>,
    tasks: RwLock<HashMap<Uuid, DownloadTask>>,
    speeds: RwLock<HashMap<Uuid, u64>>,
    last_persist: RwLock<HashMap<Uuid, Instant>>,
    rate_limits: RwLock<HashMap<Uuid, u64>>,
    shutting_down: AtomicBool,
}

impl TorrentEngine {
    pub async fn new(
        config: TorrentConfig,
        output_directory: PathBuf,
        persistence_directory: Option<PathBuf>,
        repository: Option<Arc<DownloadRepository>>,
        events: EventBus,
    ) -> Result<Arc<Self>, TorrentEngineError> {
        Self::new_inner(
            config,
            output_directory,
            persistence_directory,
            repository,
            events,
            false,
        )
        .await
    }

    async fn new_inner(
        config: TorrentConfig,
        output_directory: PathBuf,
        persistence_directory: Option<PathBuf>,
        repository: Option<Arc<DownloadRepository>>,
        events: EventBus,
        offline: bool,
    ) -> Result<Arc<Self>, TorrentEngineError> {
        config
            .validate()
            .map_err(|error| TorrentEngineError::Start(error.to_string()))?;
        let client = nexus_http::build_client(&DownloadsConfig {
            connect_timeout_secs: 30,
            request_timeout_secs: 30,
            ..DownloadsConfig::default()
        })
        .map_err(|error| TorrentEngineError::Start(error.to_string()))?;
        let storage = NexusStorageFactory::new(output_directory.clone());
        if let Some(directory) = persistence_directory.as_ref() {
            let tasks = if let Some(repository) = repository.as_ref() {
                repository.list_tasks().await.map_err(|error| {
                    TorrentEngineError::Start(format!(
                        "could not reconcile persisted torrent tasks: {error}"
                    ))
                })?
            } else {
                Vec::new()
            };
            let allowed_destinations = tasks
                .iter()
                .filter(|task| task.protocol == DownloadProtocol::BitTorrent)
                .map(|task| task.destination.clone())
                .collect::<Vec<_>>();
            let mut terminal_info_hashes = HashSet::new();
            for task in tasks.iter().filter(|task| {
                task.protocol == DownloadProtocol::BitTorrent && task.status.is_terminal()
            }) {
                if let Some(info_hash) =
                    saved_task_info_hash(task, repository.as_ref(), &client).await
                {
                    terminal_info_hashes.insert(info_hash);
                } else {
                    tracing::warn!(task_id = %task.id, "could not determine terminal torrent info hash; leaving its session entry paused");
                }
            }
            prepare_session_persistence(
                directory,
                &storage,
                &output_directory,
                &allowed_destinations,
                &terminal_info_hashes,
            )
            .await?;
        }
        let dht = if config.enable_dht && !offline {
            Some(DhtSessionConfig {
                persistence: persistence_directory
                    .as_ref()
                    .map(|directory| DhtPersistenceConfig {
                        dump_interval: None,
                        config_filename: Some(directory.join("dht.json")),
                    }),
                ..Default::default()
            })
        } else {
            None
        };
        // Incoming TCP peers are required for uploading/seeding in the normal
        // engine. Test/offline sessions bind only to IPv4 loopback and never
        // expose a listener to the local network.
        let listen = if offline {
            Some(ListenerOptions {
                listen_addr: ([127, 0, 0, 1], 0).into(),
                ipv4_only: true,
                ..Default::default()
            })
        } else {
            Some(ListenerOptions::default())
        };
        let fastresume = persistence_directory.is_some() && !offline;
        let persistence = if offline {
            None
        } else {
            persistence_directory.map(|directory| SessionPersistenceConfig::Json {
                folder: Some(directory),
            })
        };
        let session_options = SessionOptions {
            dht,
            disable_trackers: !config.enable_trackers || offline,
            disable_local_service_discovery: !config.enable_dht || offline,
            listen,
            fastresume,
            persistence,
            default_storage_factory: Some(storage.clone().boxed()),
            concurrent_init_limit: Some(config.disk_io_concurrency as usize),
            peer_limit: Some(config.max_peer_connections as usize),
            ratelimits: limits_config(&config)?,
            client_name_and_version: Some("BloodFlow/0.1".to_owned()),
            ipv4_only: offline,
            ..Default::default()
        };
        let session = Session::new_with_opts(output_directory, session_options)
            .await
            .map_err(|error| TorrentEngineError::Start(error.to_string()))?;
        Ok(Arc::new_cyclic(|weak| Self {
            this: weak.clone(),
            session,
            storage,
            config: RwLock::new(config),
            repository,
            events,
            client,
            handles: RwLock::new(HashMap::new()),
            add_lock: Mutex::new(()),
            tasks: RwLock::new(HashMap::new()),
            speeds: RwLock::new(HashMap::new()),
            last_persist: RwLock::new(HashMap::new()),
            rate_limits: RwLock::new(HashMap::new()),
            shutting_down: AtomicBool::new(false),
        }))
    }

    /// Construct an offline session for deterministic parser/storage tests and
    /// controlled local peers. No public swarm is contacted by this constructor.
    pub async fn new_offline(
        config: TorrentConfig,
        output_directory: PathBuf,
        repository: Option<Arc<DownloadRepository>>,
        events: EventBus,
    ) -> Result<Arc<Self>, TorrentEngineError> {
        let mut offline = config.clone();
        offline.enable_dht = false;
        offline.enable_trackers = false;
        Self::new_inner(offline, output_directory, None, repository, events, true).await
    }

    pub async fn speeds(&self) -> HashMap<Uuid, u64> {
        self.speeds.read().await.clone()
    }

    /// Apply validated limits to the session and every existing torrent. The
    /// session limiter remains the global cap; each torrent combines that cap
    /// with its queue-assigned rate.
    pub async fn apply_settings(&self, config: TorrentConfig) -> Result<(), EngineError> {
        config
            .validate()
            .map_err(|error| EngineError::Internal(error.to_string()))?;
        let limits =
            limits_config(&config).map_err(|error| EngineError::Internal(error.to_string()))?;
        *self.config.write().await = config.clone();
        self.session.ratelimits.set_upload_bps(limits.upload_bps);
        self.session
            .ratelimits
            .set_download_bps(limits.download_bps);
        let handles = self.handles.read().await.clone();
        let queue_rates = self.rate_limits.read().await.clone();
        for (task_id, handle) in handles {
            let queue_rate = queue_rates.get(&task_id).copied().unwrap_or(0);
            let limits = transfer_limits(&config, queue_rate)
                .map_err(|error| EngineError::Internal(error.to_string()))?;
            handle.set_rate_limits(limits);
        }
        Ok(())
    }

    pub async fn statistics(&self) -> HashMap<Uuid, TorrentStatistics> {
        let handles = self.handles.read().await.clone();
        let mut result = HashMap::new();
        for (task_id, handle) in handles {
            if let Ok(statistics) = statistics_for(&handle) {
                result.insert(task_id, statistics);
            }
        }
        result
    }

    /// Restore BloodFlow task records to handles already restored by the session,
    /// adding missing nonterminal torrents in a paused state. Active records
    /// are never started automatically during recovery. Missing terminal
    /// records remain saved without creating a new upstream torrent. Saved
    /// metainfo takes precedence over fetching the original source again.
    pub async fn recover(
        &self,
        tasks: Vec<DownloadTask>,
    ) -> Result<Vec<DownloadTask>, EngineError> {
        let mut recovered = Vec::with_capacity(tasks.len());
        for mut task in tasks {
            if task.protocol != DownloadProtocol::BitTorrent
                || task.status == DownloadStatus::Cancelled
            {
                continue;
            }
            let source = parse_source_with_policy(&task.source_uri, task.resume.strict_network)
                .map_err(engine_error)?;
            let source_info_hash = match &source {
                TorrentSource::Magnet(magnet) => Some(magnet.info_hash),
                _ => None,
            };
            let stored = match &self.repository {
                Some(repository) => repository
                    .load_torrent_metadata(task.id)
                    .await
                    .map_err(engine_error)?,
                None => None,
            };
            if let Some(stored) = &stored {
                if source_info_hash.is_some_and(|hash| hash != stored.metadata.info_hash) {
                    return Err(EngineError::Internal(
                        "saved torrent metadata does not match the task source".to_owned(),
                    ));
                }
                if let Some(bytes) = &stored.metainfo {
                    let parsed = parse_metainfo_with_policy(bytes, task.resume.strict_network)
                        .map_err(engine_error)?;
                    if parsed.info_hash != stored.metadata.info_hash {
                        return Err(EngineError::Internal(
                            "saved metainfo does not match the torrent metadata".to_owned(),
                        ));
                    }
                }
            }
            let terminal = matches!(
                task.status,
                DownloadStatus::Completed | DownloadStatus::Failed | DownloadStatus::Cancelled
            );
            let info_hash = if let Some(stored) = &stored {
                stored.metadata.info_hash
            } else if let Some(hash) = source_info_hash {
                hash
            } else {
                let bytes = match read_source_bytes_with_policy(
                    &source,
                    &self.client,
                    task.resume.strict_network,
                )
                .await
                {
                    Ok(Some(bytes)) => bytes,
                    Ok(None) => {
                        return Err(EngineError::Internal("missing metainfo".to_owned()));
                    }
                    Err(error) if terminal => {
                        // A failed/completed record is still useful metadata
                        // even when its original source is no longer available.
                        tracing::warn!(task_id = %task.id, %error, "retaining terminal torrent without source");
                        recovered.push(task);
                        continue;
                    }
                    Err(error) => return Err(engine_error(error)),
                };
                parse_metainfo_with_policy(&bytes, task.resume.strict_network)
                    .map_err(engine_error)?
                    .info_hash
            };
            let existing = self.session_handle(info_hash);
            if let Some(handle) = existing {
                if stored.is_none()
                    && let Some(repository) = &self.repository
                {
                    let bytes = handle
                        .with_metadata(|metadata| metadata.torrent_bytes.clone().to_vec())
                        .map_err(engine_error)?;
                    let parsed = parse_metainfo_with_policy(&bytes, task.resume.strict_network)
                        .map_err(engine_error)?;
                    if parsed.info_hash != info_hash {
                        return Err(EngineError::Internal(
                            "restored handle has unexpected torrent metadata".to_owned(),
                        ));
                    }
                    repository
                        .save_torrent_metadata(task.id, &parsed.metadata, Some(&bytes))
                        .await
                        .map_err(engine_error)?;
                }
                if !terminal && !handle.is_paused() {
                    self.session.pause(&handle).await.map_err(engine_error)?;
                }
                if !terminal {
                    let recovered = status_after_recovery(task.status);
                    if recovered != task.status {
                        // Interrupted transfers become paused, while pending
                        // and rule-queued records remain scheduler-eligible.
                        task.status = recovered;
                        task.updated_at = nexus_core::Timestamp::now();
                    }
                }
                self.handles.write().await.insert(task.id, handle);
                self.tasks.write().await.insert(task.id, task.clone());
                self.persist_task(&task).await?;
                self.spawn_monitor(task.id);
                recovered.push(task);
            } else {
                if terminal {
                    recovered.push(task);
                    continue;
                }
                task.status = status_after_recovery(task.status);
                task.updated_at = nexus_core::Timestamp::now();
                let metainfo = stored.and_then(|stored| stored.metainfo);
                self.add_task_with_metainfo(task.clone(), true, true, false, metainfo)
                    .await?;
                recovered.push(task);
            }
        }
        Ok(recovered)
    }

    async fn ensure_active_slot(&self, maximum: u32) -> Result<(), EngineError> {
        let active = self
            .handles
            .read()
            .await
            .values()
            .filter(|handle| !handle.is_paused())
            .count();
        if active >= maximum as usize {
            return Err(EngineError::Internal(format!(
                "maximum concurrent torrents reached ({maximum})"
            )));
        }
        Ok(())
    }

    async fn add_task(
        &self,
        task: DownloadTask,
        overwrite: bool,
        start_paused: bool,
        persist: bool,
    ) -> Result<(), EngineError> {
        self.add_task_with_metainfo(task, overwrite, start_paused, persist, None)
            .await
    }

    async fn add_task_with_metainfo(
        &self,
        task: DownloadTask,
        overwrite: bool,
        start_paused: bool,
        persist: bool,
        recovered_metainfo: Option<Vec<u8>>,
    ) -> Result<(), EngineError> {
        let _add_guard = self.add_lock.lock().await;
        self.add_task_with_metainfo_inner(
            task,
            overwrite,
            start_paused,
            persist,
            recovered_metainfo,
        )
        .await
    }

    async fn add_task_with_metainfo_inner(
        &self,
        mut task: DownloadTask,
        overwrite: bool,
        start_paused: bool,
        persist: bool,
        recovered_metainfo: Option<Vec<u8>>,
    ) -> Result<(), EngineError> {
        if task.protocol != DownloadProtocol::BitTorrent {
            return Err(EngineError::UnsupportedProtocol(task.protocol));
        }
        if self.shutting_down.load(Ordering::Acquire) {
            return Err(EngineError::Shutdown("engine is shutting down".to_owned()));
        }
        let config = self.config.read().await.clone();
        if self.handles.read().await.contains_key(&task.id) {
            return Err(EngineError::InvalidState);
        }
        if !start_paused && task.status != DownloadStatus::Paused {
            self.ensure_active_slot(config.max_concurrent_torrents)
                .await?;
        }
        let source = parse_source_with_policy(&task.source_uri, task.resume.strict_network)
            .map_err(engine_error)?;
        let destination = task
            .destination
            .to_str()
            .ok_or_else(|| EngineError::Internal("destination is not valid UTF-8".to_owned()))?
            .to_owned();
        let (bytes, expected_info_hash, requested_files, magnet_uri) = match source {
            TorrentSource::Magnet(magnet) => {
                if self.session_handle(magnet.info_hash).is_some() {
                    return Err(EngineError::InvalidState);
                }
                if let Some(bytes) = recovered_metainfo {
                    (
                        bytes,
                        Some(magnet.info_hash),
                        magnet.only_files.clone(),
                        Some(magnet.uri.clone()),
                    )
                } else {
                    let resolution_options = AddTorrentOptions {
                        list_only: true,
                        paused: true,
                        output_folder: Some(destination.clone()),
                        only_files: magnet.only_files.clone(),
                        peer_limit: Some(config.max_connections_per_torrent as usize),
                        ratelimits: limits_config(&config)
                            .map_err(|error| EngineError::Internal(error.to_string()))?,
                        ..Default::default()
                    };
                    let response = tokio::time::timeout(
                        MAGNET_RESOLUTION_TIMEOUT,
                        self.session.add_torrent(
                            AddTorrent::from_url(magnet.uri.clone()),
                            Some(resolution_options),
                        ),
                    )
                    .await
                    .map_err(|_| {
                        EngineError::Internal(
                            "timed out while resolving magnet metadata".to_owned(),
                        )
                    })?
                    .map_err(engine_error)?;
                    let listed = match response {
                        AddTorrentResponse::ListOnly(listed) => listed,
                        AddTorrentResponse::AlreadyManaged(_, _) => {
                            return Err(EngineError::InvalidState);
                        }
                        AddTorrentResponse::Added(_, _) => {
                            return Err(EngineError::Internal(
                                "list-only magnet resolution started a managed torrent".to_owned(),
                            ));
                        }
                    };
                    (
                        listed.torrent_bytes.to_vec(),
                        Some(magnet.info_hash),
                        magnet.only_files,
                        Some(magnet.uri.clone()),
                    )
                }
            }
            other => {
                let bytes = match recovered_metainfo {
                    Some(bytes) => bytes,
                    None => read_source_bytes_with_policy(
                        &other,
                        &self.client,
                        task.resume.strict_network,
                    )
                    .await
                    .map_err(engine_error)?
                    .ok_or_else(|| EngineError::Internal("missing metainfo".to_owned()))?,
                };
                (bytes, None, None, None)
            }
        };
        let parsed =
            parse_metainfo_with_policy(&bytes, task.resume.strict_network).map_err(engine_error)?;
        if expected_info_hash.is_some_and(|expected| expected != parsed.info_hash) {
            return Err(EngineError::Internal(
                "resolved magnet metadata has a different info hash".to_owned(),
            ));
        }
        if self.session_handle(parsed.info_hash).is_some() {
            return Err(EngineError::InvalidState);
        }
        self.storage
            .register(parsed.info_hash, task.destination.clone(), overwrite);
        task.filename = parsed.metadata.name.clone();
        task.total_size = parsed.metadata.total_size;
        let only_files = if let Some(files) = requested_files {
            Some(files)
        } else {
            selected_files(&parsed.metadata)?
        };
        let mut persisted_metadata = parsed.metadata.clone();
        persisted_metadata.magnet_uri = magnet_uri;
        if let Some(files) = &only_files {
            for (index, file) in persisted_metadata.files.iter_mut().enumerate() {
                if !file.padding {
                    file.selected = files.contains(&index);
                }
            }
        }
        let queue_rate = self
            .rate_limits
            .read()
            .await
            .get(&task.id)
            .copied()
            .unwrap_or(0);
        let transfer_limits = transfer_limits(&config, queue_rate)
            .map_err(|error| EngineError::Internal(error.to_string()))?;
        let options = AddTorrentOptions {
            output_folder: Some(destination),
            overwrite,
            paused: start_paused || task.status == DownloadStatus::Paused,
            peer_limit: Some(config.max_connections_per_torrent as usize),
            ratelimits: transfer_limits,
            storage_factory: Some(self.storage.clone().boxed()),
            only_files,
            ..Default::default()
        };
        if !start_paused
            && matches!(
                task.status,
                DownloadStatus::Pending | DownloadStatus::Queued
            )
        {
            task.status = DownloadStatus::Initializing;
            task.updated_at = nexus_core::Timestamp::now();
        }
        task.error = None;
        let response = self
            .session
            .add_torrent(AddTorrent::from_bytes(bytes.clone()), Some(options))
            .await
            .map_err(engine_error)?;
        let handle = match response {
            AddTorrentResponse::Added(_, handle)
            | AddTorrentResponse::AlreadyManaged(_, handle) => handle,
            AddTorrentResponse::ListOnly(_) => {
                return Err(EngineError::Internal(
                    "list-only response was not requested".to_owned(),
                ));
            }
        };
        if self
            .handles
            .read()
            .await
            .values()
            .any(|existing| existing.info_hash() == handle.info_hash())
        {
            // Do not delete an AlreadyManaged handle: it may belong to a
            // different BloodFlow task or to an earlier recovery attempt.
            return Err(EngineError::InvalidState);
        }
        self.handles.write().await.insert(task.id, handle.clone());
        self.tasks.write().await.insert(task.id, task.clone());
        let inserted_task = if persist && let Some(repository) = &self.repository {
            if let Err(error) = repository.insert_task(&task).await {
                self.rollback_new_handle(task.id, &handle).await;
                return Err(engine_error(error));
            }
            true
        } else {
            false
        };
        if let Some(repository) = &self.repository {
            let stored = match repository.load_torrent_metadata(task.id).await {
                Ok(stored) => stored,
                Err(error) => {
                    self.rollback_new_handle(task.id, &handle).await;
                    return Err(engine_error(error));
                }
            };
            let metadata_to_save = match stored {
                Some(stored) if stored.metainfo.is_some() => None,
                Some(stored) => Some(stored.metadata),
                None => Some(persisted_metadata),
            };
            if let Some(metadata) = metadata_to_save
                && let Err(error) = repository
                    .save_torrent_metadata(task.id, &metadata, Some(&bytes))
                    .await
            {
                self.rollback_new_handle(task.id, &handle).await;
                // A newly inserted task must not be left without the metadata
                // needed to recover it after a restart. Existing tasks are
                // retained and reported as a failed metadata update.
                if inserted_task {
                    let _ = repository.delete_task(task.id).await;
                }
                return Err(engine_error(error));
            }
        }
        let _ = self
            .events
            .emit(EngineEvent::new(
                task.id,
                EngineEventKind::StatusChanged {
                    status: task.status,
                },
            ))
            .await;
        self.spawn_monitor(task.id);
        Ok(())
    }

    fn spawn_monitor(&self, task_id: Uuid) {
        let Some(this) = self.this.upgrade() else {
            return;
        };
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(MONITOR_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                if this.shutting_down.load(Ordering::Acquire)
                    || !this.handles.read().await.contains_key(&task_id)
                {
                    break;
                }
                if let Err(error) = this.refresh_task(task_id).await {
                    tracing::debug!(task_id = %task_id, %error, "torrent refresh failed");
                }
            }
        });
    }

    async fn refresh_task(&self, task_id: Uuid) -> Result<(), EngineError> {
        let handle = self
            .handles
            .read()
            .await
            .get(&task_id)
            .cloned()
            .ok_or(EngineError::TaskNotFound(task_id))?;
        let mut task = self
            .tasks
            .read()
            .await
            .get(&task_id)
            .cloned()
            .ok_or(EngineError::TaskNotFound(task_id))?;
        if matches!(
            task.status,
            DownloadStatus::Completed | DownloadStatus::Failed | DownloadStatus::Cancelled
        ) {
            return Ok(());
        }
        let stats = handle.stats();
        let previous_status = task.status;
        let next_status = match stats.state {
            librqbit::TorrentStatsState::Error => DownloadStatus::Failed,
            librqbit::TorrentStatsState::Initializing { paused } => {
                if paused && previous_status == DownloadStatus::Queued {
                    // A rule-queued torrent is deliberately created paused.
                    // Keep its scheduler-visible state until the worker starts
                    // it; an explicit pause changes the domain state instead.
                    DownloadStatus::Queued
                } else if paused {
                    DownloadStatus::Paused
                } else {
                    DownloadStatus::Initializing
                }
            }
            librqbit::TorrentStatsState::Paused if previous_status == DownloadStatus::Queued => {
                DownloadStatus::Queued
            }
            librqbit::TorrentStatsState::Paused => DownloadStatus::Paused,
            librqbit::TorrentStatsState::Live if stats.finished => DownloadStatus::Completed,
            librqbit::TorrentStatsState::Live => DownloadStatus::Downloading,
        };
        if next_status == DownloadStatus::Failed {
            task.error = Some(nexus_core::TaskError::new(
                "torrent_error",
                stats
                    .error
                    .unwrap_or_else(|| "BitTorrent transfer failed".to_owned()),
            ));
        }
        if task.status.can_transition_to(next_status) {
            task.transition_to(next_status).map_err(engine_error)?;
        } else if next_status == DownloadStatus::Failed {
            task.fail(task.error.clone().unwrap_or_else(|| {
                nexus_core::TaskError::new("torrent_error", "BitTorrent transfer failed")
            }));
        }
        let total_size = if stats.total_bytes == 0 {
            task.total_size
        } else {
            stats.total_bytes
        };
        task.downloaded_bytes = stats.progress_bytes.min(total_size);
        task.total_size = total_size;
        task.updated_at = nexus_core::Timestamp::now();
        let speed = stats
            .live
            .as_ref()
            .map(|live| live.download_speed.as_bytes())
            .unwrap_or(0);
        let eta_seconds = (speed > 0 && total_size > task.downloaded_bytes)
            .then(|| (total_size - task.downloaded_bytes) / speed);
        self.speeds.write().await.insert(task_id, speed);
        self.tasks.write().await.insert(task_id, task.clone());
        if previous_status != task.status {
            let _ = self
                .events
                .emit(EngineEvent::new(
                    task_id,
                    EngineEventKind::StatusChanged {
                        status: task.status,
                    },
                ))
                .await;
        }
        let _ = self
            .events
            .emit(EngineEvent::new(
                task_id,
                EngineEventKind::Progress {
                    downloaded_bytes: task.downloaded_bytes,
                    total_size: task.total_size,
                    speed_bps: speed,
                    eta_seconds,
                },
            ))
            .await;
        if task.status == DownloadStatus::Completed && previous_status != DownloadStatus::Completed
        {
            let _ = self
                .events
                .emit(EngineEvent::new(task_id, EngineEventKind::Completed))
                .await;
        }
        if task.status == DownloadStatus::Failed
            && let Some(error) = &task.error
        {
            let _ = self
                .events
                .emit(EngineEvent::new(
                    task_id,
                    EngineEventKind::Error {
                        error: error.clone(),
                    },
                ))
                .await;
        }
        let should_persist = self
            .last_persist
            .read()
            .await
            .get(&task_id)
            .is_none_or(|last| last.elapsed() >= PERSIST_INTERVAL);
        if should_persist {
            self.persist_task(&task).await?;
            self.last_persist
                .write()
                .await
                .insert(task_id, Instant::now());
        }
        Ok(())
    }

    async fn persist_task(&self, task: &DownloadTask) -> Result<(), EngineError> {
        if let Some(repository) = &self.repository {
            repository.update_task(task).await.map_err(engine_error)?;
        }
        Ok(())
    }

    async fn handle(&self, task_id: Uuid) -> Result<Arc<ManagedTorrent>, EngineError> {
        self.handles
            .read()
            .await
            .get(&task_id)
            .cloned()
            .ok_or(EngineError::TaskNotFound(task_id))
    }

    async fn task(&self, task_id: Uuid) -> Result<DownloadTask, EngineError> {
        if let Some(task) = self.tasks.read().await.get(&task_id).cloned() {
            return Ok(task);
        }
        if let Some(repository) = &self.repository
            && let Some(task) = repository.get_task(task_id).await.map_err(engine_error)?
        {
            return Ok(task);
        }
        Err(EngineError::TaskNotFound(task_id))
    }

    async fn delete_handle(&self, handle: &ManagedTorrent) -> Result<(), EngineError> {
        // librqbit 9.1.0 expects resolved metadata in Session::delete and
        // panics otherwise. Keep unresolved magnets out of that code path.
        if handle.with_metadata(|_| ()).is_err() {
            return Err(EngineError::Internal(
                "cannot delete a torrent whose magnet metadata is unresolved".to_owned(),
            ));
        }
        self.session
            .delete(TorrentIdOrHash::Id(handle.id()), false)
            .await
            .map_err(engine_error)
    }

    async fn rollback_new_handle(&self, task_id: Uuid, handle: &ManagedTorrent) {
        if let Err(error) = self.delete_handle(handle).await {
            tracing::warn!(task_id = %task_id, %error, "could not roll back torrent handle");
        }
        self.handles.write().await.remove(&task_id);
        self.tasks.write().await.remove(&task_id);
        self.speeds.write().await.remove(&task_id);
        self.last_persist.write().await.remove(&task_id);
    }

    fn session_handle(&self, info_hash: InfoHash) -> Option<Arc<ManagedTorrent>> {
        self.session.with_torrents(|torrents| {
            for (_, handle) in torrents {
                if handle.info_hash().0 == *info_hash.as_bytes() {
                    return Some(handle.clone());
                }
            }
            None
        })
    }
}

#[async_trait]
impl DownloadEngine for TorrentEngine {
    fn protocol(&self) -> DownloadProtocol {
        DownloadProtocol::BitTorrent
    }

    async fn create_task(&self, task: DownloadTask) -> Result<(), EngineError> {
        let start_paused = matches!(task.status, DownloadStatus::Paused | DownloadStatus::Queued);
        self.add_task(task, false, start_paused, true).await
    }

    async fn inspect(&self, task_id: Uuid) -> Result<DownloadTask, EngineError> {
        self.refresh_task(task_id).await?;
        self.tasks
            .read()
            .await
            .get(&task_id)
            .cloned()
            .ok_or(EngineError::TaskNotFound(task_id))
    }

    async fn pause(&self, task_id: Uuid) -> Result<(), EngineError> {
        let handle = self.handle(task_id).await?;
        if !handle.is_paused() {
            self.session.pause(&handle).await.map_err(engine_error)?;
        }
        let mut task = self
            .tasks
            .read()
            .await
            .get(&task_id)
            .cloned()
            .ok_or(EngineError::TaskNotFound(task_id))?;
        task.transition_to(DownloadStatus::Paused)
            .map_err(engine_error)?;
        self.tasks.write().await.insert(task_id, task.clone());
        self.persist_task(&task).await?;
        let _ = self
            .events
            .emit(EngineEvent::new(
                task_id,
                EngineEventKind::StatusChanged {
                    status: DownloadStatus::Paused,
                },
            ))
            .await;
        Ok(())
    }

    async fn resume(&self, task_id: Uuid) -> Result<(), EngineError> {
        let original = self.task(task_id).await?;
        if matches!(
            original.status,
            DownloadStatus::Completed | DownloadStatus::Cancelled
        ) {
            return Err(EngineError::InvalidState);
        }
        if original.status == DownloadStatus::Failed {
            if let Some(handle) = self.handles.read().await.get(&task_id).cloned() {
                self.delete_handle(&handle).await?;
            }
            self.handles.write().await.remove(&task_id);
            self.speeds.write().await.remove(&task_id);
            self.last_persist.write().await.remove(&task_id);

            let mut retry = original;
            retry.status = DownloadStatus::Queued;
            retry.error = None;
            retry.updated_at = nexus_core::Timestamp::now();
            self.add_task(retry, true, false, false).await?;
            let task = self.task(task_id).await?;
            self.persist_task(&task).await?;
            let _ = self
                .events
                .emit(EngineEvent::new(
                    task_id,
                    EngineEventKind::StatusChanged {
                        status: task.status,
                    },
                ))
                .await;
            return Ok(());
        }

        let handle = self.handle(task_id).await?;
        if original.status == DownloadStatus::Paused || handle.is_paused() {
            let maximum = self.config.read().await.max_concurrent_torrents;
            self.ensure_active_slot(maximum).await?;
        }
        self.session.unpause(&handle).await.map_err(engine_error)?;
        let mut task = original;
        if matches!(
            task.status,
            DownloadStatus::Pending | DownloadStatus::Paused | DownloadStatus::Queued
        ) {
            task.status = DownloadStatus::Initializing;
            task.error = None;
            task.updated_at = nexus_core::Timestamp::now();
        }
        self.tasks.write().await.insert(task_id, task.clone());
        self.persist_task(&task).await?;
        let _ = self
            .events
            .emit(EngineEvent::new(
                task_id,
                EngineEventKind::StatusChanged {
                    status: task.status,
                },
            ))
            .await;
        Ok(())
    }

    async fn set_task_rate_limit(&self, task_id: Uuid, rate_bps: u64) -> Result<(), EngineError> {
        if rate_bps > u64::from(u32::MAX) {
            return Err(EngineError::Internal(
                "BitTorrent queue rate exceeds u32::MAX".to_owned(),
            ));
        }
        let task = self.task(task_id).await?;
        if matches!(
            task.status,
            DownloadStatus::Completed | DownloadStatus::Cancelled
        ) {
            return Err(EngineError::InvalidState);
        }
        let current = self
            .rate_limits
            .read()
            .await
            .get(&task_id)
            .copied()
            .unwrap_or(0);
        if current == rate_bps {
            return Ok(());
        }
        let config = self.config.read().await.clone();
        let limits = transfer_limits(&config, rate_bps)
            .map_err(|error| EngineError::Internal(error.to_string()))?;
        self.rate_limits.write().await.insert(task_id, rate_bps);
        if let Some(handle) = self.handles.read().await.get(&task_id).cloned() {
            // This updates the live token bucket in place. Pausing and
            // re-adding a torrent would interrupt pieces and lose in-flight
            // transfer state merely to change its bandwidth allocation.
            handle.set_rate_limits(limits);
        }
        Ok(())
    }

    async fn task_rate_limit(&self, task_id: Uuid) -> Result<u64, EngineError> {
        self.task(task_id).await?;
        Ok(self
            .rate_limits
            .read()
            .await
            .get(&task_id)
            .copied()
            .unwrap_or(0))
    }

    async fn cancel(&self, task_id: Uuid) -> Result<(), EngineError> {
        let mut task = self.task(task_id).await?;
        if let Some(handle) = self.handles.read().await.get(&task_id).cloned() {
            self.delete_handle(&handle).await?;
        }
        if task.status != DownloadStatus::Cancelled {
            task.status = DownloadStatus::Cancelled;
            task.updated_at = nexus_core::Timestamp::now();
        }
        self.handles.write().await.remove(&task_id);
        self.speeds.write().await.remove(&task_id);
        self.last_persist.write().await.remove(&task_id);
        self.rate_limits.write().await.remove(&task_id);
        self.tasks.write().await.insert(task_id, task.clone());
        self.persist_task(&task).await?;
        let _ = self
            .events
            .emit(EngineEvent::new(
                task_id,
                EngineEventKind::StatusChanged {
                    status: DownloadStatus::Cancelled,
                },
            ))
            .await;
        Ok(())
    }

    async fn shutdown(&self) -> Result<(), EngineError> {
        if self.shutting_down.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let handles = self
            .handles
            .read()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for handle in handles {
            if !handle.is_paused()
                && let Err(error) = self.session.pause(&handle).await
            {
                tracing::debug!(%error, "could not pause torrent during shutdown");
            }
        }
        let tasks = self
            .tasks
            .read()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for mut task in tasks {
            if matches!(
                task.status,
                DownloadStatus::Initializing | DownloadStatus::Downloading
            ) {
                task.status = DownloadStatus::Paused;
                task.updated_at = nexus_core::Timestamp::now();
                self.persist_task(&task).await?;
            }
        }
        self.session.stop().await;
        self.handles.write().await.clear();
        self.tasks.write().await.clear();
        self.speeds.write().await.clear();
        Ok(())
    }
}

/// Determine the info hash for a saved task without requiring a live upstream
/// handle. Stored metadata is preferred; magnets and bounded source reads are
/// fallbacks for older records which predate the torrent metadata tables.
async fn saved_task_info_hash(
    task: &DownloadTask,
    repository: Option<&Arc<DownloadRepository>>,
    client: &HttpClient,
) -> Option<InfoHash> {
    if let Some(repository) = repository {
        match repository.load_torrent_metadata(task.id).await {
            Ok(Some(stored)) => return Some(stored.metadata.info_hash),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(task_id = %task.id, %error, "could not load saved torrent metadata");
                return None;
            }
        }
    }
    let source = parse_source_with_policy(&task.source_uri, task.resume.strict_network).ok()?;
    match &source {
        TorrentSource::Magnet(magnet) => Some(magnet.info_hash),
        TorrentSource::TorrentBytes(bytes) => {
            parse_metainfo_with_policy(bytes, task.resume.strict_network)
                .ok()
                .map(|parsed| parsed.info_hash)
        }
        TorrentSource::TorrentFile(_) | TorrentSource::TorrentUrl(_) => {
            let bytes = match tokio::time::timeout(
                Duration::from_secs(5),
                read_source_bytes_with_policy(&source, client, task.resume.strict_network),
            )
            .await
            {
                Ok(Ok(Some(bytes))) => bytes,
                _ => return None,
            };
            parse_metainfo_with_policy(&bytes, task.resume.strict_network)
                .ok()
                .map(|parsed| parsed.info_hash)
        }
    }
}

async fn prepare_session_persistence(
    directory: &Path,
    storage: &NexusStorageFactory,
    output_directory: &Path,
    allowed_destinations: &[PathBuf],
    remove_info_hashes: &HashSet<InfoHash>,
) -> Result<(), TorrentEngineError> {
    let session_path = directory.join("session.json");
    let Some(bytes) = read_bounded_file(&session_path, MAX_SESSION_JSON_BYTES).await? else {
        remove_session_companions(directory, remove_info_hashes).await?;
        return Ok(());
    };
    let mut root: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
        TorrentEngineError::Start(format!("could not parse persisted session: {error}"))
    })?;
    let torrents = root
        .get_mut("torrents")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| {
            TorrentEngineError::Start("persisted session has no torrent map".to_owned())
        })?;
    let mut changed = false;
    // `rqbit` restores every session entry before BloodFlow can apply its own
    // recovery policy. Remove known terminal/cancelled tasks before that
    // happens; unknown legacy entries are retained and forced paused below.
    let previous_len = torrents.len();
    torrents.retain(|_, torrent| {
        let Some(hash) = torrent.get("info_hash").and_then(serde_json::Value::as_str) else {
            return true;
        };
        let Ok(hash) = hash.parse::<InfoHash>() else {
            return true;
        };
        !remove_info_hashes.contains(&hash)
    });
    changed |= torrents.len() != previous_len;
    for (torrent_id, torrent) in torrents {
        let object = torrent.as_object_mut().ok_or_else(|| {
            TorrentEngineError::Start(format!("persisted torrent {torrent_id} is not an object"))
        })?;
        let hash_text = object
            .get("info_hash")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                TorrentEngineError::Start(format!(
                    "persisted torrent {torrent_id} has no info hash"
                ))
            })?
            .to_owned();
        let info_hash = hash_text.parse::<InfoHash>().map_err(|error| {
            TorrentEngineError::Start(format!(
                "persisted torrent {torrent_id} has an invalid info hash: {error}"
            ))
        })?;
        let output_folder = object
            .get("output_folder")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                TorrentEngineError::Start(format!(
                    "persisted torrent {torrent_id} has no output folder"
                ))
            })?;
        let destination = PathBuf::from(output_folder);
        if !destination_is_allowed(&destination, output_directory, allowed_destinations) {
            return Err(TorrentEngineError::Start(format!(
                "persisted torrent {torrent_id} has an unowned output folder; refusing restore"
            )));
        }
        storage.register(info_hash, destination, true);
        if object.get("is_paused") != Some(&serde_json::Value::Bool(true)) {
            object.insert("is_paused".to_owned(), serde_json::Value::Bool(true));
            changed = true;
        }
    }
    if changed {
        write_sanitized_session(&session_path, &root).await?;
    }
    remove_session_companions(directory, remove_info_hashes).await?;
    Ok(())
}

/// Remove the files used by rqbit's JSON persistence for hashes whose session
/// entries were removed. Leaving a bitfield behind can make a later torrent
/// with the same hash appear to have downloaded pieces.
async fn remove_session_companions(
    directory: &Path,
    info_hashes: &HashSet<InfoHash>,
) -> Result<(), TorrentEngineError> {
    for info_hash in info_hashes {
        // JsonSessionPersistenceStore uses Id20's Debug representation for
        // both companion filenames in librqbit 9.1.0.
        let id = librqbit_core::Id20::new(*info_hash.as_bytes());
        for extension in ["torrent", "bitv"] {
            let path = directory.join(format!("{id:?}.{extension}"));
            match tokio::fs::remove_file(&path).await {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(TorrentEngineError::Start(format!(
                        "could not remove persisted session companion {}: {error}",
                        path.display()
                    )));
                }
            }
        }
    }
    Ok(())
}

fn destination_is_allowed(
    destination: &Path,
    output_directory: &Path,
    allowed_destinations: &[PathBuf],
) -> bool {
    allowed_destinations
        .iter()
        .map(PathBuf::as_path)
        .chain(std::iter::once(output_directory))
        .any(|allowed| paths_equal(destination, allowed))
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

async fn read_bounded_file(
    path: &Path,
    maximum: usize,
) -> Result<Option<Vec<u8>>, TorrentEngineError> {
    let metadata = match tokio::fs::symlink_metadata(path).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(TorrentEngineError::Start(format!(
                "could not inspect persisted session {}: {error}",
                path.display()
            )));
        }
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(TorrentEngineError::Start(format!(
            "persisted session {} is not a regular file",
            path.display()
        )));
    }
    let file = tokio::fs::File::open(path).await.map_err(|error| {
        TorrentEngineError::Start(format!("could not open persisted session: {error}"))
    })?;
    let mut bytes = Vec::new();
    file.take(maximum as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| {
            TorrentEngineError::Start(format!("could not read persisted session: {error}"))
        })?;
    if bytes.len() > maximum {
        return Err(TorrentEngineError::Start(format!(
            "persisted session exceeds the {maximum} byte safety limit"
        )));
    }
    Ok(Some(bytes))
}

async fn write_sanitized_session(
    session_path: &Path,
    root: &serde_json::Value,
) -> Result<(), TorrentEngineError> {
    let directory = session_path.parent().ok_or_else(|| {
        TorrentEngineError::Start("persisted session has no parent directory".to_owned())
    })?;
    let temporary = directory.join(format!(".session.json.{}.tmp", std::process::id()));
    let bytes = serde_json::to_vec(root).map_err(|error| {
        TorrentEngineError::Start(format!("could not serialize persisted session: {error}"))
    })?;
    let write_result = async {
        let mut file = tokio::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .await
            .map_err(|error| format!("could not create temporary session file: {error}"))?;
        file.write_all(&bytes)
            .await
            .map_err(|error| format!("could not write temporary session file: {error}"))?;
        file.sync_all()
            .await
            .map_err(|error| format!("could not sync temporary session file: {error}"))
    }
    .await;
    if let Err(error) = write_result {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(TorrentEngineError::Start(error));
    }
    if let Err(error) = nexus_platform::atomic_replace(&temporary, session_path) {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(TorrentEngineError::Start(format!(
            "could not replace persisted session: {error}"
        )));
    }
    Ok(())
}

fn status_after_recovery(status: DownloadStatus) -> DownloadStatus {
    if status.is_active() {
        DownloadStatus::Paused
    } else {
        status
    }
}

fn engine_error(error: impl std::fmt::Display) -> EngineError {
    EngineError::Internal(error.to_string())
}

fn limits_config(config: &TorrentConfig) -> Result<LimitsConfig, TorrentEngineError> {
    Ok(LimitsConfig {
        upload_bps: rate_limit(config.max_upload_speed_bps)?,
        download_bps: rate_limit(config.max_download_speed_bps)?,
    })
}

/// Compose the global torrent cap with a queue allocation. The session limiter
/// applies the global cap to all torrents; this per-torrent limiter applies the
/// tighter of that cap and the queue share.
fn transfer_limits(
    config: &TorrentConfig,
    queue_rate_bps: u64,
) -> Result<LimitsConfig, TorrentEngineError> {
    let mut limits = limits_config(config)?;
    if queue_rate_bps > 0 {
        let queue_limit = rate_limit(queue_rate_bps)?;
        limits.download_bps = match (limits.download_bps, queue_limit) {
            (Some(configured), Some(queue)) => NonZeroU32::new(configured.get().min(queue.get())),
            (Some(configured), None) => Some(configured),
            (None, queue) => queue,
        };
    }
    Ok(limits)
}

fn rate_limit(value: u64) -> Result<Option<NonZeroU32>, TorrentEngineError> {
    if value == 0 {
        return Ok(None);
    }
    let value = u32::try_from(value).map_err(|_| {
        TorrentEngineError::Start("BitTorrent speed limit exceeds u32::MAX".to_owned())
    })?;
    NonZeroU32::new(value).map(Some).ok_or_else(|| {
        TorrentEngineError::Start("BitTorrent speed limit must be nonzero".to_owned())
    })
}

fn selected_files(metadata: &TorrentMetadata) -> Result<Option<Vec<usize>>, EngineError> {
    let selectable = metadata
        .files
        .iter()
        .enumerate()
        .filter(|(_, file)| !file.padding)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let selected = selectable
        .iter()
        .copied()
        .filter(|index| metadata.files[*index].selected)
        .collect::<Vec<_>>();
    if selected.is_empty() {
        return Err(EngineError::InvalidState);
    }
    Ok((selected.len() != selectable.len()).then_some(selected))
}

fn statistics_for(handle: &ManagedTorrent) -> Result<TorrentStatistics, EngineError> {
    let stats = handle.stats();
    let total_pieces = handle
        .with_metadata(|metadata| metadata.lengths().total_pieces())
        .map_err(engine_error)?;
    let downloaded = stats.progress_bytes;
    let uploaded = stats.uploaded_bytes;
    let speed = stats
        .live
        .as_ref()
        .map(|live| live.download_speed.as_bytes())
        .unwrap_or(0);
    let upload_speed = stats
        .live
        .as_ref()
        .map(|live| live.upload_speed.as_bytes())
        .unwrap_or(0);
    let eta_seconds = (speed > 0 && stats.total_bytes > downloaded)
        .then(|| (stats.total_bytes - downloaded) / speed);
    let ratio_per_mille = if downloaded == 0 {
        0
    } else {
        ((u128::from(uploaded) * 1000) / u128::from(downloaded)).min(u128::from(u32::MAX)) as u32
    };
    let peer_stats = stats.live.as_ref().map(|live| &live.snapshot.peer_stats);
    Ok(TorrentStatistics {
        downloaded_bytes: downloaded,
        uploaded_bytes: uploaded,
        total_size: stats.total_bytes,
        download_speed_bps: speed,
        upload_speed_bps: upload_speed,
        eta_seconds,
        peers: peer_stats.map(|stats| stats.live).unwrap_or(0),
        seeds: peer_stats.map(|stats| stats.live_seeders).unwrap_or(0),
        verified_pieces: stats
            .live
            .as_ref()
            .map(|live| live.snapshot.downloaded_and_checked_pieces)
            .and_then(|pieces| u32::try_from(pieces).ok())
            .unwrap_or(u32::MAX),
        total_pieces,
        seeding: nexus_core::SeedingStats {
            uploaded_bytes: uploaded,
            seeding_time_secs: 0,
            ratio_per_mille,
            seeding: stats.finished && matches!(stats.state, librqbit::TorrentStatsState::Live),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, selected: bool, padding: bool) -> nexus_core::TorrentFile {
        nexus_core::TorrentFile {
            path: path.to_owned(),
            size: 1,
            offset: 0,
            priority: nexus_core::FilePriority::Normal,
            selected,
            padding,
        }
    }

    fn metadata(files: Vec<nexus_core::TorrentFile>) -> TorrentMetadata {
        TorrentMetadata {
            info_hash: InfoHash::from_bytes([0; 20]),
            name: "fixture".to_owned(),
            version: nexus_core::TorrentVersion::V1,
            piece_length: 1,
            pieces: vec![],
            files,
            trackers: vec![],
            magnet_uri: None,
            total_size: 0,
        }
    }

    #[test]
    fn queue_and_global_torrent_caps_compose_by_using_the_tighter_limit() {
        let limited = TorrentConfig {
            max_download_speed_bps: 100,
            ..TorrentConfig::default()
        };
        assert_eq!(
            transfer_limits(&limited, 40).unwrap().download_bps,
            NonZeroU32::new(40)
        );
        assert_eq!(
            transfer_limits(&limited, 120).unwrap().download_bps,
            NonZeroU32::new(100)
        );
        let unlimited = TorrentConfig::default();
        assert_eq!(
            transfer_limits(&unlimited, 40).unwrap().download_bps,
            NonZeroU32::new(40)
        );
        assert_eq!(transfer_limits(&unlimited, 0).unwrap().download_bps, None);
    }

    #[tokio::test]
    async fn torrent_limiter_enforces_a_real_download_budget() {
        let limits = librqbit::limits::Limits::new(LimitsConfig {
            upload_bps: None,
            download_bps: NonZeroU32::new(1_000),
        });
        let started = Instant::now();
        limits
            .prepare_for_download(NonZeroU32::new(2_000).unwrap())
            .await
            .unwrap();
        assert!(started.elapsed() >= Duration::from_millis(900));
    }

    #[tokio::test]
    async fn torrent_live_rate_change_interrupts_a_tiny_rate_wait() {
        let limits = Arc::new(librqbit::limits::Limits::new(LimitsConfig {
            upload_bps: None,
            download_bps: NonZeroU32::new(1),
        }));
        let waiting = {
            let limits = limits.clone();
            tokio::spawn(async move {
                limits
                    .prepare_for_download(NonZeroU32::new(1_024).unwrap())
                    .await
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        limits.set_download_bps(NonZeroU32::new(1_000_000));
        tokio::time::timeout(Duration::from_millis(500), waiting)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(limits.get_download_bps(), NonZeroU32::new(1_000_000));
    }

    #[test]
    fn recovery_pauses_only_interrupted_active_transfers() {
        assert_eq!(
            status_after_recovery(DownloadStatus::Downloading),
            DownloadStatus::Paused
        );
        assert_eq!(
            status_after_recovery(DownloadStatus::Initializing),
            DownloadStatus::Paused
        );
        for status in [
            DownloadStatus::Pending,
            DownloadStatus::Queued,
            DownloadStatus::Paused,
            DownloadStatus::Completed,
            DownloadStatus::Failed,
            DownloadStatus::Cancelled,
        ] {
            assert_eq!(status_after_recovery(status), status);
        }
    }

    #[test]
    fn padding_does_not_create_an_explicit_file_selection() {
        let metadata = metadata(vec![file("a", true, false), file("pad", true, true)]);
        assert_eq!(selected_files(&metadata).unwrap(), None);
    }

    #[test]
    fn explicit_deselection_still_produces_file_indices() {
        let metadata = metadata(vec![
            file("a", true, false),
            file("b", false, false),
            file("pad", true, true),
        ]);
        assert_eq!(selected_files(&metadata).unwrap(), Some(vec![0]));
    }

    #[tokio::test]
    async fn session_reconciliation_removes_terminal_and_pauses_active() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("output");
        let session = directory.path().join("session");
        tokio::fs::create_dir_all(&output).await.unwrap();
        tokio::fs::create_dir_all(&session).await.unwrap();
        let active = InfoHash::from_bytes([1; 20]);
        let terminal = InfoHash::from_bytes([2; 20]);
        let entry = |hash: InfoHash, paused: bool| {
            serde_json::json!({
                "info_hash": hash.to_hex(),
                "output_folder": output.to_string_lossy(),
                "is_paused": paused,
            })
        };
        let active_key = active.to_hex();
        let terminal_key = terminal.to_hex();
        let mut torrents = serde_json::Map::new();
        torrents.insert(active_key.clone(), entry(active, false));
        torrents.insert(terminal_key.clone(), entry(terminal, false));
        let root = serde_json::json!({ "torrents": torrents });
        tokio::fs::write(
            session.join("session.json"),
            serde_json::to_vec(&root).unwrap(),
        )
        .await
        .unwrap();
        let companion = |hash: InfoHash, extension: &str| {
            let id = librqbit_core::Id20::new(*hash.as_bytes());
            session.join(format!("{id:?}.{extension}"))
        };
        for hash in [active, terminal] {
            for extension in ["torrent", "bitv"] {
                tokio::fs::write(companion(hash, extension), b"state")
                    .await
                    .unwrap();
            }
        }
        let storage = NexusStorageFactory::new(output.clone());
        prepare_session_persistence(
            &session,
            &storage,
            &output,
            std::slice::from_ref(&output),
            &HashSet::from([terminal]),
        )
        .await
        .unwrap();
        let bytes = tokio::fs::read(session.join("session.json")).await.unwrap();
        let restored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(restored["torrents"].get(terminal_key.as_str()).is_none());
        assert_eq!(
            restored["torrents"][active_key.as_str()]["is_paused"],
            serde_json::Value::Bool(true)
        );
        for extension in ["torrent", "bitv"] {
            assert!(!companion(terminal, extension).exists());
            assert!(companion(active, extension).exists());
        }
    }
}
