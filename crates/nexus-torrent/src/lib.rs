//! BitTorrent v1 support for BloodFlow.
//!
//! The crate combines strict source/metainfo validation, safe filesystem
//! storage, and an asynchronous adapter around the maintained `librqbit`
//! tracker, DHT, peer-wire, piece-verification, and upload engine. HTTP and
//! HTTPS downloads remain implemented independently in `nexus-http`.

#![forbid(unsafe_code)]

pub mod engine;
pub mod source;
pub mod storage;

pub use engine::{TorrentEngine, TorrentEngineError};
pub use source::{
    MAX_METAINFO_BYTES, MagnetSource, ParsedMetainfo, SourceError, TorrentSource, parse_metainfo,
    parse_metainfo_with_policy, parse_source, parse_source_with_policy, read_source_bytes,
    read_source_bytes_with_policy, validate_source_policy,
};
pub use storage::{NexusFilesystemStorage, NexusStorageFactory};

use nexus_core::DownloadProtocol;

pub const PROTOCOL: DownloadProtocol = DownloadProtocol::BitTorrent;

/// Identify a BitTorrent source without performing network I/O. Full source
/// validation is available through [`parse_source`].
pub fn identifies(source_uri: &str) -> bool {
    DownloadProtocol::from_source_uri(source_uri) == Some(DownloadProtocol::BitTorrent)
        || parse_source(source_uri).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_magnet_and_torrent_sources() {
        assert!(identifies("magnet:?xt=urn:btih:abcdef"));
        assert!(identifies("https://example.com/file.torrent"));
        assert!(!identifies("https://example.com/file.zip"));
    }
}
