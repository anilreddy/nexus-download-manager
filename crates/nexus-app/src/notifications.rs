use nexus_core::{NotificationCategory, NotificationPreferences, Timestamp};
use nexus_platform::NotificationSink;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::{Mutex, RwLock};

/// Applies Phase 4 preferences and cooldowns before delegating to the
/// platform notification port. The sink determines whether this is a native
/// notification or the tracing fallback.
pub struct NotificationService {
    sink: Arc<dyn NotificationSink>,
    preferences: RwLock<NotificationPreferences>,
    last_shown: Mutex<HashMap<NotificationCategory, u64>>,
}

impl NotificationService {
    pub fn new(
        sink: Arc<dyn NotificationSink>,
        preferences: NotificationPreferences,
    ) -> Self {
        Self {
            sink,
            preferences: RwLock::new(preferences),
            last_shown: Mutex::new(HashMap::new()),
        }
    }

    pub async fn set_preferences(&self, preferences: NotificationPreferences) {
        *self.preferences.write().await = preferences;
    }

    pub async fn show(&self, category: NotificationCategory, title: &str, message: &str) {
        let preferences = (*self.preferences.read().await).clone();
        if !preferences.allows(category) {
            return;
        }
        let now = Timestamp::now().as_unix_millis();
        let mut last_shown = self.last_shown.lock().await;
        if last_shown.get(&category).is_some_and(|previous| {
            now.saturating_sub(*previous) < preferences.cooldown_ms
        }) {
            return;
        }
        last_shown.insert(category, now);
        drop(last_shown);
        self.sink.show(title, message).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RecordingSink {
        messages: std::sync::Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl NotificationSink for RecordingSink {
        async fn show(&self, title: &str, message: &str) {
            self.messages
                .lock()
                .unwrap()
                .push(format!("{title}: {message}"));
        }
    }

    #[tokio::test]
    async fn preferences_and_cooldown_gate_delivery() {
        let sink = Arc::new(RecordingSink::default());
        let service = NotificationService::new(
            sink.clone(),
            NotificationPreferences {
                cooldown_ms: 60_000,
                ..NotificationPreferences::default()
            },
        );
        service
            .show(
                NotificationCategory::DownloadCompleted,
                "Completed",
                "file.zip",
            )
            .await;
        service
            .show(
                NotificationCategory::DownloadCompleted,
                "Completed",
                "file.zip",
            )
            .await;
        assert_eq!(sink.messages.lock().unwrap().len(), 1);

        service
            .set_preferences(NotificationPreferences {
                download_completed: false,
                ..NotificationPreferences::default()
            })
            .await;
        service
            .show(
                NotificationCategory::DownloadCompleted,
                "Completed",
                "file.zip",
            )
            .await;
        assert_eq!(sink.messages.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn zero_cooldown_allows_repeated_categories() {
        let sink = Arc::new(RecordingSink::default());
        let service = NotificationService::new(
            sink.clone(),
            NotificationPreferences {
                cooldown_ms: 0,
                ..NotificationPreferences::default()
            },
        );
        for _ in 0..2 {
            service
                .show(
                    NotificationCategory::DownloadFailed,
                    "Failed",
                    "file.zip",
                )
                .await;
        }
        assert_eq!(sink.messages.lock().unwrap().len(), 2);
    }
}
