use nexus_core::{
    DownloadEngine, DownloadProtocol, DownloadStatus, DownloadTask, DownloadsConfig, EngineError,
    EngineRegistry, EngineRegistryError, TorrentConfig,
};
use nexus_http::HttpEngine;
use nexus_storage::DownloadRepository;
use nexus_torrent::TorrentEngine;
use std::{collections::HashMap, sync::Arc};
use uuid::Uuid;

/// Owns the protocol registry while retaining concrete engine APIs needed for
/// recovery, runtime settings, and aggregate speed reporting.
pub struct WorkerEngines {
    registry: EngineRegistry,
    http: Arc<HttpEngine>,
    torrent: Option<Arc<TorrentEngine>>,
}

impl WorkerEngines {
    pub fn new(
        http: Arc<HttpEngine>,
        torrent: Option<Arc<TorrentEngine>>,
    ) -> Result<Self, EngineRegistryError> {
        let mut registry = EngineRegistry::new();
        registry.register(http.clone())?;
        if let Some(torrent) = &torrent {
            registry.register(torrent.clone())?;
        }
        Ok(Self {
            registry,
            http,
            torrent,
        })
    }

    fn engine_for(
        &self,
        protocol: DownloadProtocol,
    ) -> Result<Arc<dyn DownloadEngine>, EngineError> {
        // HttpEngine intentionally serves both HTTP and HTTPS. The registry
        // stores one implementation under Http; the app supplies that alias.
        let registry_protocol = if protocol == DownloadProtocol::Https {
            DownloadProtocol::Http
        } else {
            protocol
        };
        self.registry
            .get(registry_protocol)
            .ok_or(EngineError::UnsupportedProtocol(protocol))
    }

    async fn engine_for_task(
        &self,
        task_id: Uuid,
        tasks: &[DownloadTask],
        repository: &DownloadRepository,
    ) -> Result<Arc<dyn DownloadEngine>, EngineError> {
        if let Some(task) = tasks.iter().find(|task| task.id == task_id) {
            return self.engine_for(task.protocol);
        }
        let task = repository
            .get_task(task_id)
            .await
            .map_err(|error| EngineError::Internal(error.to_string()))?
            .ok_or(EngineError::TaskNotFound(task_id))?;
        self.engine_for(task.protocol)
    }

    pub async fn pause(
        &self,
        task_id: Uuid,
        tasks: &[DownloadTask],
        repository: &DownloadRepository,
    ) -> Result<(), EngineError> {
        self.engine_for_task(task_id, tasks, repository)
            .await?
            .pause(task_id)
            .await
    }

    pub async fn resume(
        &self,
        task_id: Uuid,
        tasks: &[DownloadTask],
        repository: &DownloadRepository,
    ) -> Result<(), EngineError> {
        self.engine_for_task(task_id, tasks, repository)
            .await?
            .resume(task_id)
            .await
    }

    pub async fn set_task_rate_limit(
        &self,
        task_id: Uuid,
        tasks: &[DownloadTask],
        repository: &DownloadRepository,
        rate_bps: u64,
    ) -> Result<(), EngineError> {
        self.engine_for_task(task_id, tasks, repository)
            .await?
            .set_task_rate_limit(task_id, rate_bps)
            .await
    }

    pub async fn task_rate_limit(
        &self,
        task_id: Uuid,
        tasks: &[DownloadTask],
        repository: &DownloadRepository,
    ) -> Result<u64, EngineError> {
        self.engine_for_task(task_id, tasks, repository)
            .await?
            .task_rate_limit(task_id)
            .await
    }

    pub async fn cancel(
        &self,
        task_id: Uuid,
        tasks: &[DownloadTask],
        repository: &DownloadRepository,
    ) -> Result<(), EngineError> {
        self.engine_for_task(task_id, tasks, repository)
            .await?
            .cancel(task_id)
            .await
    }

    pub async fn create_task(&self, task: DownloadTask) -> Result<DownloadTask, EngineError> {
        let engine = self.engine_for(task.protocol)?;
        engine.create_task(task.clone()).await?;
        // Torrent metadata resolution can replace the placeholder filename and
        // populate the real size before the first progress event arrives.
        Ok(engine.inspect(task.id).await.unwrap_or(task))
    }

    pub async fn recover(
        &self,
        tasks: Vec<DownloadTask>,
    ) -> Result<Vec<DownloadTask>, EngineError> {
        let http_tasks = tasks
            .iter()
            .filter(|task| {
                matches!(
                    task.protocol,
                    DownloadProtocol::Http | DownloadProtocol::Https
                ) && !task.status.is_terminal()
            })
            .cloned()
            .collect::<Vec<_>>();
        let torrent_tasks = tasks
            .iter()
            .filter(|task| {
                task.protocol == DownloadProtocol::BitTorrent
                    && task.status != DownloadStatus::Cancelled
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut recovered = Vec::new();
        let mut errors = Vec::new();
        for task in http_tasks {
            match self.http.recover(vec![task]).await {
                Ok(tasks) => recovered.extend(tasks),
                Err(error) => {
                    tracing::warn!(error = %error, "HTTP startup recovery failed");
                    errors.push(error.to_string());
                }
            }
        }
        if let Some(torrent) = &self.torrent {
            for task in torrent_tasks {
                match torrent.recover(vec![task]).await {
                    Ok(tasks) => recovered.extend(tasks),
                    Err(error) => {
                        tracing::warn!(error = %error, "BitTorrent startup recovery failed");
                        errors.push(error.to_string());
                    }
                }
            }
        }
        if recovered.is_empty() && !errors.is_empty() {
            Err(EngineError::Internal(errors.join("; ")))
        } else {
            Ok(recovered)
        }
    }

    pub async fn speeds(&self) -> HashMap<Uuid, u64> {
        let mut speeds = self.http.speeds().await;
        if let Some(torrent) = &self.torrent {
            speeds.extend(torrent.speeds().await);
        }
        speeds
    }

    /// Download and upload rates are kept separate. HTTP has no upload rate;
    /// BitTorrent supplies both from its existing statistics snapshot.
    pub async fn speed_details(&self) -> HashMap<Uuid, (u64, u64)> {
        let mut details = self
            .http
            .speeds()
            .await
            .into_iter()
            .map(|(id, download)| (id, (download, 0)))
            .collect::<HashMap<_, _>>();
        if let Some(torrent) = &self.torrent {
            for (id, statistics) in torrent.statistics().await {
                details.insert(
                    id,
                    (statistics.download_speed_bps, statistics.upload_speed_bps),
                );
            }
        }
        details
    }

    pub async fn apply_settings(
        &self,
        downloads: &DownloadsConfig,
        torrent: &TorrentConfig,
    ) -> Result<(), EngineError> {
        self.http.apply_settings(downloads).await;
        if let Some(engine) = &self.torrent {
            engine.apply_settings(torrent.clone()).await?;
        }
        Ok(())
    }

    pub async fn shutdown(&self) -> Result<(), EngineError> {
        self.http.shutdown().await?;
        if let Some(torrent) = &self.torrent {
            torrent.shutdown().await?;
        }
        Ok(())
    }
}
