use async_trait::async_trait;

/// Notification port used by the application. Implementations may deliver to
/// the operating system or provide a structured logging fallback.
#[async_trait]
pub trait NotificationSink: Send + Sync {
    async fn show(&self, title: &str, message: &str);
}

/// Deliver notifications through the operating system's notification API.
/// `notify-rust` selects the platform implementation (freedesktop on Linux,
/// UserNotifications on macOS, and WinRT on Windows).
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeNotificationSink;

#[async_trait]
impl NotificationSink for NativeNotificationSink {
    async fn show(&self, title: &str, message: &str) {
        let notification_title = title.to_owned();
        let notification_message = message.to_owned();
        // Notification backends can block while talking to a desktop service.
        // Keep that work off the async worker thread and retain the tracing
        // fallback as an observable diagnostic when no desktop is available.
        let result = tokio::task::spawn_blocking(move || {
            notify_rust::Notification::new()
                .summary(&notification_title)
                .body(&notification_message)
                .show()
        })
        .await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(error = %error, "native notification could not be delivered");
                tracing::info!(target: "nexus::notification", title, message, "notification requested");
            }
            Err(error) => {
                tracing::warn!(error = %error, "native notification task failed");
                tracing::info!(target: "nexus::notification", title, message, "notification requested");
            }
        }
    }
}

/// Structured logging fallback for tests and environments without a desktop.
#[derive(Clone, Copy, Debug, Default)]
pub struct TracingNotificationSink;

#[async_trait]
impl NotificationSink for TracingNotificationSink {
    async fn show(&self, title: &str, message: &str) {
        tracing::info!(target: "nexus::notification", title, message, "notification requested");
    }
}
