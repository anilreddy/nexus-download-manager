//! BitTorrent source and metainfo validation.
//!
//! Only BitTorrent v1 is accepted by this layer. In particular, a v2 or
//! hybrid magnet/metainfo input is rejected instead of being silently
//! truncated to a v1 info hash. WebSeed `url-list` is also rejected because
//! the selected engine does not implement HTTP web seeds.

use bencode::{BencodeValue, dyn_from_bytes};
use librqbit::{ByteBuf, Magnet, torrent_from_bytes};
use nexus_core::{
    FilePriority, InfoHash, PieceHash, TrackerInfo, TorrentFile, TorrentMetadata,
    TorrentVersion,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use thiserror::Error;
use url::Url;

pub const MAX_METAINFO_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MagnetSource {
    pub uri: String,
    pub info_hash: InfoHash,
    pub trackers: Vec<String>,
    pub name: Option<String>,
    pub only_files: Option<Vec<usize>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TorrentSource {
    Magnet(MagnetSource),
    TorrentUrl(Url),
    TorrentFile(PathBuf),
    TorrentBytes(Vec<u8>),
}

#[derive(Debug, Error)]
pub enum SourceError {
    #[error("invalid BitTorrent source: {0}")]
    InvalidSource(String),
    #[error("BitTorrent v2 and hybrid torrents are not supported by this engine")]
    UnsupportedVersion,
    #[error("BitTorrent WebSeed url-list is not supported by this engine")]
    UnsupportedWebSeed,
    #[error("invalid torrent metainfo: {0}")]
    InvalidMetainfo(String),
    #[error("torrent metainfo exceeds the {0} byte safety limit")]
    MetainfoTooLarge(usize),
    #[error("could not read torrent source: {0}")]
    Io(String),
    #[error("could not fetch torrent metainfo: {0}")]
    Fetch(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedMetainfo {
    pub metadata: TorrentMetadata,
    pub info_hash: InfoHash,
}

/// Parse a magnet, HTTP(S) .torrent URL, file URL, bare v1 hash, or owned
/// metainfo bytes. Network access is deliberately separate from parsing.
pub fn parse_source(source: &str) -> Result<TorrentSource, SourceError> {
    let source = source.trim();
    if source.is_empty() {
        return Err(SourceError::InvalidSource("source is empty".to_owned()));
    }
    if let Some(prefix) = source.get(..7)
        && prefix.eq_ignore_ascii_case("magnet:")
    {
        let normalized = format!("magnet:{}", &source[7..]);
        return parse_magnet(&normalized).map(TorrentSource::Magnet);
    }
    if source.len() == 40 || source.len() == 32 {
        let normalized = format!("magnet:?xt=urn:btih:{source}");
        if let Ok(magnet) = parse_magnet(&normalized) {
            return Ok(TorrentSource::Magnet(magnet));
        }
    }
    let url = Url::parse(source)
        .map_err(|error| SourceError::InvalidSource(error.to_string()))?;
    match url.scheme() {
        "http" | "https" => {
            if !url.path().to_ascii_lowercase().ends_with(".torrent") {
                return Err(SourceError::InvalidSource(
                    "HTTP sources must identify a .torrent file".to_owned(),
                ));
            }
            validate_http_url(&url)?;
            Ok(TorrentSource::TorrentUrl(url))
        }
        "file" => url
            .to_file_path()
            .map(TorrentSource::TorrentFile)
            .map_err(|_| SourceError::InvalidSource("file URL is not a local path".to_owned())),
        _ => Err(SourceError::InvalidSource(format!(
            "unsupported source scheme `{}`",
            url.scheme()
        ))),
    }
}

fn parse_magnet(uri: &str) -> Result<MagnetSource, SourceError> {
    let magnet = Magnet::parse(uri)
        .map_err(|error| SourceError::InvalidSource(error.to_string()))?;
    if magnet.as_id32().is_some() {
        return Err(SourceError::UnsupportedVersion);
    }
    let id = magnet
        .as_id20()
        .ok_or_else(|| SourceError::InvalidSource("magnet has no v1 info hash".to_owned()))?;
    let trackers = magnet
        .trackers
        .iter()
        .map(|tracker| {
            let url = Url::parse(tracker)
                .map_err(|error| SourceError::InvalidSource(error.to_string()))?;
            validate_tracker_url(&url)?;
            Ok(tracker.clone())
        })
        .collect::<Result<Vec<_>, SourceError>>()?;
    Ok(MagnetSource {
        uri: uri.to_owned(),
        info_hash: InfoHash::from_bytes(id.0),
        trackers,
        name: magnet.name,
        only_files: magnet.get_select_only(),
    })
}

fn validate_http_url(url: &Url) -> Result<(), SourceError> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SourceError::InvalidSource(
            "credentials in torrent URLs are not accepted".to_owned(),
        ));
    }
    Ok(())
}

fn validate_tracker_url(url: &Url) -> Result<(), SourceError> {
    if !matches!(url.scheme(), "http" | "https" | "udp") {
        return Err(SourceError::InvalidSource(format!(
            "unsupported tracker scheme `{}`",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SourceError::InvalidSource(
            "credentials in tracker URLs are not accepted".to_owned(),
        ));
    }
    Ok(())
}

/// Fetch or read a non-magnet source with a hard byte limit. The limit is
/// checked both from Content-Length and while accumulating response chunks.
pub async fn read_source_bytes(
    source: &TorrentSource,
    client: &reqwest::Client,
) -> Result<Option<Vec<u8>>, SourceError> {
    match source {
        TorrentSource::Magnet(_) => Ok(None),
        TorrentSource::TorrentBytes(bytes) => {
            if bytes.len() > MAX_METAINFO_BYTES {
                return Err(SourceError::MetainfoTooLarge(MAX_METAINFO_BYTES));
            }
            Ok(Some(bytes.clone()))
        }
        TorrentSource::TorrentFile(path) => {
            let metadata = tokio::fs::metadata(path)
                .await
                .map_err(|error| SourceError::Io(error.to_string()))?;
            if metadata.len() > MAX_METAINFO_BYTES as u64 {
                return Err(SourceError::MetainfoTooLarge(MAX_METAINFO_BYTES));
            }
            let bytes = tokio::fs::read(path)
                .await
                .map_err(|error| SourceError::Io(error.to_string()))?;
            if bytes.len() > MAX_METAINFO_BYTES {
                return Err(SourceError::MetainfoTooLarge(MAX_METAINFO_BYTES));
            }
            Ok(Some(bytes))
        }
        TorrentSource::TorrentUrl(url) => {
            validate_http_url(url)?;
            let mut response = client
                .get(url.clone())
                .send()
                .await
                .map_err(|error| SourceError::Fetch(error.to_string()))?;
            if !response.status().is_success() {
                return Err(SourceError::Fetch(format!(
                    "metainfo server returned {}",
                    response.status()
                )));
            }
            if response
                .content_length()
                .is_some_and(|length| length > MAX_METAINFO_BYTES as u64)
            {
                return Err(SourceError::MetainfoTooLarge(MAX_METAINFO_BYTES));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|error| SourceError::Fetch(error.to_string()))?
            {
                if bytes.len().saturating_add(chunk.len()) > MAX_METAINFO_BYTES {
                    return Err(SourceError::MetainfoTooLarge(MAX_METAINFO_BYTES));
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(Some(bytes))
        }
    }
}

/// Parse and validate v1 metainfo, including the exact info dictionary hash
/// computed by `librqbit` and safe file/piece metadata for NEXUS.
pub fn parse_metainfo(bytes: &[u8]) -> Result<ParsedMetainfo, SourceError> {
    if bytes.is_empty() || bytes.len() > MAX_METAINFO_BYTES {
        return Err(SourceError::InvalidMetainfo(
            "metainfo is empty or exceeds the safety limit".to_owned(),
        ));
    }
    let dynamic: BencodeValue<ByteBuf<'_>> = dyn_from_bytes(bytes)
        .map_err(|error| SourceError::InvalidMetainfo(error.to_string()))?;
    let BencodeValue::Dict(root) = &dynamic else {
        return Err(SourceError::InvalidMetainfo(
            "top-level value is not a dictionary".to_owned(),
        ));
    };
    if dict_get(root, b"piece layers").is_some() {
        return Err(SourceError::UnsupportedVersion);
    }
    if dict_get(root, b"url-list").is_some() {
        return Err(SourceError::UnsupportedWebSeed);
    }
    let info = dict_get(root, b"info")
        .ok_or_else(|| SourceError::InvalidMetainfo("missing info dictionary".to_owned()))?;
    let BencodeValue::Dict(info_dict) = info else {
        return Err(SourceError::InvalidMetainfo(
            "info value is not a dictionary".to_owned(),
        ));
    };
    if dict_get(info_dict, b"meta version").is_some()
        || dict_get(info_dict, b"file tree").is_some()
    {
        return Err(SourceError::UnsupportedVersion);
    }
    let trackers = extract_trackers(root)?;

    let parsed = torrent_from_bytes(bytes)
        .map_err(|error| SourceError::InvalidMetainfo(error.to_string()))?;
    let info_hash = InfoHash::from_bytes(parsed.info_hash.0);
    let validated = parsed
        .info
        .data
        .clone()
        .validate()
        .map_err(|error| SourceError::InvalidMetainfo(error.to_string()))?;
    let name = validated
        .name()
        .map(|name| name.into_owned())
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| SourceError::InvalidMetainfo("torrent has no name".to_owned()))?;
    let piece_bytes = validated.info().pieces.as_ref();
    let (piece_hashes, remainder) = piece_bytes.as_chunks::<20>();
    if !remainder.is_empty()
        || piece_hashes.len() != validated.lengths().total_pieces() as usize
    {
        return Err(SourceError::InvalidMetainfo(
            "piece hash count does not match the declared content length".to_owned(),
        ));
    }
    let pieces = piece_hashes.iter().copied().map(PieceHash::V1).collect();
    let mut files = Vec::new();
    for file in validated.iter_file_details_ext() {
        let path = file.details.filename.to_vec().join("/");
        let selected = !file.details.attrs().padding;
        files.push(TorrentFile {
            path,
            size: file.details.len,
            offset: file.offset,
            priority: FilePriority::Normal,
            selected,
        });
    }
    let metadata = TorrentMetadata {
        info_hash,
        name,
        version: TorrentVersion::V1,
        piece_length: validated.lengths().default_piece_length(),
        pieces,
        files,
        trackers,
        magnet_uri: None,
        total_size: validated.lengths().total_length(),
    };
    metadata
        .validate()
        .map_err(|error| SourceError::InvalidMetainfo(error.to_string()))?;
    Ok(ParsedMetainfo {
        metadata,
        info_hash,
    })
}

fn dict_get<'a, B>(
    dict: &'a HashMap<B, BencodeValue<B>>,
    key: &[u8],
) -> Option<&'a BencodeValue<B>>
where
    B: AsRef<[u8]> + Eq + std::hash::Hash,
{
    dict.iter()
        .find(|(candidate, _)| candidate.as_ref() == key)
        .map(|(_, value)| value)
}

fn extract_trackers<B>(
    root: &HashMap<B, BencodeValue<B>>,
) -> Result<Vec<TrackerInfo>, SourceError>
where
    B: AsRef<[u8]> + Eq + std::hash::Hash,
{
    let mut trackers = Vec::new();
    let mut seen = HashSet::new();
    if let Some(BencodeValue::List(tiers)) = dict_get(root, b"announce-list") {
        for (tier, values) in tiers.iter().enumerate() {
            let BencodeValue::List(urls) = values else {
                continue;
            };
            for url in urls {
                let BencodeValue::Bytes(url) = url else {
                    continue;
                };
                let tier = u32::try_from(tier).map_err(|_| {
                    SourceError::InvalidMetainfo("tracker tier is too large".to_owned())
                })?;
                add_tracker(&mut trackers, &mut seen, url.as_ref(), tier)?;
            }
        }
    }
    if trackers.is_empty()
        && let Some(BencodeValue::Bytes(url)) = dict_get(root, b"announce")
    {
        add_tracker(&mut trackers, &mut seen, url.as_ref(), 0)?;
    }
    Ok(trackers)
}

fn add_tracker(
    trackers: &mut Vec<TrackerInfo>,
    seen: &mut HashSet<String>,
    bytes: &[u8],
    tier: u32,
) -> Result<(), SourceError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| SourceError::InvalidMetainfo(error.to_string()))?;
    let url = Url::parse(text)
        .map_err(|error| SourceError::InvalidMetainfo(error.to_string()))?;
    validate_tracker_url(&url)?;
    if seen.insert(text.to_owned()) {
        trackers.push(TrackerInfo {
            url: text.to_owned(),
            tier,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "cfe1119f124881ca70f7306f32e292194c88c195";

    #[test]
    fn magnet_accepts_v1_hex_and_base32() {
        let hex = parse_source(&format!("magnet:?xt=urn:btih:{HEX}")).unwrap();
        let base32 = parse_source("magnet:?xt=urn:btih:Z7QRDHYSJCA4U4HXGBXTFYUSDFGIRQMV").unwrap();
        let TorrentSource::Magnet(hex) = hex else {
            panic!("expected magnet")
        };
        let TorrentSource::Magnet(base32) = base32 else {
            panic!("expected magnet")
        };
        assert_eq!(hex.info_hash, base32.info_hash);
    }

    #[test]
    fn v2_magnet_is_explicitly_rejected() {
        let hash = "06f04cc728bef957a658876ef807f0514e4d715392969998efef584d2c3e435e";
        let error = parse_source(&format!("magnet:?xt=urn:btmh:1220{hash}")).unwrap_err();
        assert!(matches!(error, SourceError::UnsupportedVersion));
    }

    #[test]
    fn http_torrent_and_regular_http_are_distinguished() {
        assert!(matches!(
            parse_source("https://example.com/file.torrent").unwrap(),
            TorrentSource::TorrentUrl(_)
        ));
        assert!(parse_source("https://example.com/file.zip").is_err());
    }

    #[test]
    fn unsafe_tracker_schemes_are_rejected() {
        let error = parse_source("magnet:?xt=urn:btih:cfe1119f124881ca70f7306f32e292194c88c195&tr=ftp://example.com/announce")
            .unwrap_err();
        assert!(matches!(error, SourceError::InvalidSource(_)));
    }
}
