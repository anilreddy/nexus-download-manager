use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use thiserror::Error;

/// Protocols understood by the domain model. Engine implementations are
/// registered separately and are not implied by this enum.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum DownloadProtocol {
    #[serde(rename = "http")]
    Http,
    #[serde(rename = "https")]
    Https,
    #[serde(rename = "bittorrent")]
    BitTorrent,
}

impl DownloadProtocol {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::BitTorrent => "bittorrent",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Http => "HTTP",
            Self::Https => "HTTPS",
            Self::BitTorrent => "BitTorrent",
        }
    }

    /// Infer a protocol from a source URI without performing network I/O.
    /// This is deliberately a small metadata validator, not a URL resolver.
    pub fn from_source_uri(source: &str) -> Option<Self> {
        let source = source.trim().to_ascii_lowercase();
        if let Some(rest) = source.strip_prefix("https://") {
            valid_web_authority(rest).then_some(Self::Https)
        } else if let Some(rest) = source.strip_prefix("http://") {
            valid_web_authority(rest).then_some(Self::Http)
        } else if valid_magnet_source(&source) {
            Some(Self::BitTorrent)
        } else {
            None
        }
    }
}

fn valid_web_authority(rest: &str) -> bool {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !authority.is_empty() && !authority.contains('@') && !authority.chars().any(char::is_whitespace)
}

fn valid_magnet_source(source: &str) -> bool {
    let Some(query) = source.strip_prefix("magnet:?") else {
        return false;
    };
    query.split('&').any(|parameter| {
        parameter
            .strip_prefix("xt=")
            .and_then(|value| value.strip_prefix("urn:btih:"))
            .is_some_and(|hash| !hash.is_empty() && !hash.chars().any(char::is_whitespace))
    })
}

impl fmt::Display for DownloadProtocol {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("unsupported download protocol `{0}`")]
pub struct ProtocolParseError(pub String);

impl FromStr for DownloadProtocol {
    type Err = ProtocolParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "http" => Ok(Self::Http),
            "https" => Ok(Self::Https),
            "bittorrent" | "bit_torrent" | "torrent" => Ok(Self::BitTorrent),
            other => Err(ProtocolParseError(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_serialization_is_stable() {
        assert_eq!(
            serde_json::to_string(&DownloadProtocol::BitTorrent).unwrap(),
            "\"bittorrent\""
        );
        assert!(
            serde_json::from_str::<DownloadProtocol>("\"bit_torrent\"").is_err(),
            "the serialized wire format must remain explicit"
        );
    }

    #[test]
    fn source_protocol_detection_does_not_use_network() {
        assert_eq!(
            DownloadProtocol::from_source_uri(" HTTPS://example.com/file "),
            Some(DownloadProtocol::Https)
        );
        assert_eq!(
            DownloadProtocol::from_source_uri("magnet:?xt=urn:btih:abcdef"),
            Some(DownloadProtocol::BitTorrent)
        );
        assert_eq!(DownloadProtocol::from_source_uri("file:///tmp/a"), None);
        assert_eq!(DownloadProtocol::from_source_uri("https://"), None);
        assert_eq!(
            DownloadProtocol::from_source_uri("https://exa mple.com"),
            None
        );
        assert_eq!(DownloadProtocol::from_source_uri("magnet:?xt="), None);
        assert_eq!(
            DownloadProtocol::from_source_uri("magnet:?dn=example&xt=urn:btih:abcdef"),
            Some(DownloadProtocol::BitTorrent)
        );
    }
}
