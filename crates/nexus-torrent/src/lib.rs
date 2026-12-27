//! BitTorrent protocol identification for NEXUS Phase 1.
//!
//! Magnet resolution, trackers, DHT, peers, and piece verification are
//! intentionally absent. A future engine implements the core engine contract.

#![forbid(unsafe_code)]

use nexus_core::DownloadProtocol;

pub const PROTOCOL: DownloadProtocol = DownloadProtocol::BitTorrent;

pub fn identifies(source_uri: &str) -> bool {
    DownloadProtocol::from_source_uri(source_uri) == Some(DownloadProtocol::BitTorrent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_magnet_sources_only() {
        assert!(identifies("magnet:?xt=urn:btih:abcdef"));
        assert!(!identifies("https://example.com/file.torrent"));
    }
}
