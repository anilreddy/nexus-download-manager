//! HTTP/HTTPS download engine for BloodFlow Phase 2.
//!
//! The engine implements `nexus_core::DownloadEngine`: single-stream and
//! segmented transfers, pause/resume/cancel, retry with backoff, and
//! persistence-backed recovery. TLS validation is never disabled and
//! remote input is treated as untrusted throughout.

#![forbid(unsafe_code)]

pub mod adaptive;
pub mod client;
pub mod engine;
pub mod filename;
pub mod limiter;
pub mod range;
pub mod url;

use nexus_core::DownloadProtocol;

pub const PROTOCOL: DownloadProtocol = DownloadProtocol::Http;
pub const SECURE_PROTOCOL: DownloadProtocol = DownloadProtocol::Https;

pub use client::{HttpClient, HttpError, Probe, build_client, probe, probe_with_policy};
pub use engine::{HttpEngine, HttpEngineConfig};
pub use limiter::{SharedLimiter, TokenBucket};
pub use url::{
    is_public_address, redacted_url, redirect_is_safe, validate_url, validate_url_strict,
};

pub fn identifies(source_uri: &str) -> bool {
    matches!(
        DownloadProtocol::from_source_uri(source_uri),
        Some(DownloadProtocol::Http | DownloadProtocol::Https)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_only_http_sources() {
        assert!(identifies("https://example.com/file"));
        assert!(identifies("http://example.com/file"));
        assert!(!identifies("magnet:?xt=urn:btih:abcdef"));
    }
}
