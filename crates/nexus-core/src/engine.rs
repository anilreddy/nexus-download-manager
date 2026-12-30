use crate::models::{DownloadProtocol, DownloadTask};
use async_trait::async_trait;
use std::{collections::HashMap, sync::Arc};
use thiserror::Error;
use uuid::Uuid;

/// Contract implemented independently by future HTTP and BitTorrent engines.
/// Implementations must emit progress/status through [`crate::events::EventBus`]
/// rather than blocking a UI thread or performing work in a render method.
#[async_trait]
pub trait DownloadEngine: Send + Sync {
    fn protocol(&self) -> DownloadProtocol;

    async fn create_task(&self, task: DownloadTask) -> Result<(), EngineError>;
    async fn inspect(&self, task_id: Uuid) -> Result<DownloadTask, EngineError>;
    async fn pause(&self, task_id: Uuid) -> Result<(), EngineError>;
    async fn resume(&self, task_id: Uuid) -> Result<(), EngineError>;
    /// Assign the download-rate budget for a task. Queue schedulers call this
    /// before resuming a queued task; zero removes the queue-assigned limit.
    async fn set_task_rate_limit(&self, task_id: Uuid, rate_bps: u64) -> Result<(), EngineError>;
    /// Return the currently assigned queue rate, or zero when unlimited.
    async fn task_rate_limit(&self, task_id: Uuid) -> Result<u64, EngineError>;
    async fn cancel(&self, task_id: Uuid) -> Result<(), EngineError>;
    async fn shutdown(&self) -> Result<(), EngineError>;
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum EngineError {
    #[error("protocol {0} has no registered engine")]
    UnsupportedProtocol(DownloadProtocol),
    #[error("download task {0} was not found")]
    TaskNotFound(Uuid),
    #[error("download task is in an invalid state for this operation")]
    InvalidState,
    #[error("engine shutdown failed: {0}")]
    Shutdown(String),
    #[error("engine error: {0}")]
    Internal(String),
}

#[derive(Debug, Error, Eq, PartialEq)]
#[error("an engine for protocol {0} is already registered")]
pub struct EngineRegistryError(pub DownloadProtocol);

/// Protocol-to-engine registry. Phase 1 has no network engine registrations;
/// future crates can register implementations without changing the UI.
#[derive(Default)]
pub struct EngineRegistry {
    engines: HashMap<DownloadProtocol, Arc<dyn DownloadEngine>>,
}

impl EngineRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, engine: Arc<dyn DownloadEngine>) -> Result<(), EngineRegistryError> {
        let protocol = engine.protocol();
        if self.engines.contains_key(&protocol) {
            return Err(EngineRegistryError(protocol));
        }
        self.engines.insert(protocol, engine);
        Ok(())
    }

    pub fn get(&self, protocol: DownloadProtocol) -> Option<Arc<dyn DownloadEngine>> {
        self.engines.get(&protocol).cloned()
    }

    pub fn len(&self) -> usize {
        self.engines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.engines.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_starts_without_fake_engines() {
        let registry = EngineRegistry::new();
        assert!(registry.is_empty());
        assert!(registry.get(DownloadProtocol::Http).is_none());
    }
}
