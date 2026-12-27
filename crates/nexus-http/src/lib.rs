//! HTTP protocol identification for NEXUS Phase 1.
//!
//! No HTTP client, range-request, or transfer implementation is included.
//! A future engine implements `nexus_core::DownloadEngine` in this crate and
//! registers it with `EngineRegistry`.

#![forbid(unsafe_code)]

use nexus_core::DownloadProtocol;

pub const PROTOCOL: DownloadProtocol = DownloadProtocol::Http;
pub const SECURE_PROTOCOL: DownloadProtocol = DownloadProtocol::Https;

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
