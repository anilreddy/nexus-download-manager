//! HTTP client construction, destination enforcement and resource probing.
//!
//! TLS validation is never disabled. Strict requests pin validated DNS
//! answers while retaining the original hostname for TLS and HTTP Host
//! headers. Redirects are followed manually so every target receives the same
//! scheme, credential and destination-address checks.

use crate::range::ContentRangeError;
use crate::url::{is_public_address, redirect_is_safe, validate_url, validate_url_strict};
use nexus_core::DownloadsConfig;
use reqwest::{
    Client, ClientBuilder, Method, Request, Response,
    dns::{Addrs, Name, Resolve, Resolving},
    header::{HeaderName, HeaderValue, LOCATION},
    redirect::Policy,
};
use std::{fmt::Display, net::SocketAddr, sync::Arc, time::Duration};
use thiserror::Error;
use url::Url;

pub const DEFAULT_USER_AGENT: &str =
    concat!("BloodFlow/", env!("CARGO_PKG_VERSION"), " (Download Manager)");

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

/// A sanitized transport failure. Policy errors never include the request URL,
/// which may contain signed query parameters or userinfo credentials.
#[derive(Debug)]
pub enum ClientError {
    Reqwest(reqwest::Error),
    Policy(String),
    Redirect(String),
}

impl ClientError {
    pub(crate) fn is_connect(&self) -> bool {
        matches!(self, Self::Reqwest(error) if error.is_connect())
    }

    pub(crate) fn into_http_error(self) -> HttpError {
        match self {
            Self::Reqwest(error) => HttpError::Network(network_error(&error)),
            Self::Policy(message) => HttpError::InvalidUrl(message),
            Self::Redirect(message) => HttpError::Redirect(message),
        }
    }
}

impl Display for ClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reqwest(error) => formatter.write_str(&network_error(error)),
            Self::Policy(message) | Self::Redirect(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<reqwest::Error> for ClientError {
    fn from(error: reqwest::Error) -> Self {
        Self::Reqwest(error)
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

type DnsBoxError = Box<dyn std::error::Error + Send + Sync>;

fn validate_dns_answer(addresses: &[SocketAddr]) -> Result<(), std::io::Error> {
    if addresses.is_empty()
        || addresses
            .iter()
            .any(|address| !is_public_address(address.ip()))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "destination resolves to a private or local network address",
        ));
    }
    Ok(())
}

/// Resolve through the system resolver and reject the entire answer if any
/// address is outside the public untrusted-download boundary. Reqwest uses
/// these exact addresses for the connection, so a later DNS rebinding cannot
/// silently fall back to a private answer.
struct PublicDnsResolver;

impl Resolve for PublicDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_ascii_lowercase();
        Box::pin(async move {
            if nexus_core::is_local_hostname(&host) {
                return Err(DnsBoxError::from(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "local destination hostname is not allowed",
                )));
            }
            let addresses = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|error| -> DnsBoxError { Box::new(error) })?
                .map(|mut address| {
                    address.set_port(0);
                    address
                })
                .collect::<Vec<SocketAddr>>();
            validate_dns_answer(&addresses).map_err(|error| -> DnsBoxError { Box::new(error) })?;
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

fn client_builder(config: &DownloadsConfig) -> ClientBuilder {
    Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .connect_timeout(Duration::from_secs(config.connect_timeout_secs.max(1)))
        .timeout(Duration::from_secs(config.request_timeout_secs.max(1)))
        // Redirects are handled by HttpClient so DNS and credential policy can
        // be applied to every hop rather than only to the initial URL.
        .redirect(Policy::none())
}

/// Cloneable HTTP transport used by the engine and probe helpers.
#[derive(Clone)]
pub struct HttpClient {
    config: DownloadsConfig,
    client: Client,
    strict_client: Client,
}

impl HttpClient {
    pub fn get(&self, url: impl reqwest::IntoUrl) -> RequestBuilder {
        self.request(Method::GET, url)
    }

    pub fn request(&self, method: Method, url: impl reqwest::IntoUrl) -> RequestBuilder {
        self.request_with_policy(method, url, false)
    }

    pub fn get_with_policy(&self, url: impl reqwest::IntoUrl, strict: bool) -> RequestBuilder {
        self.request_with_policy(Method::GET, url, strict)
    }

    pub fn request_with_policy(
        &self,
        method: Method,
        url: impl reqwest::IntoUrl,
        strict: bool,
    ) -> RequestBuilder {
        RequestBuilder {
            client: self.clone(),
            inner: self.client.request(method, url),
            strict,
        }
    }

    async fn send_request(&self, request: Request, strict: bool) -> Result<Response, ClientError> {
        let max_redirects = usize::from(self.config.max_redirects);
        let mut request = request;
        let mut redirect_count = 0_usize;
        loop {
            let current_url = request.url().clone();
            if strict {
                validate_url_strict(current_url.as_str())
                    .map_err(|error| ClientError::Policy(error.to_string()))?;
            } else {
                validate_url(current_url.as_str())
                    .map_err(|error| ClientError::Policy(error.to_string()))?;
            }
            let client = if strict {
                self.strict_client.clone()
            } else {
                self.client.clone()
            };
            let method = request.method().clone();
            let headers = request.headers().clone();
            let response = client
                .execute(request)
                .await
                .map_err(ClientError::Reqwest)?;
            let status = response.status();
            if !matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            if redirect_count >= max_redirects {
                return Err(ClientError::Redirect("too many redirects".to_owned()));
            }
            let Some(location) = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
            else {
                return Ok(response);
            };
            let next_url = current_url
                .join(&location)
                .map_err(|_| ClientError::Redirect("invalid redirect target".to_owned()))?;
            if !redirect_is_safe(&current_url, &next_url) {
                return Err(ClientError::Redirect("unsafe redirect".to_owned()));
            }
            if strict {
                validate_url_strict(next_url.as_str())
                    .map_err(|error| ClientError::Policy(error.to_string()))?;
            } else {
                validate_url(next_url.as_str())
                    .map_err(|error| ClientError::Policy(error.to_string()))?;
            }
            let mut next_headers = headers;
            if !same_origin(&current_url, &next_url) {
                next_headers.remove(reqwest::header::AUTHORIZATION);
                next_headers.remove(reqwest::header::COOKIE);
                next_headers.remove(reqwest::header::PROXY_AUTHORIZATION);
                // A cached Host header would address the old virtual host even
                // though the connection and URL now use the redirect target.
                next_headers.remove(reqwest::header::HOST);
            }
            let next_method = if status.as_u16() == 303 && method != Method::HEAD {
                Method::GET
            } else {
                method
            };
            let mut next_request = Request::new(next_method, next_url);
            *next_request.headers_mut() = next_headers;
            request = next_request;
            redirect_count += 1;
        }
    }
}

/// Request builder that carries the trust policy through to transport send.
pub struct RequestBuilder {
    client: HttpClient,
    inner: reqwest::RequestBuilder,
    strict: bool,
}

impl RequestBuilder {
    pub fn header<K, V>(mut self, key: K, value: V) -> Self
    where
        HeaderName: TryFrom<K>,
        <HeaderName as TryFrom<K>>::Error: Into<http::Error>,
        HeaderValue: TryFrom<V>,
        <HeaderValue as TryFrom<V>>::Error: Into<http::Error>,
    {
        self.inner = self.inner.header(key, value);
        self
    }

    pub fn basic_auth<U, P>(mut self, username: U, password: Option<P>) -> Self
    where
        U: Display,
        P: Display,
    {
        self.inner = self.inner.basic_auth(username, password);
        self
    }

    pub async fn send(self) -> Result<Response, ClientError> {
        let request = self.inner.build().map_err(ClientError::Reqwest)?;
        if request.body().is_some() {
            return Err(ClientError::Policy(
                "request bodies are not supported by this transport".to_owned(),
            ));
        }
        self.client.send_request(request, self.strict).await
    }
}

pub fn build_client(config: &DownloadsConfig) -> Result<HttpClient, HttpError> {
    let client = client_builder(config)
        .build()
        .map_err(|error| HttpError::Network(network_error(&error)))?;
    let strict_client = client_builder(config)
        // A proxy would resolve the destination itself, bypassing the
        // validated direct-DNS path. Strict downloads always connect directly.
        .no_proxy()
        .dns_resolver(Arc::new(PublicDnsResolver))
        .build()
        .map_err(|error| HttpError::Network(network_error(&error)))?;
    Ok(HttpClient {
        config: config.clone(),
        client,
        strict_client,
    })
}

/// Probe a URL with HEAD, falling back to a ranged GET when HEAD is not
/// supported. This compatibility entry point permits explicit local desktop
/// destinations; use `probe_with_policy` for untrusted input.
pub async fn probe(client: &HttpClient, raw_url: &str) -> Result<Probe, HttpError> {
    probe_with_policy(client, raw_url, false).await
}

pub async fn probe_with_policy(
    client: &HttpClient,
    raw_url: &str,
    strict: bool,
) -> Result<Probe, HttpError> {
    let url = if strict {
        validate_url_strict(raw_url)
    } else {
        validate_url(raw_url)
    }
    .map_err(|error| HttpError::InvalidUrl(error.to_string()))?;
    let response = client
        .request_with_policy(Method::HEAD, url.clone(), strict)
        .send()
        .await
        .map_err(ClientError::into_http_error)?;
    let status = response.status();
    if status.is_success() {
        return Ok(probe_from_response(response));
    }
    if status.as_u16() == 405 || status.as_u16() == 501 {
        return probe_with_ranged_get(client, &url, strict).await;
    }
    Err(HttpError::HttpStatus {
        status: status.as_u16(),
        url: crate::url::redacted_url(&url),
    })
}

async fn probe_with_ranged_get(
    client: &HttpClient,
    url: &Url,
    strict: bool,
) -> Result<Probe, HttpError> {
    let response = client
        .get_with_policy(url.clone(), strict)
        .header("Range", "bytes=0-0")
        .send()
        .await
        .map_err(ClientError::into_http_error)?;
    let status = response.status();
    if status.is_success() || status.as_u16() == 206 {
        return Ok(probe_from_response(response));
    }
    Err(HttpError::HttpStatus {
        status: status.as_u16(),
        url: crate::url::redacted_url(url),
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

fn same_origin(from: &Url, to: &Url) -> bool {
    from.scheme() == to.scheme()
        && from.host_str().is_some_and(|host| {
            to.host_str()
                .is_some_and(|other| host.eq_ignore_ascii_case(other))
        })
        && from.port_or_known_default() == to.port_or_known_default()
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
    fn dns_answer_rejects_empty_and_mixed_public_private_results() {
        let public: SocketAddr = "8.8.8.8:0".parse().unwrap();
        let private: SocketAddr = "127.0.0.1:0".parse().unwrap();
        assert!(validate_dns_answer(&[]).is_err());
        assert!(validate_dns_answer(&[public, private]).is_err());
        assert!(validate_dns_answer(&[public]).is_ok());
    }

    #[tokio::test]
    async fn dns_resolver_rejects_local_hostnames() {
        let result = PublicDnsResolver
            .resolve("localhost".parse().unwrap())
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn strict_transport_rejects_loopback_literals_before_connecting() {
        let client = build_client(&DownloadsConfig::default()).unwrap();
        for url in [
            "http://127.0.0.1:9/file",
            "http://[::1]:9/file",
            "http://[::ffff:127.0.0.1]:9/file",
        ] {
            let result = client.get_with_policy(url, true).send().await;
            assert!(
                matches!(result, Err(ClientError::Policy(_))),
                "strict transport accepted {url}"
            );
        }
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
