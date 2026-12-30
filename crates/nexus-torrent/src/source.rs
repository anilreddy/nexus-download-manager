//! BitTorrent source and metainfo validation.
//!
//! Only BitTorrent v1 is accepted by this layer. In particular, a v2 or
//! hybrid magnet/metainfo input is rejected instead of being silently
//! truncated to a v1 info hash. WebSeed `url-list` is also rejected because
//! the selected engine does not implement HTTP web seeds.

use bencode::{BencodeValue, dyn_from_bytes};
use librqbit::{ByteBuf, Magnet, torrent_from_bytes};
use nexus_core::{
    FilePriority, InfoHash, PieceHash, TorrentFile, TorrentMetadata, TorrentVersion, TrackerInfo,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use thiserror::Error;
use tokio::io::AsyncReadExt as _;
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
    let url = Url::parse(source).map_err(|error| SourceError::InvalidSource(error.to_string()))?;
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

/// Parse a torrent source and apply the trust policy used by persisted tasks.
/// Compatibility parsing remains available for explicit desktop file and
/// tracker sources; strict tasks reject those network/filesystem boundaries.
pub fn parse_source_with_policy(source: &str, strict: bool) -> Result<TorrentSource, SourceError> {
    let parsed = parse_source(source)?;
    validate_source_policy(&parsed, strict)?;
    Ok(parsed)
}

/// Validate the source-level network boundary before any engine starts I/O.
pub fn validate_source_policy(source: &TorrentSource, strict: bool) -> Result<(), SourceError> {
    if !strict {
        return Ok(());
    }
    match source {
        TorrentSource::TorrentFile(_) => Err(SourceError::InvalidSource(
            "filesystem torrent sources are not allowed for strict downloads".to_owned(),
        )),
        TorrentSource::TorrentUrl(url) if !nexus_core::is_public_http_url(url) => {
            Err(SourceError::InvalidSource(
                "torrent URL is not allowed for a strict download".to_owned(),
            ))
        }
        TorrentSource::Magnet(magnet) if !magnet.trackers.is_empty() => {
            // The pinned tracker client does not use NEXUS's validated DNS or
            // redirect transport. Reject tracker-bearing strict sources rather
            // than silently falling back to that compatibility network path.
            Err(SourceError::InvalidSource(
                "tracker-bearing torrent sources are not allowed for strict downloads".to_owned(),
            ))
        }
        _ => Ok(()),
    }
}

/// Parse metainfo and reject trackers before a strict task can pass them to
/// the upstream tracker client, which has a separate network stack.
pub fn parse_metainfo_with_policy(
    bytes: &[u8],
    strict: bool,
) -> Result<ParsedMetainfo, SourceError> {
    let parsed = parse_metainfo(bytes)?;
    if strict && !parsed.metadata.trackers.is_empty() {
        return Err(SourceError::InvalidMetainfo(
            "tracker-bearing torrent metadata is not allowed for strict downloads".to_owned(),
        ));
    }
    Ok(parsed)
}

fn parse_magnet(uri: &str) -> Result<MagnetSource, SourceError> {
    let magnet =
        Magnet::parse(uri).map_err(|error| SourceError::InvalidSource(error.to_string()))?;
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
    let only_files = magnet.get_select_only();
    Ok(MagnetSource {
        uri: uri.to_owned(),
        info_hash: InfoHash::from_bytes(id.0),
        trackers,
        name: magnet.name,
        only_files,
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

/// Fetch or read a non-magnet source with a hard byte limit. This is the
/// explicit desktop compatibility entry point; untrusted tasks must use
/// [`read_source_bytes_with_policy`] so DNS and redirects are enforced too.
/// The limit is checked both from Content-Length and while accumulating
/// response chunks.
pub async fn read_source_bytes(
    source: &TorrentSource,
    client: &reqwest::Client,
) -> Result<Option<Vec<u8>>, SourceError> {
    if let TorrentSource::TorrentUrl(url) = source {
        validate_http_url(url)?;
        let response = client
            .get(url.clone())
            .send()
            .await
            .map_err(|error| SourceError::Fetch(error.to_string()))?;
        return read_url_source_bytes(response).await.map(Some);
    }
    read_non_http_source_bytes(source).await
}

/// Fetch or read a source using the HTTP engine's destination policy. Strict
/// tasks reject credentials, non-public literals, local hostnames, unsafe DNS
/// answers and unsafe redirects before the metadata bytes are consumed.
pub async fn read_source_bytes_with_policy(
    source: &TorrentSource,
    client: &nexus_http::HttpClient,
    strict: bool,
) -> Result<Option<Vec<u8>>, SourceError> {
    validate_source_policy(source, strict)?;
    if let TorrentSource::TorrentUrl(url) = source {
        validate_http_url(url)?;
        let response = client
            .get_with_policy(url.clone(), strict)
            .send()
            .await
            .map_err(|error| SourceError::Fetch(error.to_string()))?;
        return read_url_source_bytes(response).await.map(Some);
    }
    read_non_http_source_bytes(source).await
}

async fn read_non_http_source_bytes(
    source: &TorrentSource,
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
            let metadata = tokio::fs::symlink_metadata(path)
                .await
                .map_err(|error| SourceError::Io(error.to_string()))?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(SourceError::Io(
                    "torrent source is not a regular file".to_owned(),
                ));
            }
            if metadata.len() > MAX_METAINFO_BYTES as u64 {
                return Err(SourceError::MetainfoTooLarge(MAX_METAINFO_BYTES));
            }
            let file = tokio::fs::File::open(path)
                .await
                .map_err(|error| SourceError::Io(error.to_string()))?;
            let mut bytes = Vec::new();
            file.take(MAX_METAINFO_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|error| SourceError::Io(error.to_string()))?;
            if bytes.len() > MAX_METAINFO_BYTES {
                return Err(SourceError::MetainfoTooLarge(MAX_METAINFO_BYTES));
            }
            Ok(Some(bytes))
        }
        TorrentSource::TorrentUrl(_) => Err(SourceError::InvalidSource(
            "HTTP torrent sources require a policy-aware client".to_owned(),
        )),
    }
}

async fn read_url_source_bytes(mut response: reqwest::Response) -> Result<Vec<u8>, SourceError> {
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
    Ok(bytes)
}

/// Parse and validate v1 metainfo, including the exact info dictionary hash
/// computed by `librqbit` and safe file/piece metadata for NEXUS.
pub fn parse_metainfo(bytes: &[u8]) -> Result<ParsedMetainfo, SourceError> {
    if bytes.is_empty() || bytes.len() > MAX_METAINFO_BYTES {
        return Err(SourceError::InvalidMetainfo(
            "metainfo is empty or exceeds the safety limit".to_owned(),
        ));
    }
    let dynamic: BencodeValue<ByteBuf<'_>> =
        dyn_from_bytes(bytes).map_err(|error| SourceError::InvalidMetainfo(error.to_string()))?;
    let BencodeValue::Dict(root) = &dynamic else {
        return Err(SourceError::InvalidMetainfo(
            "top-level value is not a dictionary".to_owned(),
        ));
    };
    if dict_get(root, b"piece layers").is_some() {
        return Err(SourceError::UnsupportedVersion);
    }
    if dict_get(root, b"url-list").is_some() || dict_get(root, b"httpseeds").is_some() {
        return Err(SourceError::UnsupportedWebSeed);
    }
    let info = dict_get(root, b"info")
        .ok_or_else(|| SourceError::InvalidMetainfo("missing info dictionary".to_owned()))?;
    let BencodeValue::Dict(info_dict) = info else {
        return Err(SourceError::InvalidMetainfo(
            "info value is not a dictionary".to_owned(),
        ));
    };
    if dict_get(info_dict, b"meta version").is_some() || dict_get(info_dict, b"file tree").is_some()
    {
        return Err(SourceError::UnsupportedVersion);
    }
    if dict_get(info_dict, b"url-list").is_some() || dict_get(info_dict, b"httpseeds").is_some() {
        return Err(SourceError::UnsupportedWebSeed);
    }
    validate_v1_shape(info_dict)?;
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
    if !remainder.is_empty() || piece_hashes.len() != validated.lengths().total_pieces() as usize {
        return Err(SourceError::InvalidMetainfo(
            "piece hash count does not match the declared content length".to_owned(),
        ));
    }
    let pieces = piece_hashes.iter().copied().map(PieceHash::V1).collect();
    let mut files = Vec::new();
    for file in validated.iter_file_details_ext() {
        let path = file.details.filename.to_vec().join("/");
        let padding = file.details.attrs().padding;
        files.push(TorrentFile {
            path,
            size: file.details.len,
            offset: file.offset,
            priority: FilePriority::Normal,
            selected: true,
            padding,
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

/// Validate the arithmetic and path invariants which upstream `Lengths`
/// assumes. In particular, do not call its validator with a zero piece length
/// or with file lengths whose sum can overflow.
fn validate_v1_shape<B>(info: &HashMap<B, BencodeValue<B>>) -> Result<(), SourceError>
where
    B: AsRef<[u8]> + Eq + std::hash::Hash,
{
    let piece_length = match dict_get(info, b"piece length") {
        Some(BencodeValue::Integer(value)) if *value > 0 && *value <= i64::from(u32::MAX) => {
            *value as u32
        }
        _ => {
            return Err(SourceError::InvalidMetainfo(
                "piece length must be a positive 32-bit integer".to_owned(),
            ));
        }
    };
    let pieces = match dict_get(info, b"pieces") {
        Some(BencodeValue::Bytes(pieces)) if pieces.as_ref().len() % 20 == 0 => pieces.as_ref(),
        _ => {
            return Err(SourceError::InvalidMetainfo(
                "pieces must be a byte string containing 20-byte hashes".to_owned(),
            ));
        }
    };

    let length = dict_get(info, b"length");
    let files = dict_get(info, b"files");
    let mut total_length = 0_u64;
    let mut seen_paths = HashSet::new();
    match (length, files) {
        (Some(_), Some(_)) => {
            return Err(SourceError::InvalidMetainfo(
                "torrent cannot mix single-file length and a file list".to_owned(),
            ));
        }
        (Some(BencodeValue::Integer(length)), None) => {
            let length = u64::try_from(*length)
                .map_err(|_| SourceError::InvalidMetainfo("file length is negative".to_owned()))?;
            total_length = length;
            let name = match dict_get(info, b"name") {
                Some(BencodeValue::Bytes(name)) => name.as_ref(),
                _ => {
                    return Err(SourceError::InvalidMetainfo(
                        "single-file torrent has no valid name".to_owned(),
                    ));
                }
            };
            validate_component_bytes(name)?;
            if reject_symlink_attribute(info)? {
                return Err(SourceError::InvalidMetainfo(
                    "symlink torrent entries are not supported".to_owned(),
                ));
            }
            seen_paths.insert(vec![name.to_vec()]);
        }
        (None, Some(BencodeValue::List(files))) => {
            if files.is_empty() {
                return Err(SourceError::InvalidMetainfo(
                    "multi-file torrent has no files".to_owned(),
                ));
            }
            for file in files {
                let BencodeValue::Dict(file) = file else {
                    return Err(SourceError::InvalidMetainfo(
                        "torrent file entry is not a dictionary".to_owned(),
                    ));
                };
                let file_length = match dict_get(file, b"length") {
                    Some(BencodeValue::Integer(length)) => {
                        u64::try_from(*length).map_err(|_| {
                            SourceError::InvalidMetainfo("file length is negative".to_owned())
                        })?
                    }
                    _ => {
                        return Err(SourceError::InvalidMetainfo(
                            "torrent file has no valid length".to_owned(),
                        ));
                    }
                };
                total_length = total_length.checked_add(file_length).ok_or_else(|| {
                    SourceError::InvalidMetainfo("torrent size overflow".to_owned())
                })?;
                let BencodeValue::List(path) = dict_get(file, b"path").ok_or_else(|| {
                    SourceError::InvalidMetainfo("torrent file has no path".to_owned())
                })?
                else {
                    return Err(SourceError::InvalidMetainfo(
                        "torrent file path is not a list".to_owned(),
                    ));
                };
                if path.is_empty() {
                    return Err(SourceError::InvalidMetainfo(
                        "torrent file path is empty".to_owned(),
                    ));
                }
                let mut raw_path = Vec::with_capacity(path.len());
                for component in path {
                    let BencodeValue::Bytes(component) = component else {
                        return Err(SourceError::InvalidMetainfo(
                            "torrent path component is not a byte string".to_owned(),
                        ));
                    };
                    validate_component_bytes(component.as_ref())?;
                    raw_path.push(component.as_ref().to_vec());
                }
                if reject_symlink_attribute(file)? {
                    return Err(SourceError::InvalidMetainfo(
                        "symlink torrent entries are not supported".to_owned(),
                    ));
                }
                let padding = match dict_get(file, b"attr") {
                    Some(BencodeValue::Bytes(attr)) => attr.as_ref().contains(&b'p'),
                    Some(_) => {
                        return Err(SourceError::InvalidMetainfo(
                            "torrent file attributes are invalid".to_owned(),
                        ));
                    }
                    None => false,
                };
                // Padding entries may legitimately share a conventional name;
                // they are never materialized by the storage backend.
                if !padding && !seen_paths.insert(raw_path) {
                    return Err(SourceError::InvalidMetainfo(
                        "torrent contains duplicate output paths".to_owned(),
                    ));
                }
            }
        }
        _ => {
            return Err(SourceError::InvalidMetainfo(
                "torrent must contain exactly one file layout".to_owned(),
            ));
        }
    }
    if total_length == 0 {
        return Err(SourceError::InvalidMetainfo(
            "torrent content length must be nonzero".to_owned(),
        ));
    }
    let expected_pieces = total_length.div_ceil(u64::from(piece_length));
    if expected_pieces > u64::from(u32::MAX) || expected_pieces != (pieces.len() / 20) as u64 {
        return Err(SourceError::InvalidMetainfo(
            "piece hash count does not match the declared content length".to_owned(),
        ));
    }
    Ok(())
}

fn validate_component_bytes(component: &[u8]) -> Result<(), SourceError> {
    let text = std::str::from_utf8(component)
        .map_err(|_| SourceError::InvalidMetainfo("torrent path is not valid UTF-8".to_owned()))?;
    if component.is_empty()
        || component == b"."
        || component == b".."
        || component
            .iter()
            .any(|byte| matches!(*byte, b'/' | b'\\' | b':' | 0))
        || text.chars().any(char::is_control)
    {
        return Err(SourceError::InvalidMetainfo(
            "torrent contains an unsafe path component".to_owned(),
        ));
    }
    Ok(())
}

fn reject_symlink_attribute<B>(dict: &HashMap<B, BencodeValue<B>>) -> Result<bool, SourceError>
where
    B: AsRef<[u8]> + Eq + std::hash::Hash,
{
    if dict_get(dict, b"symlink path").is_some() {
        return Ok(true);
    }
    match dict_get(dict, b"attr") {
        Some(BencodeValue::Bytes(attr)) => Ok(attr.as_ref().contains(&b'l')),
        Some(_) => Err(SourceError::InvalidMetainfo(
            "torrent file attributes are invalid".to_owned(),
        )),
        None => Ok(false),
    }
}

fn dict_get<'a, B>(dict: &'a HashMap<B, BencodeValue<B>>, key: &[u8]) -> Option<&'a BencodeValue<B>>
where
    B: AsRef<[u8]> + Eq + std::hash::Hash,
{
    dict.iter()
        .find(|(candidate, _)| candidate.as_ref() == key)
        .map(|(_, value)| value)
}

fn extract_trackers<B>(root: &HashMap<B, BencodeValue<B>>) -> Result<Vec<TrackerInfo>, SourceError>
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
    let url = Url::parse(text).map_err(|error| SourceError::InvalidMetainfo(error.to_string()))?;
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

    fn single_file_metainfo(name: &[u8], piece_length: i64, length: i64, pieces: &[u8]) -> Vec<u8> {
        let mut bytes = format!(
            "d4:infod6:lengthi{length}e4:name{}:{}12:piece lengthi{piece_length}e6:pieces{}:",
            name.len(),
            String::from_utf8_lossy(name),
            pieces.len()
        )
        .into_bytes();
        bytes.extend_from_slice(pieces);
        bytes.extend_from_slice(b"ee");
        bytes
    }

    #[test]
    fn valid_single_file_metainfo_is_converted() {
        let bytes = single_file_metainfo(b"file.bin", 4, 4, b"01234567890123456789");
        let parsed = parse_metainfo(&bytes).unwrap();
        assert_eq!(parsed.metadata.name, "file.bin");
        assert_eq!(parsed.metadata.total_size, 4);
        assert_eq!(parsed.metadata.pieces.len(), 1);
        assert_eq!(parsed.metadata.files[0].path, "file.bin");
    }

    #[test]
    fn malformed_lengths_and_paths_are_rejected_before_upstream_validation() {
        let zero_piece = single_file_metainfo(b"file.bin", 0, 4, b"01234567890123456789");
        assert!(matches!(
            parse_metainfo(&zero_piece),
            Err(SourceError::InvalidMetainfo(_))
        ));
        let wrong_pieces = single_file_metainfo(b"file.bin", 4, 4, b"short");
        assert!(parse_metainfo(&wrong_pieces).is_err());
        let traversal = single_file_metainfo(b"../escape", 4, 4, b"01234567890123456789");
        assert!(parse_metainfo(&traversal).is_err());
    }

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

    #[test]
    fn strict_source_policy_rejects_files_private_urls_and_trackers() {
        for source in [
            "FILE:///tmp/file.torrent".to_owned(),
            "http://127.0.0.1/file.torrent".to_owned(),
            "http://[::1]/file.torrent".to_owned(),
            format!("magnet:?xt=urn:btih:{HEX}&tr=http://127.0.0.1/announce"),
        ] {
            assert!(
                parse_source_with_policy(&source, true).is_err(),
                "accepted {source}"
            );
        }
        assert!(parse_source_with_policy("FILE:///tmp/file.torrent", false).is_ok());
        assert!(
            parse_source_with_policy("https://example.com/file.torrent", true).is_ok()
        );
        assert!(
            parse_source_with_policy(&format!("magnet:?xt=urn:btih:{HEX}"), true).is_ok()
        );
    }

    #[test]
    fn strict_metainfo_policy_rejects_trackers_without_changing_desktop_mode() {
        let info = dictionary(&[
            (b"length".as_slice(), integer(4)),
            (b"name".as_slice(), byte_string(b"file.bin")),
            (b"piece length".as_slice(), integer(4)),
            (b"pieces".as_slice(), byte_string(b"01234567890123456789")),
        ]);
        let bytes = dictionary(&[
            (
                b"announce".as_slice(),
                byte_string(b"http://127.0.0.1/announce"),
            ),
            (b"info".as_slice(), info),
        ]);
        assert!(parse_metainfo_with_policy(&bytes, true).is_err());
        assert!(parse_metainfo_with_policy(&bytes, false).is_ok());
    }

    fn byte_string(value: &[u8]) -> Vec<u8> {
        let mut encoded = format!("{}:", value.len()).into_bytes();
        encoded.extend_from_slice(value);
        encoded
    }

    fn integer(value: i64) -> Vec<u8> {
        format!("i{value}e").into_bytes()
    }

    fn dictionary(entries: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
        let mut encoded = vec![b'd'];
        for (key, value) in entries {
            encoded.extend_from_slice(&byte_string(key));
            encoded.extend_from_slice(value);
        }
        encoded.push(b'e');
        encoded
    }

    fn torrent_file(path: &[&[u8]], length: i64, attributes: Option<&[u8]>) -> Vec<u8> {
        let mut encoded_path = vec![b'l'];
        for component in path {
            encoded_path.extend_from_slice(&byte_string(component));
        }
        encoded_path.push(b'e');
        let mut entries = vec![
            (b"length".as_slice(), integer(length)),
            (b"path".as_slice(), encoded_path),
        ];
        if let Some(attributes) = attributes {
            entries.push((b"attr".as_slice(), byte_string(attributes)));
        }
        dictionary(&entries)
    }

    #[test]
    fn padded_files_are_distinct_from_user_selection() {
        let mut files = vec![b'l'];
        files.extend_from_slice(&torrent_file(&[b"a.bin"], 1000, None));
        files.extend_from_slice(&torrent_file(&[b".pad", b"24"], 24, Some(b"p")));
        files.extend_from_slice(&torrent_file(&[b"b.bin"], 1000, None));
        files.extend_from_slice(&torrent_file(&[b".pad", b"24"], 24, Some(b"p")));
        files.push(b'e');
        let info = dictionary(&[
            (b"files".as_slice(), files),
            (b"name".as_slice(), byte_string(b"padded")),
            (b"piece length".as_slice(), integer(1024)),
            (b"pieces".as_slice(), byte_string(&[0; 40])),
        ]);
        let mut bytes = vec![b'd'];
        bytes.extend_from_slice(&byte_string(b"info"));
        bytes.extend_from_slice(&info);
        bytes.push(b'e');

        let parsed = parse_metainfo(&bytes).unwrap();
        assert_eq!(parsed.metadata.files.len(), 4);
        assert!(parsed.metadata.files.iter().all(|file| file.selected));
        assert_eq!(
            parsed
                .metadata
                .files
                .iter()
                .filter(|file| file.padding)
                .count(),
            2
        );
        assert_eq!(parsed.metadata.files[1].path, parsed.metadata.files[3].path);
    }
}
