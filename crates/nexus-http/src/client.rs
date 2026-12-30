//! HTTP client construction and resource probing.
//!
//! TLS validation is never disabled. Redirects are limited and an
//! https→http downgrade is refused. The client is built once per engine
//! and shared by every download.

use crate::range::ContentRangeError;
use crate::url::{redacted_url, redirect_is_safe, validate_url};
use nexus_core::DownloadsConfig;
use reqwest::{Client, Method, redirect::Policy};
use std::time::Duration;
use thiserror::Error;
use url::Url;

pub const DEFAULT_USER_AGENT: &str =
    concat!("NEXUS/", env!("CARGO_PKG_VERSION"), " (Download Manager)");

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum HttpError {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("HTTP {status} for {url}")]
    HttpStatus { status: u16, url: String },
    #[error("server rejected an additional connection with HTTP {status} for {url}")]
    ConnectionRejected { status: u16, url: String },
    #[error("redirect refused: {0}")]
    Redirect(String),
    #[error("server does not support the requested range")]
    RangeNotSupported,
    #[error("invalid Content-Range: {0}")]
    InvalidContentRange(String),
    #[error("download was cancelled")]
    Cancelled,
    #[error("download was paused")]
    Paused,
    #[error("I/O error: {0}")]
    Io(String),
    #[error("remote resource changed since the download started")]
    ResourceChanged,
    #[error("downloaded size {downloaded} does not match expected size {expected}")]
    SizeMismatch { downloaded: u64, expected: u64 },
    #[error("download integrity check failed: {0}")]
    Integrity(String),
    #[error("invalid download state: {0}")]
    InvalidState(String),
}

impl HttpError {
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Network(_) => true,
            Self::HttpStatus { status, .. } => {
                nexus_core::RetryPolicy::is_retryable_status(*status)
            }
            Self::ConnectionRejected { .. } => true,
            Self::ResourceChanged => true,
            Self::Io(_) => true,
            _ => false,
        }
    }

    pub fn to_task_error(&self) -> nexus_core::TaskError {
        let code = match self {
            Self::InvalidUrl(_) => "invalid_url",
            Self::Network(_) => "network",
            Self::HttpStatus { .. } => "http_status",
            Self::ConnectionRejected { .. } => "connection_rejected",
            Self::Redirect(_) => "redirect",
            Self::RangeNotSupported => "range_not_supported",
            Self::InvalidContentRange(_) => "invalid_content_range",
            Self::Cancelled => "cancelled",
            Self::Paused => "paused",
            Self::Io(_) => "io",
            Self::ResourceChanged => "resource_changed",
            Self::SizeMismatch { .. } => "size_mismatch",
            Self::Integrity(_) => "integrity_mismatch",
            Self::InvalidState(_) => "invalid_state",
        };
        nexus_core::TaskError::new(code, self.to_string())
    }
}

impl From<ContentRangeError> for HttpError {
    fn from(error: ContentRangeError) -> Self {
        Self::InvalidContentRange(error.to_string())
    }
}

/// What probing learned about a remote resource.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub total_size: Option<u64>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub accept_ranges: bool,
    pub content_md5: Option<String>,
    /// Optional server-provided SHA-256 hex digest (`X-Checksum-Sha256`).
    pub expected_sha256: Option<String>,
    pub filename: Option<String>,
    pub final_url: Url,
}

impl Default for Probe {
    fn default() -> Self {
        Self {
            total_size: None,
            etag: None,
            last_modified: None,
            accept_ranges: false,
            content_md5: None,
            expected_sha256: None,
            filename: None,
            final_url: Url::parse("http://localhost/").expect("placeholder URL is valid"),
        }
    }
}

/// Convert a reqwest error into a deliberately non-sensitive diagnostic.
/// Reqwest's display text can contain the complete request URL, including a
/// signed query string, so it must not be persisted or rendered verbatim.
pub(crate) fn network_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "request timed out".to_owned()
    } else if error.is_connect() {
        "connection failed".to_owned()
    } else if error.is_redirect() {
        "redirect failed".to_owned()
    } else if error.is_body() {
        "response body failed".to_owned()
    } else {
        "network request failed".to_owned()
    }
}

pub fn build_client(config: &DownloadsConfig) -> Result<Client, HttpError> {
    let max_redirects = usize::from(config.max_redirects);
    let builder = Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .connect_timeout(Duration::from_secs(config.connect_timeout_secs.max(1)))
        .timeout(Duration::from_secs(config.request_timeout_secs.max(1)))
        .redirect(Policy::custom(move |attempt| {
            if attempt.previous().len() >= max_redirects {
                return attempt.error("too many redirects");
            }
            let from = attempt.previous().last().cloned();
            match from {
                Some(from) if !redirect_is_safe(&from, attempt.url()) => {
                    attempt.error("unsafe redirect")
                }
                _ => attempt.follow(),
            }
        }));
    builder
        .build()
        .map_err(|error| HttpError::Network(network_error(&error)))
}

/// Probe a URL with HEAD, falling back to a ranged GET when HEAD is not
/// supported. Never downloads the body.
pub async fn probe(client: &Client, raw_url: &str) -> Result<Probe, HttpError> {
    let url = validate_url(raw_url).map_err(|error| HttpError::InvalidUrl(error.to_string()))?;
    let response = client
        .request(Method::HEAD, url.clone())
        .send()
        .await
        .map_err(|error| HttpError::Network(network_error(&error)))?;
    let status = response.status();
    if status.is_success() {
        return Ok(probe_from_response(response));
    }
    if status.as_u16() == 405 || status.as_u16() == 501 {
        return probe_with_ranged_get(client, &url).await;
    }
    if status.is_client_error() || status.is_server_error() {
        return Err(HttpError::HttpStatus {
            status: status.as_u16(),
            url: redacted_url(&url),
        });
    }
    Err(HttpError::HttpStatus {
        status: status.as_u16(),
        url: redacted_url(&url),
    })
}

async fn probe_with_ranged_get(client: &Client, url: &Url) -> Result<Probe, HttpError> {
    let response = client
        .get(url.clone())
        .header("Range", "bytes=0-0")
        .send()
        .await
        .map_err(|error| HttpError::Network(network_error(&error)))?;
    let status = response.status();
    if status.is_success() || status.as_u16() == 206 {
        return Ok(probe_from_response(response));
    }
    Err(HttpError::HttpStatus {
        status: status.as_u16(),
        url: redacted_url(url),
    })
}

fn probe_from_response(response: reqwest::Response) -> Probe {
    let headers = response.headers();
    let content_length = headers
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    let content_range = headers
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| crate::range::parse_content_range(value).ok());
    let total_size = content_range
        .and_then(|range| range.total)
        .or(content_length);
    let accept_ranges = headers
        .get(reqwest::header::ACCEPT_RANGES)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("bytes"));
    let etag = headers
        .get(reqwest::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let last_modified = headers
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let content_md5 = headers
        .get("content-md5")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let expected_sha256 = headers
        .get("x-checksum-sha256")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let filename = headers
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| crate::filename::parse_content_disposition(Some(value)))
        .or_else(|| crate::filename::filename_from_url(response.url()));
    Probe {
        total_size,
        etag,
        last_modified,
        accept_ranges,
        content_md5,
        expected_sha256,
        filename,
        final_url: response.url().clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_builds_with_defaults() {
        let config = DownloadsConfig::default();
        assert!(build_client(&config).is_ok());
    }

    #[test]
    fn error_classification() {
        assert!(HttpError::Network("x".into()).is_retryable());
        assert!(
            HttpError::HttpStatus {
                status: 503,
                url: "https://example.com".into()
            }
            .is_retryable()
        );
        assert!(
            !HttpError::HttpStatus {
                status: 404,
                url: "https://example.com".into()
            }
            .is_retryable()
        );
        assert!(!HttpError::Cancelled.is_retryable());
    }
}
