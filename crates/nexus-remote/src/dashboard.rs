use axum::{
    Router,
    response::{Html, IntoResponse, Response},
    routing::get,
};

pub const DASHBOARD_HTML: &str = include_str!("dashboard/index.html");
pub const DASHBOARD_JS: &str = include_str!("dashboard/app.js");
pub const DASHBOARD_CSS: &str = include_str!("dashboard/style.css");

pub fn dashboard_router() -> Router {
    Router::new()
        .route("/dashboard", get(index))
        .route("/dashboard/", get(index))
        .route("/dashboard/app.js", get(javascript))
        .route("/dashboard/style.css", get(styles))
}

async fn index() -> Html<&'static str> {
    Html(DASHBOARD_HTML)
}

async fn javascript() -> Response {
    (
        [("content-type", "text/javascript; charset=utf-8")],
        DASHBOARD_JS,
    )
        .into_response()
}

async fn styles() -> Response {
    (
        [("content-type", "text/css; charset=utf-8")],
        DASHBOARD_CSS,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    #[tokio::test]
    async fn dashboard_is_local_and_has_no_external_assets() {
        let response = dashboard_router()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/dashboard")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert!(DASHBOARD_HTML.contains("NEXUS"));
        assert!(!DASHBOARD_HTML.contains("https://"));
        assert!(!DASHBOARD_JS.contains("http://"));
    }
}
