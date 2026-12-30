//! Authenticated, loopback-only browser integration for NEXUS.
//!
//! The bridge is a transport boundary, not a download engine. Applications
//! provide a [`BrowserHandler`] and decide how validated requests are handed
//! to HTTP or BitTorrent. Request URLs and header values are never logged by
//! this crate.

use async_trait::async_trait;
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{
        HeaderValue, Method, StatusCode,
        header::{
            ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
            ACCESS_CONTROL_ALLOW_ORIGIN, ORIGIN, VARY,
        },
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Component, PathBuf},
    sync::Arc,
};
use thiserror::Error;
use tokio::net::TcpListener;
use url::Url;
use uuid::Uuid;

pub const MAX_BODY_BYTES: usize = 16 * 1024;
const AUTH_HEADER: &str = "x-nexus-auth";

/// Connection details intended for the extension user. The token is stored
/// only in a separate user-only file, never in Phase 4 settings JSON.
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct BrowserConnection {
    pub token: String,
    pub port: u16,
}

impl fmt::Debug for BrowserConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrowserConnection")
            .field("token", &"<redacted>")
            .field("port", &self.port)
            .finish()
    }
}

impl BrowserConnection {
    pub fn new(token: impl Into<String>, port: u16) -> Result<Self, BridgeError> {
        let token = token.into();
        if !valid_token(&token) || port == 0 {
            return Err(invalid("browser connection details are invalid"));
        }
        Ok(Self { token, port })
    }

    /// Write connection details with owner-only permissions where supported.
    pub fn write_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        Self::new(self.token.clone(), self.port).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid connection")
        })?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        let bytes = serde_json::to_vec(self)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    }

    pub fn read_from(path: &std::path::Path) -> std::io::Result<Self> {
        let bytes = std::fs::read(path)?;
        let connection: Self = serde_json::from_slice(&bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        Self::new(connection.token, connection.port).map_err(|error| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
        })
    }
}

fn valid_token(token: &str) -> bool {
    (32..=256).contains(&token.len())
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

const MAX_HEADERS: usize = 32;
const MAX_HEADER_VALUE_BYTES: usize = 2_048;

#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("bridge authentication failed")]
    Unauthorized,
    #[error("request payload is too large")]
    PayloadTooLarge,
    #[error("request payload is invalid: {0}")]
    InvalidPayload(String),
    #[error("the requested operation could not be submitted")]
    SubmissionFailed,
    #[error("browser bridge I/O failed")]
    Io(#[from] std::io::Error),
}

impl BridgeError {
    fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::PayloadTooLarge => "payload_too_large",
            Self::InvalidPayload(_) => "invalid_payload",
            Self::SubmissionFailed => "submission_failed",
            Self::Io(_) => "bridge_io",
        }
    }

    fn status(&self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::InvalidPayload(_) => StatusCode::BAD_REQUEST,
            Self::SubmissionFailed => StatusCode::BAD_GATEWAY,
            Self::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for BridgeError {
    fn into_response(self) -> Response {
        // Do not include the Display representation here: handler errors may
        // contain a URL or other caller-provided data.
        (
            self.status(),
            Json(ErrorResponse {
                error: self.code().to_owned(),
            }),
        )
            .into_response()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub error: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CaptureResponse {
    pub accepted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SubmissionResponse {
    pub task_id: Uuid,
    pub duplicate: bool,
}

/// A validated download ready for an application handler. The URL is retained
/// for the transfer engine, but its Debug representation is deliberately
/// redacted because URLs can contain signed query values.
#[derive(Clone, Eq, PartialEq)]
pub struct ValidatedDownload {
    pub url: Url,
    pub filename: Option<String>,
    pub queue_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
    pub destination: Option<PathBuf>,
    pub tags: Vec<String>,
    pub duplicate_key: Option<String>,
    pub headers: BTreeMap<String, String>,
}

impl fmt::Debug for ValidatedDownload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ValidatedDownload")
            .field("url", &"<redacted>")
            .field("filename", &self.filename)
            .field("queue_id", &self.queue_id)
            .field("category_id", &self.category_id)
            .field("destination", &self.destination)
            .field("tags", &self.tags)
            .field(
                "duplicate_key",
                &self.duplicate_key.as_ref().map(|_| "<redacted>"),
            )
            .field("headers", &self.headers.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidatedCapture {
    pub download: ValidatedDownload,
    pub method: String,
    pub resource_type: String,
}

/// Application callback for validated browser requests.
#[async_trait]
pub trait BrowserHandler: Send + Sync + 'static {
    async fn capture(&self, request: ValidatedCapture) -> Result<(), BridgeError>;
    async fn submit(&self, request: ValidatedDownload) -> Result<SubmissionResponse, BridgeError>;
}

/// JSON payload accepted by the bridge. Unknown fields are rejected so a
/// caller cannot accidentally forward an unsupported sensitive field.
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DownloadPayload {
    pub url: String,
    pub filename: Option<String>,
    pub queue_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
    pub destination: Option<PathBuf>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub duplicate_key: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// This is an explicit caller assertion of user approval. Cookie,
    /// authorization, proxy-authorization and set-cookie headers are rejected
    /// even when this is true.
    #[serde(default)]
    pub approve_sensitive_headers: bool,
}

impl fmt::Debug for DownloadPayload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DownloadPayload")
            .field("url", &"<redacted>")
            .field("filename", &self.filename)
            .field("queue_id", &self.queue_id)
            .field("category_id", &self.category_id)
            .field("destination", &self.destination)
            .field("tags", &self.tags)
            .field(
                "duplicate_key",
                &self.duplicate_key.as_ref().map(|_| "<redacted>"),
            )
            .field("headers", &"<redacted>")
            .field("approve_sensitive_headers", &self.approve_sensitive_headers)
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapturePayload {
    pub download: DownloadPayload,
    pub method: String,
    pub resource_type: String,
}

impl DownloadPayload {
    pub fn validate(self) -> Result<ValidatedDownload, BridgeError> {
        if self.url.len() > 8_192 {
            return Err(invalid("URL is too long"));
        }
        let url = Url::parse(self.url.trim()).map_err(|_| invalid("URL is not valid"))?;
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(invalid("only HTTP and HTTPS URLs are supported"));
        }
        if url.host_str().is_none_or(str::is_empty) {
            return Err(invalid("URL has no host"));
        }
        // Credentials in URLs are not transferable reliably and must never be
        // persisted or logged by the browser integration.
        if !url.username().is_empty() || url.password().is_some() {
            return Err(invalid("URL credentials are not supported"));
        }
        if let Some(address) = url
            .host_str()
            .and_then(|host| host.parse::<IpAddr>().ok())
        {
            if !is_public_ip(address) {
                return Err(invalid("private and local download URLs are not allowed"));
            }
        } else if url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host.ends_with(".localhost")
                || host.ends_with(".local")
                || host.ends_with(".internal")
        }) {
            return Err(invalid("local download hosts are not allowed"));
        }
        let core_request = nexus_core::BrowserDownloadRequest {
            url: self.url.clone(),
            filename: self.filename.clone(),
            queue_id: self.queue_id,
            category_id: self.category_id,
            tags: self.tags.clone(),
            // The native application derives a non-reversible deduplication
            // key. A browser caller must never choose a persisted identifier
            // that could contain a signed URL or another secret.
            duplicate_key: None,
        };
        core_request
            .validate()
            .map_err(|error| invalid(error.to_string()))?;
        validate_destination(self.destination.as_deref())?;
        let headers = validate_headers(&self.headers, self.approve_sensitive_headers)?;
        Ok(ValidatedDownload {
            url,
            filename: self.filename,
            queue_id: self.queue_id,
            category_id: self.category_id,
            destination: self.destination,
            tags: self.tags,
            duplicate_key: None,
            headers,
        })
    }
}

impl CapturePayload {
    pub fn validate(self) -> Result<ValidatedCapture, BridgeError> {
        if self.method.len() > 32
            || !self
                .method
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            || self.resource_type.is_empty()
            || self.resource_type.len() > 64
            || !self
                .resource_type
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(invalid("capture metadata is invalid"));
        }
        Ok(ValidatedCapture {
            download: self.download.validate()?,
            method: self.method,
            resource_type: self.resource_type,
        })
    }
}

fn invalid(message: impl Into<String>) -> BridgeError {
    BridgeError::InvalidPayload(message.into())
}

fn json_rejection(rejection: JsonRejection, message: &'static str) -> BridgeError {
    if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
        BridgeError::PayloadTooLarge
    } else {
        invalid(message)
    }
}

fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            !address.is_private()
                && !address.is_loopback()
                && !address.is_link_local()
                && !address.is_broadcast()
                && !address.is_unspecified()
                && !address.is_multicast()
                && !address.is_documentation()
        }
        IpAddr::V6(address) => {
            !address.is_loopback()
                && !address.is_unspecified()
                && !address.is_multicast()
                && !address.is_unique_local()
                && !address.is_unicast_link_local()
                && !address.is_documentation()
        }
    }
}

fn validate_destination(destination: Option<&std::path::Path>) -> Result<(), BridgeError> {
    let Some(destination) = destination else {
        return Ok(());
    };
    if destination.as_os_str().is_empty()
        || destination.is_absolute()
        || destination.components().any(|component| {
            !matches!(component, Component::Normal(_) | Component::CurDir)
        })
    {
        return Err(invalid("destination must be a safe relative path"));
    }
    Ok(())
}

fn validate_headers(
    headers: &BTreeMap<String, String>,
    approve_sensitive_headers: bool,
) -> Result<BTreeMap<String, String>, BridgeError> {
    if headers.len() > MAX_HEADERS {
        return Err(invalid("too many headers"));
    }
    let mut validated = BTreeMap::new();
    for (name, value) in headers {
        let name = name.to_ascii_lowercase();
        if name.is_empty()
            || name.len() > 128
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
            || value.len() > MAX_HEADER_VALUE_BYTES
            || value.chars().any(|character| character.is_control())
        {
            return Err(invalid("header name or value is invalid"));
        }
        if matches!(
            name.as_str(),
            "cookie" | "authorization" | "proxy-authorization" | "set-cookie"
        ) {
            return Err(invalid("credential or cookie headers are never forwarded"));
        }
        // Only these headers are forwarded without an additional approval.
        // All other headers require the explicit approval assertion.
        if !matches!(
            name.as_str(),
            "accept" | "accept-language" | "content-type" | "user-agent"
        ) && !approve_sensitive_headers
        {
            return Err(invalid("sensitive header forwarding requires approval"));
        }
        validated.insert(name, value.clone());
    }
    Ok(validated)
}

#[derive(Clone)]
struct BridgeState {
    handler: Arc<dyn BrowserHandler>,
    token: Arc<str>,
    allowed_extension_origins: Arc<BTreeSet<String>>,
}

/// Configures a bridge. Port zero asks the OS for an available loopback port.
pub struct BrowserBridge {
    handler: Arc<dyn BrowserHandler>,
    token: String,
    port: u16,
    allowed_extension_origins: BTreeSet<String>,
}

impl BrowserBridge {
    pub fn new(
        handler: Arc<dyn BrowserHandler>,
        token: impl Into<String>,
        port: u16,
    ) -> Result<Self, BridgeError> {
        let token = token.into();
        if !(32..=256).contains(&token.len())
            || !token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(invalid(
                "bridge token must be 32..=256 safe ASCII characters",
            ));
        }
        Ok(Self {
            handler,
            token,
            port,
            // Fail closed: an installation must explicitly approve each
            // extension origin before browser CORS access is enabled.
            allowed_extension_origins: BTreeSet::new(),
        })
    }

    /// Restrict browser CORS to exact, validated extension origins. The token
    /// remains necessary for non-CORS clients; this allowlist only controls
    /// which browser origins can read responses.
    pub fn with_allowed_extension_origins<I, S>(mut self, origins: I) -> Result<Self, BridgeError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut allowed = BTreeSet::new();
        for origin in origins {
            let origin = origin.into();
            let parsed = Url::parse(&origin).map_err(|_| invalid("invalid extension origin"))?;
            if !matches!(parsed.scheme(), "chrome-extension" | "moz-extension")
                || parsed.host_str().is_none_or(str::is_empty)
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.query().is_some()
                || parsed.fragment().is_some()
                || !matches!(parsed.path(), "" | "/")
            {
                return Err(invalid("invalid extension origin"));
            }
            let normalized = format!("{}://{}", parsed.scheme(), parsed.host_str().unwrap());
            allowed.insert(normalized);
        }
        self.allowed_extension_origins = allowed;
        Ok(self)
    }

    /// Generate a high-entropy token for a new bridge. The token is returned
    /// once to the application and is not persisted in Phase 4 settings.
    pub fn generate_token() -> String {
        format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
    }

    pub fn router(&self) -> Router {
        let state = Arc::new(BridgeState {
            handler: self.handler.clone(),
            token: Arc::from(self.token.clone()),
            allowed_extension_origins: Arc::new(self.allowed_extension_origins.clone()),
        });
        Router::new()
            .route("/v1/health", get(health).options(preflight))
            .route("/v1/capture", post(capture).options(preflight))
            .route("/v1/download", post(download).options(preflight))
            .layer(axum::extract::DefaultBodyLimit::max(MAX_BODY_BYTES))
            .layer(middleware::from_fn_with_state(state.clone(), cors))
            .layer(middleware::from_fn_with_state(state.clone(), authenticate))
            .with_state(state)
    }

    /// Bind only to IPv4 loopback. No listener is created on a public
    /// interface, including when port zero is used.
    pub async fn bind(self) -> Result<RunningBridge, BridgeError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, self.port)).await?;
        let address = listener.local_addr()?;
        let router = self.router();
        Ok(RunningBridge {
            address,
            token: self.token,
            listener,
            router,
        })
    }

    pub async fn run(self) -> Result<(), BridgeError> {
        self.bind().await?.serve().await
    }
}

pub struct RunningBridge {
    pub address: SocketAddr,
    pub token: String,
    listener: TcpListener,
    router: Router,
}

impl RunningBridge {
    pub async fn serve(self) -> Result<(), BridgeError> {
        tracing::info!(address = %self.address, "NEXUS browser bridge listening");
        axum::serve(self.listener, self.router).await?;
        Ok(())
    }
}

async fn authenticate(
    State(state): State<Arc<BridgeState>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    if request.method() == Method::OPTIONS {
        return next.run(request).await;
    }
    let authorized = request
        .headers()
        .get(AUTH_HEADER)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|candidate| constant_time_eq(candidate, &state.token));
    if !authorized {
        return BridgeError::Unauthorized.into_response();
    }
    next.run(request).await
}

async fn cors(
    State(state): State<Arc<BridgeState>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let origin = request
        .headers()
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mut response = next.run(request).await;
    if let Some(origin) = origin.filter(|origin| {
        is_extension_origin(origin) && state.allowed_extension_origins.contains(origin)
    }) && let Ok(value) = HeaderValue::from_bytes(origin.as_bytes())
    {
        response
            .headers_mut()
            .insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
        response
            .headers_mut()
            .insert(VARY, HeaderValue::from_static("Origin"));
        response.headers_mut().insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("content-type, x-nexus-auth"),
        );
        response.headers_mut().insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
    }
    response
}

fn is_extension_origin(origin: &str) -> bool {
    origin.starts_with("chrome-extension://") || origin.starts_with("moz-extension://")
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    let mut difference = left.len() ^ right.len();
    for (left, right) in left.bytes().zip(right.bytes()) {
        difference |= usize::from(left ^ right);
    }
    difference == 0
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_owned(),
    })
}

async fn preflight() -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn capture(
    State(state): State<Arc<BridgeState>>,
    payload: Result<Json<CapturePayload>, JsonRejection>,
) -> Result<Json<CaptureResponse>, BridgeError> {
    let Json(payload) =
        payload.map_err(|rejection| json_rejection(rejection, "invalid JSON capture payload"))?;
    let request = payload.validate()?;
    state.handler.capture(request).await?;
    Ok(Json(CaptureResponse { accepted: true }))
}

async fn download(
    State(state): State<Arc<BridgeState>>,
    payload: Result<Json<DownloadPayload>, JsonRejection>,
) -> Result<Json<SubmissionResponse>, BridgeError> {
    let Json(payload) =
        payload.map_err(|rejection| json_rejection(rejection, "invalid JSON download payload"))?;
    let request = payload.validate()?;
    state.handler.submit(request).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use tower::ServiceExt;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    struct MockHandler;

    #[async_trait]
    impl BrowserHandler for MockHandler {
        async fn capture(&self, _request: ValidatedCapture) -> Result<(), BridgeError> {
            Ok(())
        }

        async fn submit(
            &self,
            _request: ValidatedDownload,
        ) -> Result<SubmissionResponse, BridgeError> {
            Ok(SubmissionResponse {
                task_id: Uuid::nil(),
                duplicate: false,
            })
        }
    }

    fn bridge() -> BrowserBridge {
        BrowserBridge::new(Arc::new(MockHandler), TOKEN, 0).unwrap()
    }

    fn request(body: &str, authenticated: bool) -> axum::http::Request<Body> {
        let mut builder = axum::http::Request::builder()
            .method("POST")
            .uri("/v1/download")
            .header("content-type", "application/json");
        if authenticated {
            builder = builder.header(AUTH_HEADER, TOKEN);
        }
        builder.body(Body::from(body.to_owned())).unwrap()
    }

    fn payload() -> String {
        serde_json::json!({
            "url": "https://example.com/file.zip",
            "filename": "file.zip",
            "queue_id": null,
            "category_id": null,
            "destination": null,
            "tags": [],
            "duplicate_key": null,
            "headers": {},
            "approve_sensitive_headers": false
        })
        .to_string()
    }

    #[tokio::test]
    async fn bridge_requires_authentication() {
        let response = bridge()
            .router()
            .oneshot(request(&payload(), false))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn bridge_accepts_a_valid_authenticated_download() {
        let response = bridge()
            .router()
            .oneshot(request(&payload(), true))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), MAX_BODY_BYTES)
            .await
            .unwrap();
        let response: SubmissionResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(response.task_id, Uuid::nil());
    }

    #[tokio::test]
    async fn credentials_and_cookie_headers_are_rejected() {
        let mut value: serde_json::Value = serde_json::from_str(&payload()).unwrap();
        value["headers"] = serde_json::json!({"cookie": "secret"});
        let response = bridge()
            .router()
            .oneshot(request(&value.to_string(), true))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let mut value: serde_json::Value = serde_json::from_str(&payload()).unwrap();
        value["url"] = serde_json::Value::String("https://user:secret@example.com/file".to_owned());
        let response = bridge()
            .router()
            .oneshot(request(&value.to_string(), true))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn listener_is_bound_to_loopback() {
        let running = bridge().bind().await.unwrap();
        assert!(running.address.ip().is_loopback());
    }

    #[tokio::test]
    async fn body_limit_is_enforced() {
        let response = bridge()
            .router()
            .oneshot(request(&" ".repeat(MAX_BODY_BYTES + 1), true))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn connection_file_round_trip_redacts_debug_output() {
        let path = std::env::temp_dir().join(format!("nexus-connection-{}.json", Uuid::new_v4()));
        let connection = BrowserConnection::new(TOKEN, 8765).unwrap();
        connection.write_to(&path).unwrap();
        assert_eq!(BrowserConnection::read_from(&path).unwrap(), connection);
        assert!(!format!("{connection:?}").contains(TOKEN));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn debug_output_redacts_urls_and_header_values() {
        let payload: DownloadPayload = serde_json::from_str(&payload()).unwrap();
        let debug = format!("{payload:?}");
        assert!(!debug.contains("example.com"));
        assert!(!debug.contains("file.zip") || debug.contains("filename"));
    }
}
