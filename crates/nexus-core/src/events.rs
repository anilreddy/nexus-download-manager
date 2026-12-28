use crate::models::{DownloadStatus, TaskError, Timestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::mpsc;
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EngineEvent {
    pub task_id: Uuid,
    pub kind: EngineEventKind,
    pub occurred_at: Timestamp,
}

impl EngineEvent {
    pub fn new(task_id: Uuid, kind: EngineEventKind) -> Self {
        Self {
            task_id,
            kind,
            occurred_at: Timestamp::now(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum EngineEventKind {
    Progress {
        downloaded_bytes: u64,
        total_size: u64,
        /// Recent throughput in bytes/second, 0 when not yet measurable.
        #[serde(default)]
        speed_bps: u64,
        /// Estimated seconds remaining at the current rate, if known.
        #[serde(default)]
        eta_seconds: Option<u64>,
    },
    StatusChanged {
        status: DownloadStatus,
    },
    Error {
        error: TaskError,
    },
    Completed,
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
#[error("engine event channel is closed")]
pub struct EngineEventError;

/// Sending half of a bounded, event-driven engine channel. Cloning this value
/// clones a sender, not the queue or its capacity.
#[derive(Clone, Debug)]
pub struct EventBus {
    sender: mpsc::Sender<EngineEvent>,
}

#[derive(Debug)]
pub struct EventBusReceiver {
    receiver: mpsc::Receiver<EngineEvent>,
}

pub fn bounded_event_channel(capacity: usize) -> (EventBus, EventBusReceiver) {
    let (sender, receiver) = mpsc::channel(capacity.max(1));
    (EventBus { sender }, EventBusReceiver { receiver })
}

impl EventBus {
    pub async fn emit(&self, event: EngineEvent) -> Result<(), EngineEventError> {
        self.sender.send(event).await.map_err(|_| EngineEventError)
    }

    pub fn try_emit(&self, event: EngineEvent) -> Result<(), EngineEventError> {
        self.sender.try_send(event).map_err(|_| EngineEventError)
    }

    pub fn is_closed(&self) -> bool {
        self.sender.is_closed()
    }
}

impl EventBusReceiver {
    pub async fn recv(&mut self) -> Option<EngineEvent> {
        self.receiver.recv().await
    }

    pub fn close(&mut self) {
        self.receiver.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bounded_channel_delivers_typed_events() {
        let (bus, mut receiver) = bounded_event_channel(1);
        let id = Uuid::nil();
        bus.emit(EngineEvent::new(id, EngineEventKind::Completed))
            .await
            .unwrap();
        let event = receiver.recv().await.unwrap();
        assert_eq!(event.task_id, id);
        assert_eq!(event.kind, EngineEventKind::Completed);
    }

    #[test]
    fn progress_events_carry_speed_and_eta() {
        let event = EngineEvent::new(
            Uuid::nil(),
            EngineEventKind::Progress {
                downloaded_bytes: 10,
                total_size: 100,
                speed_bps: 5,
                eta_seconds: Some(18),
            },
        );
        assert!(matches!(
            event.kind,
            EngineEventKind::Progress {
                speed_bps: 5,
                eta_seconds: Some(18),
                ..
            }
        ));
    }
}
