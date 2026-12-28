use super::{TaskError, Timestamp};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::HashSet, fmt, str::FromStr};
use thiserror::Error;
use uuid::Uuid;

/// A SHA-1 BitTorrent v1 info hash. SHA-1 is used here only because it is
/// part of the BitTorrent v1 wire format, not as a collision-resistant
/// security primitive.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct InfoHash(pub [u8; 20]);

impl InfoHash {
    pub const fn from_bytes(bytes: [u8; 20]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }

    pub fn from_hex(value: &str) -> Result<Self, InfoHashError> {
        if value.len() != 40 {
            return Err(InfoHashError::InvalidLength);
        }
        let mut bytes = [0_u8; 20];
        for (index, pair) in value.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            let high = hex_digit(pair[0]).ok_or(InfoHashError::InvalidHex)?;
            let low = hex_digit(pair[1]).ok_or(InfoHashError::InvalidHex)?;
            bytes[index] = (high << 4) | low;
        }
        Ok(Self(bytes))
    }

    /// Decode the unpadded RFC 4648 base32 representation used by btih
    /// magnet URIs. Both upper- and lower-case input are accepted.
    pub fn from_base32(value: &str) -> Result<Self, InfoHashError> {
        if value.len() != 32 {
            return Err(InfoHashError::InvalidLength);
        }
        let mut bytes = [0_u8; 20];
        let mut output_index = 0_usize;
        let mut current = 0_u8;
        let mut bits = 0_u8;
        for character in value.bytes() {
            let digit = base32_digit(character).ok_or(InfoHashError::InvalidBase32)?;
            for shift in (0..5).rev() {
                current = (current << 1) | ((digit >> shift) & 1);
                bits += 1;
                if bits == 8 {
                    let Some(output) = bytes.get_mut(output_index) else {
                        return Err(InfoHashError::InvalidLength);
                    };
                    *output = current;
                    output_index += 1;
                    current = 0;
                    bits = 0;
                }
            }
        }
        if output_index != bytes.len() || bits != 0 || current != 0 {
            return Err(InfoHashError::InvalidLength);
        }
        Ok(Self(bytes))
    }

    pub fn to_hex(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut encoded = String::with_capacity(40);
        for byte in self.0 {
            encoded.push(HEX[usize::from(byte >> 4)] as char);
            encoded.push(HEX[usize::from(byte & 0x0f)] as char);
        }
        encoded
    }
}

impl FromStr for InfoHash {
    type Err = InfoHashError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.len() {
            40 => Self::from_hex(value),
            32 => Self::from_base32(value),
            _ => Err(InfoHashError::InvalidLength),
        }
    }
}

impl fmt::Display for InfoHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl Serialize for InfoHash {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for InfoHash {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum InfoHashError {
    #[error("an info hash must contain 40 hexadecimal or 32 base32 characters")]
    InvalidLength,
    #[error("the info hash contains a non-hexadecimal character")]
    InvalidHex,
    #[error("the info hash contains a non-base32 character")]
    InvalidBase32,
}

const fn hex_digit(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

const fn base32_digit(value: u8) -> Option<u8> {
    match value {
        b'A'..=b'Z' => Some(value - b'A'),
        b'a'..=b'z' => Some(value - b'a'),
        b'2'..=b'7' => Some(value - b'2' + 26),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TorrentVersion {
    V1,
    V2,
    Hybrid,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilePriority {
    High,
    #[default]
    Normal,
    Low,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TorrentFile {
    /// Torrent-relative path using `/` separators. Filesystem validation is
    /// performed again at the platform boundary.
    pub path: String,
    pub size: u64,
    /// Byte offset in the concatenated torrent content.
    pub offset: u64,
    pub priority: FilePriority,
    /// False represents an explicitly skipped file.
    pub selected: bool,
    /// Padding entries occupy byte ranges but are not materialized as user files.
    #[serde(default)]
    pub padding: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum PieceHash {
    V1([u8; 20]),
    V2([u8; 32]),
}

impl PieceHash {
    pub const fn len(&self) -> usize {
        match self {
            Self::V1(_) => 20,
            Self::V2(_) => 32,
        }
    }

    pub const fn is_empty(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TrackerInfo {
    pub url: String,
    pub tier: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TorrentMetadata {
    pub info_hash: InfoHash,
    pub name: String,
    pub version: TorrentVersion,
    pub piece_length: u32,
    pub pieces: Vec<PieceHash>,
    pub files: Vec<TorrentFile>,
    pub trackers: Vec<TrackerInfo>,
    pub magnet_uri: Option<String>,
    pub total_size: u64,
}

impl TorrentMetadata {
    pub fn validate(&self) -> Result<(), TorrentMetadataError> {
        if self.name.trim().is_empty() {
            return Err(TorrentMetadataError::EmptyName);
        }
        if self.piece_length == 0 {
            return Err(TorrentMetadataError::InvalidPieceLength);
        }
        if self.files.is_empty() {
            return Err(TorrentMetadataError::NoFiles);
        }
        let mut expected_offset = 0_u64;
        let mut calculated_size = 0_u64;
        let mut paths = HashSet::with_capacity(self.files.len());
        for file in &self.files {
            validate_relative_torrent_path(&file.path)?;
            if !file.padding && !paths.insert(file.path.clone()) {
                return Err(TorrentMetadataError::DuplicatePath);
            }
            if file.offset != expected_offset {
                return Err(TorrentMetadataError::NonContiguousFiles);
            }
            expected_offset = expected_offset
                .checked_add(file.size)
                .ok_or(TorrentMetadataError::SizeOverflow)?;
            calculated_size = calculated_size
                .checked_add(file.size)
                .ok_or(TorrentMetadataError::SizeOverflow)?;
        }
        if calculated_size != self.total_size || expected_offset != self.total_size {
            return Err(TorrentMetadataError::SizeMismatch);
        }
        if self
            .trackers
            .iter()
            .any(|tracker| tracker.url.trim().is_empty())
        {
            return Err(TorrentMetadataError::EmptyTracker);
        }
        let expected_pieces = self.total_size.div_ceil(u64::from(self.piece_length));
        if expected_pieces != self.pieces.len() as u64 {
            return Err(TorrentMetadataError::PieceCountMismatch);
        }
        if self.pieces.iter().any(|piece| {
            !matches!(
                (self.version, piece),
                (TorrentVersion::V1, PieceHash::V1(_))
                    | (TorrentVersion::V2, PieceHash::V2(_))
                    | (TorrentVersion::Hybrid, PieceHash::V1(_) | PieceHash::V2(_))
            )
        }) {
            return Err(TorrentMetadataError::PieceVersionMismatch);
        }
        Ok(())
    }
}

fn validate_relative_torrent_path(path: &str) -> Result<(), TorrentMetadataError> {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains('\\')
        || path.contains(['\0', '\r', '\n'])
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && path.as_bytes().get(1) == Some(&b':')
    {
        return Err(TorrentMetadataError::UnsafePath);
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum TorrentMetadataError {
    #[error("torrent name cannot be empty")]
    EmptyName,
    #[error("torrent piece length must be greater than zero")]
    InvalidPieceLength,
    #[error("torrent must contain at least one file")]
    NoFiles,
    #[error("torrent file offsets must be contiguous")]
    NonContiguousFiles,
    #[error("torrent size overflow")]
    SizeOverflow,
    #[error("torrent file sizes do not match the declared total size")]
    SizeMismatch,
    #[error("tracker URL cannot be empty")]
    EmptyTracker,
    #[error("piece hash does not match the torrent version")]
    PieceVersionMismatch,
    #[error("torrent paths must be safe relative paths")]
    UnsafePath,
    #[error("torrent contains duplicate output paths")]
    DuplicatePath,
    #[error("piece hash count does not match the declared content length")]
    PieceCountMismatch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TorrentStatus {
    MetadataResolving,
    Checking,
    Queued,
    Downloading,
    Paused,
    Completed,
    Seeding,
    Stopped,
    Failed,
}

impl TorrentStatus {
    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::MetadataResolving | Self::Checking | Self::Downloading | Self::Seeding
        )
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Stopped | Self::Failed)
    }

    pub const fn can_transition_to(self, next: Self) -> bool {
        if self as u8 == next as u8 {
            return true;
        }
        match self {
            Self::MetadataResolving => {
                matches!(next, Self::Checking | Self::Stopped | Self::Failed)
            }
            Self::Checking => matches!(
                next,
                Self::Queued
                    | Self::Downloading
                    | Self::Paused
                    | Self::Completed
                    | Self::Seeding
                    | Self::Stopped
                    | Self::Failed
            ),
            Self::Queued => matches!(
                next,
                Self::Checking | Self::Downloading | Self::Paused | Self::Stopped | Self::Failed
            ),
            Self::Downloading => matches!(
                next,
                Self::Checking
                    | Self::Paused
                    | Self::Completed
                    | Self::Seeding
                    | Self::Stopped
                    | Self::Failed
            ),
            Self::Paused => matches!(
                next,
                Self::Queued | Self::Checking | Self::Downloading | Self::Stopped | Self::Failed
            ),
            Self::Completed => matches!(
                next,
                Self::Checking | Self::Seeding | Self::Stopped | Self::Failed
            ),
            Self::Seeding => matches!(
                next,
                Self::Checking | Self::Paused | Self::Completed | Self::Stopped | Self::Failed
            ),
            Self::Stopped => matches!(next, Self::Queued | Self::Checking),
            Self::Failed => matches!(next, Self::Checking | Self::Stopped),
        }
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("invalid torrent state transition from {from:?} to {to:?}")]
pub struct TorrentStatusTransitionError {
    pub from: TorrentStatus,
    pub to: TorrentStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerState {
    Unknown,
    Announcing,
    Ready,
    Failed,
    Disabled,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TrackerStatus {
    pub url: String,
    pub tier: u32,
    pub state: TrackerState,
    pub peers: u32,
    pub seeds: u32,
    pub last_error: Option<String>,
    pub next_announce_at: Option<Timestamp>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PeerStats {
    pub address: String,
    pub connected: bool,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    pub last_message_at: Option<Timestamp>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SeedingStats {
    pub uploaded_bytes: u64,
    pub seeding_time_secs: u64,
    /// Uploaded bytes divided by downloaded bytes, in thousandths.
    pub ratio_per_mille: u32,
    pub seeding: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TorrentStatistics {
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub total_size: u64,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    pub eta_seconds: Option<u64>,
    pub peers: u32,
    pub seeds: u32,
    pub verified_pieces: u32,
    pub total_pieces: u32,
    pub seeding: SeedingStats,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TorrentEvent {
    pub task_id: Uuid,
    pub kind: TorrentEventKind,
    pub occurred_at: Timestamp,
}

impl TorrentEvent {
    pub fn new(task_id: Uuid, kind: TorrentEventKind) -> Self {
        Self {
            task_id,
            kind,
            occurred_at: Timestamp::now(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TorrentEventKind {
    MetadataResolved(TorrentMetadata),
    StatusChanged(TorrentStatus),
    Progress {
        downloaded_bytes: u64,
        total_size: u64,
        verified_pieces: u32,
        total_pieces: u32,
        download_speed_bps: u64,
        upload_speed_bps: u64,
        eta_seconds: Option<u64>,
    },
    PeersChanged {
        peers: u32,
        seeds: u32,
    },
    TrackerChanged(TrackerStatus),
    Error(TaskError),
    Completed,
    SeedingStopped,
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "cfe1119f124881ca70f7306f32e292194c88c195";
    const BASE32: &str = "Z7QRDHYSJCA4U4HXGBXTFYUSDFGIRQMV";

    fn file(path: &str, size: u64, offset: u64, padding: bool) -> TorrentFile {
        TorrentFile {
            path: path.to_owned(),
            size,
            offset,
            priority: FilePriority::Normal,
            selected: true,
            padding,
        }
    }

    fn metadata(files: Vec<TorrentFile>, piece_count: usize) -> TorrentMetadata {
        let total_size = files.iter().map(|file| file.size).sum();
        TorrentMetadata {
            info_hash: InfoHash::from_hex(HEX).unwrap(),
            name: "fixture".into(),
            version: TorrentVersion::V1,
            piece_length: 16,
            pieces: (0..piece_count).map(|_| PieceHash::V1([0; 20])).collect(),
            files,
            trackers: vec![],
            magnet_uri: None,
            total_size,
        }
    }

    #[test]
    fn info_hash_accepts_hex_and_base32_and_serializes_canonically() {
        let from_hex = InfoHash::from_hex(HEX).unwrap();
        let from_base32 = InfoHash::from_base32(BASE32).unwrap();
        assert_eq!(from_hex, from_base32);
        assert_eq!(from_hex.to_hex(), HEX);
        assert_eq!(from_base32.to_string(), HEX);
        let json = serde_json::to_string(&from_hex).unwrap();
        assert_eq!(json, format!("\"{HEX}\""));
        assert_eq!(serde_json::from_str::<InfoHash>(&json).unwrap(), from_hex);
    }

    #[test]
    fn info_hash_rejects_malformed_input() {
        assert!(InfoHash::from_hex("xyz").is_err());
        assert!(InfoHash::from_hex(&"z".repeat(40)).is_err());
        assert!(InfoHash::from_base32(&"1".repeat(32)).is_err());
        assert!("not-a-hash".parse::<InfoHash>().is_err());
    }

    #[test]
    fn torrent_status_transitions_cover_seeding_and_recovery() {
        assert!(TorrentStatus::MetadataResolving.can_transition_to(TorrentStatus::Checking));
        assert!(TorrentStatus::Downloading.can_transition_to(TorrentStatus::Completed));
        assert!(TorrentStatus::Completed.can_transition_to(TorrentStatus::Seeding));
        assert!(TorrentStatus::Seeding.can_transition_to(TorrentStatus::Paused));
        assert!(TorrentStatus::Paused.can_transition_to(TorrentStatus::Downloading));
        assert!(TorrentStatus::Failed.can_transition_to(TorrentStatus::Checking));
        assert!(!TorrentStatus::Stopped.can_transition_to(TorrentStatus::Downloading));
    }

    #[test]
    fn metadata_rejects_unsafe_paths_and_bad_offsets() {
        let hash = InfoHash::from_hex(HEX).unwrap();
        let metadata = TorrentMetadata {
            info_hash: hash,
            name: "fixture".into(),
            version: TorrentVersion::V1,
            piece_length: 16,
            pieces: vec![],
            files: vec![TorrentFile {
                path: "../escape".into(),
                size: 16,
                offset: 0,
                priority: FilePriority::Normal,
                selected: true,
                padding: false,
            }],
            trackers: vec![],
            magnet_uri: None,
            total_size: 16,
        };
        assert_eq!(metadata.validate(), Err(TorrentMetadataError::UnsafePath));
    }

    #[test]
    fn metadata_rejects_duplicate_materialized_paths() {
        let metadata = metadata(
            vec![file("same", 16, 0, false), file("same", 16, 16, false)],
            2,
        );
        assert_eq!(
            metadata.validate(),
            Err(TorrentMetadataError::DuplicatePath)
        );
    }

    #[test]
    fn metadata_allows_padding_to_share_a_path_without_changing_selection() {
        let metadata = metadata(
            vec![file("same", 16, 0, false), file("same", 16, 16, true)],
            2,
        );
        assert!(metadata.validate().is_ok());
        assert!(metadata.files.iter().all(|file| file.selected));
    }

    #[test]
    fn metadata_rejects_a_piece_count_mismatch() {
        let mut metadata = metadata(vec![file("data", 16, 0, false)], 1);
        metadata.pieces.clear();
        assert_eq!(
            metadata.validate(),
            Err(TorrentMetadataError::PieceCountMismatch)
        );
    }
}
