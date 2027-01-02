//! Resume and segment metadata for HTTP transfers.
//!
//! These types are pure data: they carry no sockets, file handles, or
//! database connections. The HTTP engine fills them in during probing and
//! the storage layer persists them so a download can be resumed after a
//! pause, a failure, or an application restart.

use serde::{Deserialize, Serialize};

/// One byte range of a segmented download. `end` is inclusive.
///
/// `start` and `downloaded_bytes` describe the durable, contiguous prefix of
/// this range. `end` may be shrunk by work stealing; the stolen suffix gets a
/// new segment with its own index. Worker and speed fields are live telemetry
/// and are deliberately not used as durable progress.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Segment {
    pub index: u32,
    pub start: u64,
    pub end: u64,
    pub downloaded_bytes: u64,
    /// Worker currently owning this range, if any. Cleared on recovery.
    pub worker_id: Option<u32>,
    /// Consecutive unsuccessful attempts for this range. Persisted so a
    /// restart cannot accidentally reset a retry storm into immediate retries.
    pub retry_count: u32,
    /// Recent transfer rate for the owning connection, if known.
    pub speed_bps: u64,
}

impl Segment {
    pub fn new(index: u32, start: u64, end: u64) -> Self {
        Self {
            index,
            start,
            end,
            ..Self::default()
        }
    }

    /// Total bytes in this segment (inclusive end).
    pub fn len(&self) -> u64 {
        self.end.saturating_sub(self.start).saturating_add(1)
    }

    pub fn is_empty(&self) -> bool {
        self.end < self.start
    }

    pub fn is_valid(&self) -> bool {
        !self.is_empty() && self.downloaded_bytes <= self.len()
    }

    pub fn remaining(&self) -> u64 {
        self.len().saturating_sub(self.downloaded_bytes)
    }

    pub fn is_complete(&self) -> bool {
        self.is_valid() && self.downloaded_bytes == self.len()
    }

    /// Absolute byte offset of the next byte to fetch in this segment.
    pub fn next_offset(&self) -> u64 {
        self.start.saturating_add(self.downloaded_bytes)
    }
}

/// Split `total_size` bytes into at most `max_segments` non-overlapping,
/// contiguous segments, each at least `min_segment_size` bytes unless the
/// file itself is smaller. Returns an empty vector when segmentation is
/// not worthwhile (unknown size, one segment, or below the minimum size).
pub fn segment_boundaries(
    total_size: u64,
    max_segments: u32,
    min_segment_size: u64,
) -> Vec<Segment> {
    // Keep the domain invariant even when this helper is called directly
    // rather than through validated application configuration.
    let max_segments = max_segments.min(32);
    if total_size == 0 || max_segments < 2 || total_size < min_segment_size.saturating_mul(2) {
        return Vec::new();
    }
    let segments = (max_segments as u64).min(total_size / min_segment_size.max(1));
    if segments < 2 {
        return Vec::new();
    }
    let base = total_size / segments;
    let remainder = total_size % segments;
    let mut boundaries = Vec::with_capacity(segments as usize);
    let mut start = 0_u64;
    for index in 0..segments {
        // Distribute the remainder one byte at a time over the first segments
        // so no segment is more than one byte larger than any other.
        let extra = if index < remainder { 1 } else { 0 };
        let len = base + extra;
        let end = start + len - 1;
        boundaries.push(Segment::new(index as u32, start, end));
        start = end + 1;
    }
    debug_assert_eq!(start, total_size);
    boundaries
}

/// Validators and progress needed to resume a download safely.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResumeMetadata {
    /// Strong/weak validator from the `ETag` response header, if any.
    pub etag: Option<String>,
    /// Value of the `Last-Modified` response header, if any.
    pub last_modified: Option<String>,
    /// Whether the server advertised `Accept-Ranges: bytes`.
    pub accept_ranges: bool,
    /// Whether browser/remote input requires public-only DNS and redirect
    /// destinations. Legacy desktop records default to the explicit-local
    /// compatibility policy.
    pub strict_network: bool,
    /// Number of retry attempts already spent on the current run.
    pub retry_count: u32,
    /// Optional integrity hint from the server (`Content-MD5`), if any.
    /// BloodFlow does not trust it as a sole proof of integrity; it is stored
    /// for reporting only. Use `expected_sha256` for verified SHA-256 checks.
    pub content_md5: Option<String>,
    /// Optional expected SHA-256 hex digest. When present, the completed
    /// final file is hashed before the task is marked completed.
    pub expected_sha256: Option<String>,
    /// Original response's final URL after redirects. `source_uri` on the
    /// task remains the original user-supplied URL.
    pub final_url: Option<String>,
    /// Intended final publication path. Legacy direct-write records have only
    /// this field; staged records keep it while writing `temp_path`.
    pub final_path: Option<String>,
    /// Absolute path of the task-owned temporary partial file, if one exists.
    /// New staged transfers may have both this and `final_path` set.
    pub temp_path: Option<String>,
    /// Last server-imposed connection limit learned for this task's host.
    pub server_connection_limit: Option<u32>,
    /// Per-segment progress for segmented downloads. Empty for single-stream.
    pub segments: Vec<Segment>,
}

impl ResumeMetadata {
    /// True when the saved validators still describe `other`: resumption is
    /// only safe when the remote resource has not changed identity.
    pub fn matches(&self, other: &Self) -> bool {
        match (&self.etag, &other.etag) {
            (Some(a), Some(b)) => a == b,
            (None, None) => match (&self.last_modified, &other.last_modified) {
                (Some(a), Some(b)) => a == b,
                (None, None) => true,
                _ => false,
            },
            _ => false,
        }
    }

    /// ETag suitable for `If-Range`: weak ETags are not strong validators.
    pub fn strong_etag(&self) -> Option<&str> {
        self.etag
            .as_deref()
            .filter(|etag| !etag.trim_start().starts_with("W/"))
    }

    pub fn total_segment_bytes(&self) -> u64 {
        self.segments
            .iter()
            .map(|segment| segment.downloaded_bytes)
            .sum()
    }

    pub fn segments_complete(&self) -> bool {
        !self.segments.is_empty() && self.segments.iter().all(Segment::is_complete)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries_are_contiguous_non_overlapping_and_cover_the_file() {
        let segments = segment_boundaries(10_000_000, 4, 1_048_576);
        assert_eq!(segments.len(), 4);
        assert_eq!(segments[0].start, 0);
        assert_eq!(segments[3].end, 9_999_999);
        for window in segments.windows(2) {
            assert_eq!(window[0].end + 1, window[1].start);
        }
        assert_eq!(segments.iter().map(Segment::len).sum::<u64>(), 10_000_000);
    }

    #[test]
    fn small_files_and_single_segments_are_not_segmented() {
        assert!(segment_boundaries(100, 4, 1_048_576).is_empty());
        assert!(segment_boundaries(1_500_000, 4, 1_048_576).is_empty());
        assert!(segment_boundaries(10_000_000, 1, 1_048_576).is_empty());
        assert!(segment_boundaries(0, 4, 1_048_576).is_empty());
        assert_eq!(segment_boundaries(10_000_000, 64, 1_048_576).len(), 9);
    }

    #[test]
    fn strict_network_defaults_to_legacy_compatibility_and_round_trips() {
        let legacy: ResumeMetadata = serde_json::from_str("{}").unwrap();
        assert!(!legacy.strict_network);

        let strict = ResumeMetadata {
            strict_network: true,
            ..ResumeMetadata::default()
        };
        let encoded = serde_json::to_string(&strict).unwrap();
        let decoded: ResumeMetadata = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.strict_network);
    }

    #[test]
    fn validator_matching_requires_the_same_identity() {
        let base = ResumeMetadata {
            etag: Some("\"abc\"".to_owned()),
            ..ResumeMetadata::default()
        };
        let same = ResumeMetadata {
            etag: Some("\"abc\"".to_owned()),
            ..ResumeMetadata::default()
        };
        let changed = ResumeMetadata {
            etag: Some("\"def\"".to_owned()),
            ..ResumeMetadata::default()
        };
        let unknown = ResumeMetadata::default();
        assert!(base.matches(&same));
        assert!(!base.matches(&changed));
        assert!(!base.matches(&unknown));
        assert!(unknown.matches(&unknown));
        assert_eq!(base.strong_etag(), Some("\"abc\""));
        let weak = ResumeMetadata {
            etag: Some("W/\"abc\"".to_owned()),
            ..ResumeMetadata::default()
        };
        assert_eq!(weak.strong_etag(), None);
    }

    #[test]
    fn segment_progress_helpers() {
        let mut segment = Segment::new(0, 100, 199);
        assert_eq!(segment.next_offset(), 100);
        segment.downloaded_bytes = 50;
        assert_eq!(segment.remaining(), 50);
        assert!(!segment.is_complete());
        segment.downloaded_bytes = 100;
        assert!(segment.is_complete());
        segment.end = 99;
        assert!(segment.is_empty());
        assert!(!segment.is_complete());
    }
}
