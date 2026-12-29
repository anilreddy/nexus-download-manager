use crate::{
    auth::{AUTH_HEADER, constant_time_eq},
    events::{EventHub, ManagementEvent},
    rate_limit::RateLimiter,
    transfer::{RemoteBackupImportPlan, decode_backup},
    types::{
        BackupApplyResponse, BackupDownloadPreview, BackupPreviewResponse, CreatedDownload,
        DownloadList, DownloadView, ExtensionListResponse, MAX_BODY_BYTES, MAX_DOWNLOADS_PER_PAGE,
        ManagementError, ManagementHandler, OperationResponse, RuleAuditResponse, ServiceStatus,
        SettingsView, StatisticsView,
    },
};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{
        ConnectInfo, DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{
        HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN, VARY},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use nexus_core::{
    DownloadStatus, MAX_REMOTE_BACKUP_BYTES, MAX_REMOTE_BACKUP_DOWNLOADS, MAX_REMOTE_RULES,
    RemoteBackup, RemoteManagementSettings, RemoteRule,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    net::SocketAddr,
    sync::Arc,
    time::Instant,
};
use uuid::Uuid;

const MAX_RULES_BODY_BYTES: usize = 128 * 1024;
const MAX_PENDING_IMPORTS: usize = 16;
const MAX_AUDIT_PAGE: usize = 500;

#[derive(Clone)]
pub(crate) struct ApiState {
    pub handler: Arc<dyn ManagementHandler>,
    pub token: Arc<str>,
    pub settings: RemoteManagementSettings,
    pub status: ServiceStatus,
    pub started_at: Instant,
    pub events: EventHub,
    pub rate_limiter: RateLimiter,
    pending_imports: Arc<tokio::sync::Mutex<HashMap<Uuid, RemoteBackupImportPlan>>>,
}

impl ApiState {
    pub fn new(
        handler: Arc<dyn ManagementHandler>,
        token: String,
        settings: RemoteManagementSettings,
        status: ServiceStatus,
        events: EventHub,
    ) -> Self {
        Self {
            handler,
            token: Arc::from(token),
            settings,
            status,
            started_at: Instant::now(),
            events,
            rate_limiter: RateLimiter::with_defaults(),
            pending_imports: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub error: ErrorDetail,
}

#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    Forbidden,
    PayloadTooLarge,
    Invalid(String),
    RateLimited,
    Management(ManagementError),
}

impl ApiError {
    fn detail(&self) -> ErrorDetail {
        let (code, message) = match self {
            Self::Unauthorized => ("unauthorized", "authentication is required".to_owned()),
            Self::Forbidden => (
                "forbidden",
                "cross-origin browser access is not allowed".to_owned(),
            ),
            Self::PayloadTooLarge => ("payload_too_large", "request body is too large".to_owned()),
            Self::Invalid(message) => ("invalid_request", message.clone()),
            Self::RateLimited => ("rate_limited", "too many requests; retry later".to_owned()),
            Self::Management(error) => (error.code(), error.public_message()),
        };
        ErrorDetail {
            code: code.to_owned(),
            message,
        }
    }

    fn status(&self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Invalid(_) => StatusCode::BAD_REQUEST,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::Management(error) => error.status(),
        }
    }
}

impl From<ManagementError> for ApiError {
    fn from(error: ManagementError) -> Self {
        Self::Management(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        let body = ErrorResponse {
            error: self.detail(),
        };
        (status, Json(body)).into_response()
    }
}

fn json_rejection(rejection: JsonRejection) -> ApiError {
    if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::PayloadTooLarge
    } else {
        ApiError::Invalid("invalid JSON request body".to_owned())
    }
}

fn query_rejection(_rejection: QueryRejection) -> ApiError {
    ApiError::Invalid("invalid query parameters".to_owned())
}

pub(crate) fn api_router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route(
            "/api/v1/downloads",
            get(list_downloads).post(create_download),
        )
        .route("/api/v1/downloads/{id}", get(get_download))
        .route("/api/v1/downloads/{id}/pause", post(pause_download))
        .route("/api/v1/downloads/{id}/resume", post(resume_download))
        .route("/api/v1/downloads/{id}/cancel", post(cancel_download))
        .route("/api/v1/statistics", get(statistics))
        .route("/api/v1/settings", get(settings))
        .route("/api/v1/backup", get(export_backup))
        .route(
            "/api/v1/backup/import/preview",
            post(preview_backup_import).layer(DefaultBodyLimit::max(MAX_REMOTE_BACKUP_BYTES)),
        )
        .route("/api/v1/backup/import/apply", post(apply_backup_import))
        .route(
            "/api/v1/rules",
            get(list_rules)
                .put(save_rules)
                .layer(DefaultBodyLimit::max(MAX_RULES_BODY_BYTES)),
        )
        .route("/api/v1/rules/audit", get(list_rule_audit))
        .route("/api/v1/extensions", get(list_extensions))
        .route("/api/v1/events", get(events))
        .route("/api/v1/openapi.json", get(openapi))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(state.clone(), rate_limit))
        .layer(middleware::from_fn_with_state(state.clone(), authenticate))
        .layer(middleware::from_fn(origin_guard))
        .with_state(state)
}

async fn authenticate(
    State(state): State<Arc<ApiState>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let candidate = request
        .headers()
        .get(AUTH_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .or_else(|| {
            request
                .headers()
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("Bearer "))
                .map(str::to_owned)
        });
    let authorized = candidate
        .as_deref()
        .is_some_and(|candidate| constant_time_eq(candidate, &state.token));
    if !authorized {
        return ApiError::Unauthorized.into_response();
    }
    next.run(request).await
}

/// The API is same-origin only. No permissive CORS header is emitted. Cookie
/// authentication is not used, so the required authentication header also
/// provides CSRF protection; cross-origin browser requests are rejected.
async fn origin_guard(request: axum::extract::Request, next: Next) -> Response {
    if let Some(origin) = request
        .headers()
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
    {
        let host = request
            .headers()
            .get(HOST)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if !same_origin(origin, host) {
            return ApiError::Forbidden.into_response();
        }
    }
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(VARY, HeaderValue::from_static("Origin"));
    response
}

fn same_origin(origin: &str, host: &str) -> bool {
    let Ok(origin) = url::Url::parse(origin) else {
        return false;
    };
    let Ok(expected) = url::Url::parse(&format!("http://{host}")) else {
        return false;
    };
    origin.scheme() == expected.scheme()
        && origin.host_str() == expected.host_str()
        && origin.port_or_known_default() == expected.port_or_known_default()
}

async fn rate_limit(
    State(state): State<Arc<ApiState>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let client = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|address| address.0.ip().to_string())
        .unwrap_or_else(|| "test-client".to_owned());
    if !state.rate_limiter.check(&client) {
        return ApiError::RateLimited.into_response();
    }
    next.run(request).await
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    api_version: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        api_version: "v1",
    })
}

#[derive(Debug, Default, Deserialize)]
struct DownloadQuery {
    status: Option<DownloadStatus>,
    limit: Option<u16>,
    offset: Option<u32>,
}

async fn list_downloads(
    State(state): State<Arc<ApiState>>,
    query: Result<Query<DownloadQuery>, QueryRejection>,
) -> Result<Json<DownloadList>, ApiError> {
    let Query(query) = query.map_err(query_rejection)?;
    let limit = query.limit.unwrap_or(50);
    if limit == 0 || usize::from(limit) > MAX_DOWNLOADS_PER_PAGE {
        return Err(ApiError::Invalid(format!(
            "limit must be between 1 and {MAX_DOWNLOADS_PER_PAGE}"
        )));
    }
    let offset = usize::try_from(query.offset.unwrap_or(0)).unwrap_or(usize::MAX);
    let mut tasks = state.handler.list_downloads().await?;
    if let Some(status) = query.status {
        tasks.retain(|task| task.status == status);
    }
    let total = tasks.len();
    let speeds = state.handler.download_speeds().await?;
    let downloads = tasks
        .iter()
        .skip(offset)
        .take(usize::from(limit))
        .map(|task| {
            let (download, upload) = speeds.get(&task.id).copied().unwrap_or((0, 0));
            DownloadView::from_task(task).with_speeds(download, upload)
        })
        .collect();
    Ok(Json(DownloadList {
        downloads,
        total,
        limit: usize::from(limit),
        offset,
    }))
}

async fn get_download(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<DownloadView>, ApiError> {
    let id = parse_id(&id)?;
    let task = state.handler.get_download(id).await?;
    let speeds = state.handler.download_speeds().await?;
    let (download, upload) = speeds.get(&id).copied().unwrap_or((0, 0));
    Ok(Json(
        DownloadView::from_task(&task).with_speeds(download, upload),
    ))
}

async fn create_download(
    State(state): State<Arc<ApiState>>,
    payload: Result<Json<crate::types::CreateDownloadRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<CreatedDownload>), ApiError> {
    let Json(payload) = payload.map_err(json_rejection)?;
    let request = payload.validate()?;
    let (task, duplicate) = state.handler.create_download(request).await?;
    let speeds = state.handler.download_speeds().await?;
    let (download, upload) = speeds.get(&task.id).copied().unwrap_or((0, 0));
    let status = if duplicate {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((
        status,
        Json(CreatedDownload {
            download: DownloadView::from_task(&task).with_speeds(download, upload),
            duplicate,
        }),
    ))
}

async fn pause_download(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<OperationResponse>, ApiError> {
    state.handler.pause_download(parse_id(&id)?).await?;
    Ok(Json(OperationResponse { ok: true }))
}

async fn resume_download(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<OperationResponse>, ApiError> {
    state.handler.resume_download(parse_id(&id)?).await?;
    Ok(Json(OperationResponse { ok: true }))
}

async fn cancel_download(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<OperationResponse>, ApiError> {
    state.handler.cancel_download(parse_id(&id)?).await?;
    Ok(Json(OperationResponse { ok: true }))
}

#[derive(Debug, Default, Deserialize)]
struct BackupQuery {
    ids: Option<String>,
    include_history: Option<bool>,
}

async fn export_backup(
    State(state): State<Arc<ApiState>>,
    query: Result<Query<BackupQuery>, QueryRejection>,
) -> Result<Json<RemoteBackup>, ApiError> {
    let Query(query) = query.map_err(query_rejection)?;
    let selected = match query.ids.as_deref() {
        Some(value) => {
            if value.is_empty() {
                return Err(ApiError::Invalid("backup ids cannot be empty".to_owned()));
            }
            let mut ids = Vec::new();
            for id in value.split(',') {
                ids.push(Uuid::parse_str(id).map_err(|_| {
                    ApiError::Invalid("backup contains an invalid download id".to_owned())
                })?);
            }
            if ids.len() > MAX_REMOTE_BACKUP_DOWNLOADS {
                return Err(ApiError::Invalid(
                    "backup selection exceeds the download limit".to_owned(),
                ));
            }
            Some(ids)
        }
        None => None,
    };
    let backup = state
        .handler
        .export_backup(selected, query.include_history.unwrap_or(false))
        .await?;
    Ok(Json(backup))
}

async fn preview_backup_import(
    State(state): State<Arc<ApiState>>,
    body: Bytes,
) -> Result<Json<BackupPreviewResponse>, ApiError> {
    let backup = decode_backup(body.as_ref()).map_err(|_| {
        ApiError::Invalid("backup is invalid, unsupported, or too large".to_owned())
    })?;
    let plan = state.handler.preview_backup_import(backup).await?;
    let response = BackupPreviewResponse {
        preview_id: Uuid::new_v4(),
        summary: plan.preview.clone(),
        downloads: plan
            .tasks
            .iter()
            .map(|task| BackupDownloadPreview {
                id: task.id,
                filename: task.filename.clone(),
                protocol: task.protocol,
                status: task.status,
            })
            .collect(),
    };
    let mut pending = state.pending_imports.lock().await;
    if pending.len() >= MAX_PENDING_IMPORTS {
        return Err(ApiError::RateLimited);
    }
    pending.insert(response.preview_id, plan);
    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupApplyRequest {
    preview_id: Uuid,
}

async fn apply_backup_import(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<BackupApplyRequest>,
) -> Result<Json<BackupApplyResponse>, ApiError> {
    let plan = state
        .pending_imports
        .lock()
        .await
        .remove(&request.preview_id)
        .ok_or_else(|| {
            ApiError::Invalid("import preview is missing or was already applied".to_owned())
        })?;
    match state.handler.apply_backup_import(plan.clone()).await {
        Ok(summary) => Ok(Json(BackupApplyResponse { summary })),
        Err(error) => {
            // Keep the exact server-held plan available for a reviewed retry.
            // The application apply operation is atomic, so this is safe after
            // either a validation error or a rolled-back SQLite transaction.
            state
                .pending_imports
                .lock()
                .await
                .insert(request.preview_id, plan);
            Err(error.into())
        }
    }
}

async fn list_rules(
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<RemoteRule>>, ApiError> {
    Ok(Json(state.handler.list_rules().await?))
}

async fn save_rules(
    State(state): State<Arc<ApiState>>,
    Json(rules): Json<Vec<RemoteRule>>,
) -> Result<Json<OperationResponse>, ApiError> {
    if rules.len() > MAX_REMOTE_RULES {
        return Err(ApiError::Invalid(format!(
            "at most {MAX_REMOTE_RULES} rules are supported"
        )));
    }
    let mut ids = HashSet::new();
    for rule in &rules {
        rule.validate()
            .map_err(|error| ApiError::Invalid(error.to_string()))?;
        if !ids.insert(rule.id) {
            return Err(ApiError::Invalid("duplicate rule id".to_owned()));
        }
    }
    state.handler.save_rules(rules).await?;
    Ok(Json(OperationResponse { ok: true }))
}

#[derive(Debug, Default, Deserialize)]
struct RuleAuditQuery {
    task_id: Option<String>,
    limit: Option<u16>,
}

async fn list_rule_audit(
    State(state): State<Arc<ApiState>>,
    query: Result<Query<RuleAuditQuery>, QueryRejection>,
) -> Result<Json<RuleAuditResponse>, ApiError> {
    let Query(query) = query.map_err(query_rejection)?;
    let task_id = query
        .task_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| ApiError::Invalid("audit task id is invalid".to_owned()))?;
    let limit = usize::from(query.limit.unwrap_or(100));
    if limit == 0 || limit > MAX_AUDIT_PAGE {
        return Err(ApiError::Invalid(format!(
            "audit limit must be between 1 and {MAX_AUDIT_PAGE}"
        )));
    }
    let entries = state.handler.list_rule_audit(task_id, limit).await?;
    Ok(Json(RuleAuditResponse { entries }))
}

async fn list_extensions(
    State(state): State<Arc<ApiState>>,
) -> Result<Json<ExtensionListResponse>, ApiError> {
    Ok(Json(ExtensionListResponse {
        extensions: state.handler.list_extensions().await?,
    }))
}

fn parse_id(value: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(value).map_err(|_| ApiError::Invalid("download id is invalid".to_owned()))
}

async fn statistics(State(state): State<Arc<ApiState>>) -> Result<Json<StatisticsView>, ApiError> {
    let mut statistics = state.handler.statistics().await?;
    statistics.service_uptime_seconds = state.started_at.elapsed().as_secs();
    Ok(Json(statistics))
}

async fn settings(State(state): State<Arc<ApiState>>) -> Json<SettingsView> {
    Json(SettingsView::new(&state.settings, state.status))
}

#[derive(Debug, Default, Deserialize)]
struct EventsQuery {
    last_event_id: Option<u64>,
}

async fn events(
    State(state): State<Arc<ApiState>>,
    query: Result<Query<EventsQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(query) = query.map_err(query_rejection)?;
    let (replay, mut receiver) = state
        .events
        .subscribe_after(query.last_event_id.unwrap_or(0));
    let mut shutdown = state.events.subscribe_shutdown();
    let stream = async_stream::stream! {
        for event in replay {
            yield Ok::<Bytes, Infallible>(encode_event(&event));
        }
        loop {
            if *shutdown.borrow() {
                break;
            }
            tokio::select! {
                event = receiver.recv() => {
                    match event {
                        Ok(event) => yield Ok::<Bytes, Infallible>(encode_event(&event)),
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            yield Ok::<Bytes, Infallible>(encode_event(&ManagementEvent::resync()));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = shutdown.changed() => break,
            }
        }
    };
    let mut response = Response::new(Body::from_stream(stream));
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(response)
}

fn encode_event(event: &ManagementEvent) -> Bytes {
    let data = serde_json::to_string(event).unwrap_or_else(|_| "{\"kind\":\"error\"}".to_owned());
    Bytes::from(format!(
        "id: {}\nevent: {}\ndata: {}\n\n",
        event.id, event.kind, data
    ))
}

async fn openapi() -> Response {
    (
        [(
            CONTENT_TYPE,
            "application/vnd.oai.openapi+json; charset=utf-8",
        )],
        include_str!("openapi.json"),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CreateDownloadRequest, ValidatedDownloadRequest};
    use async_trait::async_trait;
    use axum::body::to_bytes;
    use nexus_core::{DownloadProtocol, DownloadTask};
    use std::{collections::HashMap, sync::Mutex};
    use tower::ServiceExt;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    struct MockHandler {
        tasks: Mutex<Vec<DownloadTask>>,
    }

    impl MockHandler {
        fn new() -> Self {
            let task = DownloadTask::new(
                "file.zip",
                "https://example.com/file.zip",
                DownloadProtocol::Https,
                "/tmp",
            )
            .unwrap();
            Self {
                tasks: Mutex::new(vec![task]),
            }
        }
    }

    #[async_trait]
    impl ManagementHandler for MockHandler {
        async fn list_downloads(&self) -> Result<Vec<DownloadTask>, ManagementError> {
            Ok(self.tasks.lock().unwrap().clone())
        }

        async fn get_download(&self, id: Uuid) -> Result<DownloadTask, ManagementError> {
            self.tasks
                .lock()
                .unwrap()
                .iter()
                .find(|task| task.id == id)
                .cloned()
                .ok_or(ManagementError::NotFound)
        }

        async fn create_download(
            &self,
            request: ValidatedDownloadRequest,
        ) -> Result<(DownloadTask, bool), ManagementError> {
            let task = DownloadTask::new(
                request.filename.unwrap_or_else(|| "download".to_owned()),
                request.source,
                request.protocol,
                request.destination.unwrap_or_else(|| "/tmp".into()),
            )
            .map_err(|_| ManagementError::Invalid("invalid task".to_owned()))?;
            self.tasks.lock().unwrap().push(task.clone());
            Ok((task, false))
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

        async fn download_speeds(&self) -> Result<HashMap<Uuid, (u64, u64)>, ManagementError> {
            Ok(HashMap::new())
        }
    }

    fn router() -> Router {
        let settings = RemoteManagementSettings {
            enabled: true,
            ..RemoteManagementSettings::default()
        };
        let state = Arc::new(ApiState::new(
            Arc::new(MockHandler::new()),
            TOKEN.to_owned(),
            settings,
            ServiceStatus::Running,
            EventHub::with_default_capacity(),
        ));
        api_router(state)
    }

    fn request(
        method: &str,
        uri: &str,
        body: &str,
        authenticated: bool,
    ) -> axum::http::Request<Body> {
        let mut builder = axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header(CONTENT_TYPE, "application/json");
        if authenticated {
            builder = builder.header(AUTH_HEADER, TOKEN);
        }
        builder.body(Body::from(body.to_owned())).unwrap()
    }

    #[tokio::test]
    async fn management_endpoints_require_authentication() {
        let response = router()
            .oneshot(request("GET", "/api/v1/downloads", "", false))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn list_returns_a_redacted_versioned_contract() {
        let response = router()
            .oneshot(request("GET", "/api/v1/downloads", "", true))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), MAX_BODY_BYTES)
            .await
            .unwrap();
        let list: DownloadList = serde_json::from_slice(&body).unwrap();
        assert_eq!(list.total, 1);
        assert!(!String::from_utf8_lossy(&body).contains("example.com"));
    }

    #[tokio::test]
    async fn invalid_json_and_oversized_bodies_have_consistent_errors() {
        let response = router()
            .oneshot(request("POST", "/api/v1/downloads", "{", true))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = router()
            .oneshot(request(
                "POST",
                "/api/v1/downloads",
                &" ".repeat(MAX_BODY_BYTES + 1),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn create_validates_before_calling_the_handler() {
        let payload = serde_json::json!({
            "source": "file:///tmp/secret.torrent",
            "filename": null,
            "destination": null,
            "protocol": null
        });
        let response = router()
            .oneshot(request(
                "POST",
                "/api/v1/downloads",
                &payload.to_string(),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn origin_guard_rejects_cross_origin_requests() {
        assert!(same_origin("http://127.0.0.1:8765", "127.0.0.1:8765"));
        assert!(!same_origin("https://attacker.example", "127.0.0.1:8765"));
    }

    #[test]
    fn request_type_remains_available_for_contract_tests() {
        let request = CreateDownloadRequest {
            source: "https://example.com/file.zip".to_owned(),
            filename: None,
            destination: None,
            protocol: None,
        };
        assert!(request.validate().is_ok());
    }
}
