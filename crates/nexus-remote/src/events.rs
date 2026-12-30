use nexus_core::{DownloadStatus, Timestamp};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::{broadcast, watch};
use uuid::Uuid;

pub const DEFAULT_EVENT_CAPACITY: usize = 256;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagementEvent {
    pub id: u64,
    pub task_id: Option<Uuid>,
    pub kind: String,
    pub occurred_at: Timestamp,
    pub status: Option<DownloadStatus>,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
}

impl ManagementEvent {
    pub fn new(
        task_id: Option<Uuid>,
        kind: impl Into<String>,
        status: Option<DownloadStatus>,
        download_speed_bps: u64,
        upload_speed_bps: u64,
    ) -> Self {
        Self {
            id: 0,
            task_id,
            kind: kind.into(),
            occurred_at: Timestamp::now(),
            status,
            download_speed_bps,
            upload_speed_bps,
        }
    }

    pub fn resync() -> Self {
        Self {
            id: 0,
            task_id: None,
            kind: "resync".to_owned(),
            occurred_at: Timestamp::now(),
            status: None,
            download_speed_bps: 0,
            upload_speed_bps: 0,
        }
    }
}

struct EventHistory {
    events: VecDeque<ManagementEvent>,
    capacity: usize,
}

/// A bounded fan-out hub. Each subscriber has a bounded Tokio broadcast queue;
/// a bounded history supports reconnection without retaining unbounded data.
#[derive(Clone)]
pub struct EventHub {
    sender: broadcast::Sender<ManagementEvent>,
    history: Arc<Mutex<EventHistory>>,
    next_id: Arc<AtomicU64>,
    shutdown: watch::Sender<bool>,
}

impl EventHub {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        let (sender, _) = broadcast::channel(capacity);
        Self {
            sender,
            history: Arc::new(Mutex::new(EventHistory {
                events: VecDeque::with_capacity(capacity),
                capacity,
            })),
            next_id: Arc::new(AtomicU64::new(1)),
            shutdown: watch::channel(false).0,
        }
    }

    pub fn with_default_capacity() -> Self {
        Self::new(DEFAULT_EVENT_CAPACITY)
    }

    /// Reopen a hub when the optional service is restarted. Event IDs remain
    /// monotonic so clients never mistake a new service for an old stream.
    pub fn reopen(&self) {
        self.shutdown.send_replace(false);
        let mut history = self
            .history
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        history.events.clear();
    }

    pub fn close(&self) {
        self.shutdown.send_replace(true);
    }

    pub fn is_closed(&self) -> bool {
        *self.shutdown.borrow()
    }

    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn publish(&self, mut event: ManagementEvent) -> bool {
        if self.is_closed() {
            return false;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        event.id = id;
        {
            let mut history = self
                .history
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if history.events.len() == history.capacity {
                history.events.pop_front();
            }
            history.events.push_back(event.clone());
        }
        // No receivers is normal when the dashboard is disconnected.
        let _ = self.sender.send(event);
        true
    }

    /// Return replayable events and a live receiver. `last_id = 0` requests only
    /// live events; a reconnecting client can supply its last received ID.
    pub fn subscribe_after(
        &self,
        last_id: u64,
    ) -> (Vec<ManagementEvent>, broadcast::Receiver<ManagementEvent>) {
        let replay = {
            let history = self
                .history
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            history
                .events
                .iter()
                .filter(|event| event.id > last_id)
                .cloned()
                .collect()
        };
        (replay, self.sender.subscribe())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn history_is_bounded_and_reconnection_replays_recent_events() {
        let hub = EventHub::new(2);
        for index in 0..4 {
            hub.publish(ManagementEvent::new(
                Some(Uuid::nil()),
                format!("progress-{index}"),
                None,
                0,
                0,
            ));
        }
        let (replay, mut receiver) = hub.subscribe_after(2);
        assert_eq!(replay.len(), 2);
        assert_eq!(replay[0].id, 3);
        assert!(receiver.try_recv().is_err());
        hub.publish(ManagementEvent::new(None, "status", None, 0, 0));
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn closing_stops_publication_and_can_be_reopened() {
        let hub = EventHub::with_default_capacity();
        hub.close();
        assert!(!hub.publish(ManagementEvent::resync()));
        hub.reopen();
        assert!(hub.publish(ManagementEvent::resync()));
    }
}
