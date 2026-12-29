use crate::{
    api::{ApiState, api_router},
    auth::{AuthError, RemoteConnection, load_or_create_token},
    events::EventHub,
    types::{ManagementHandler, ServiceStatus},
};
use axum::Router;
use nexus_core::RemoteManagementSettings;
use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};
use thiserror::Error;
use tokio::{net::TcpListener, sync::watch};

#[derive(Debug, Error)]
pub enum RemoteError {
    #[error("remote management is disabled")]
    Disabled,
    #[error("invalid remote management configuration: {0}")]
    InvalidConfiguration(String),
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error("remote management I/O failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Owns configuration for the optional management listener. Constructing this
/// value does not open a socket; `bind` is the explicit start operation.
pub struct RemoteService {
    handler: Arc<dyn ManagementHandler>,
    settings: RemoteManagementSettings,
    token_path: PathBuf,
    events: EventHub,
}

impl RemoteService {
    pub fn new(
        handler: Arc<dyn ManagementHandler>,
        settings: RemoteManagementSettings,
        token_path: PathBuf,
        events: EventHub,
    ) -> Self {
        Self {
            handler,
            settings,
            token_path,
            events,
        }
    }

    pub fn settings(&self) -> &RemoteManagementSettings {
        &self.settings
    }

    /// Build an API router without opening a listener. This is useful for
    /// deterministic contract tests and embedders that provide their own
    /// transport lifecycle.
    pub fn router(&self, token: String) -> Router {
        self.router_with_status(token, ServiceStatus::Running)
    }

    fn router_with_status(&self, token: String, status: ServiceStatus) -> Router {
        let state = Arc::new(ApiState::new(
            self.handler.clone(),
            token,
            self.settings.clone(),
            status,
            self.events.clone(),
        ));
        api_router(state)
    }

    /// Validate and bind the configured interface. The default configuration
    /// is disabled and loopback-only; non-loopback binding requires both an
    /// enabled service and `allow_non_loopback = true`.
    pub async fn bind(self) -> Result<RunningRemoteService, RemoteError> {
        if !self.settings.enabled {
            return Err(RemoteError::Disabled);
        }
        self.settings
            .validate()
            .map_err(|error| RemoteError::InvalidConfiguration(error.to_string()))?;
        let ip = self
            .settings
            .listen_address
            .parse::<IpAddr>()
            .map_err(|_| {
                RemoteError::InvalidConfiguration("listen address is not an IP literal".to_owned())
            })?;
        let token = load_or_create_token(&self.token_path)?;
        let listener = TcpListener::bind((ip, self.settings.port)).await?;
        let address = listener.local_addr()?;
        self.events.reopen();
        let router = self.router_with_status(token.clone(), ServiceStatus::Running);
        Ok(RunningRemoteService {
            address,
            token,
            listener,
            router,
            events: self.events,
        })
    }
}

pub struct RunningRemoteService {
    pub address: SocketAddr,
    pub token: String,
    listener: TcpListener,
    router: Router,
    events: EventHub,
}

impl RunningRemoteService {
    pub fn connection(&self) -> Result<RemoteConnection, AuthError> {
        RemoteConnection::new(self.token.clone(), self.address)
    }

    /// Serve until the independent shutdown signal fires. Closing the event
    /// hub releases SSE streams so graceful shutdown cannot wait on them.
    pub async fn serve(self, mut shutdown: watch::Receiver<bool>) -> Result<(), RemoteError> {
        let events = self.events.clone();
        let result = axum::serve(
            self.listener,
            self.router
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            if !*shutdown.borrow() {
                let _ = shutdown.changed().await;
            }
            events.close();
        })
        .await;
        self.events.close();
        result.map_err(RemoteError::Io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ManagementError, StatisticsView};
    use async_trait::async_trait;
    use nexus_core::{DownloadTask, RemoteManagementSettings};
    use uuid::Uuid;

    struct Handler;

    #[async_trait]
    impl ManagementHandler for Handler {
        async fn list_downloads(&self) -> Result<Vec<DownloadTask>, ManagementError> {
            Ok(Vec::new())
        }
        async fn get_download(&self, _id: Uuid) -> Result<DownloadTask, ManagementError> {
            Err(ManagementError::NotFound)
        }
        async fn create_download(
            &self,
            _request: crate::types::ValidatedDownloadRequest,
        ) -> Result<(DownloadTask, bool), ManagementError> {
            Err(ManagementError::Failed)
        }
        async fn pause_download(&self, _id: Uuid) -> Result<(), ManagementError> {
            Ok(())
        }
        async fn resume_download(&self, _id: Uuid) -> Result<(), ManagementError> {
            Ok(())
        }
        async fn cancel_download(&self, _id: Uuid) -> Result<(), ManagementError> {
            Ok(())
        }
        async fn statistics(&self) -> Result<StatisticsView, ManagementError> {
            Ok(StatisticsView::from_tasks(&[]))
        }
    }

    #[tokio::test]
    async fn disabled_service_does_not_bind() {
        let directory = tempfile::tempdir().unwrap();
        let service = RemoteService::new(
            Arc::new(Handler),
            RemoteManagementSettings::default(),
            directory.path().join("token"),
            EventHub::with_default_capacity(),
        );
        assert!(matches!(service.bind().await, Err(RemoteError::Disabled)));
    }

    #[tokio::test]
    async fn non_loopback_requires_explicit_approval() {
        let directory = tempfile::tempdir().unwrap();
        let settings = RemoteManagementSettings {
            enabled: true,
            listen_address: "0.0.0.0".to_owned(),
            port: 0,
            allow_non_loopback: false,
        };
        let service = RemoteService::new(
            Arc::new(Handler),
            settings,
            directory.path().join("token"),
            EventHub::with_default_capacity(),
        );
        assert!(matches!(
            service.bind().await,
            Err(RemoteError::InvalidConfiguration(_))
        ));
    }

    #[tokio::test]
    async fn loopback_bind_is_available_and_connection_is_redacted() {
        let directory = tempfile::tempdir().unwrap();
        let settings = RemoteManagementSettings {
            enabled: true,
            ..RemoteManagementSettings::default()
        };
        let service = RemoteService::new(
            Arc::new(Handler),
            settings,
            directory.path().join("token"),
            EventHub::with_default_capacity(),
        );
        let running = service.bind().await.unwrap();
        assert!(running.address.ip().is_loopback());
        let connection = running.connection().unwrap();
        assert!(!format!("{connection:?}").contains(&running.token));
    }
}
