use async_trait::async_trait;

/// Notification port for future native integrations. Phase 1 uses structured
/// logs rather than claiming an OS notification integration is validated.
#[async_trait]
pub trait NotificationSink: Send + Sync {
    async fn show(&self, title: &str, message: &str);
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TracingNotificationSink;

#[async_trait]
impl NotificationSink for TracingNotificationSink {
    async fn show(&self, title: &str, message: &str) {
        tracing::info!(target: "nexus::notification", title, message, "notification requested");
    }
}
