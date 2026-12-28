//! Resume and segment metadata for HTTP transfers.
//!
//! These types are pure data: they carry no sockets, file handles, or
//! database connections. The HTTP engine fills them in during probing and
//! the storage layer persists them so a download can be resumed after a
//! pause, a failure, or an application restart.

use serde::{Deserialize, Serialize};

/// One byte range of a segmented download. `end` is inclusive.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub index: u32,
    pub start: u64,
    pub end: u64,
    pub downloaded_bytes: u64,
}

impl Segment {
    pub fn new(index: u32, start: u64, end: u64) -> Self {
        Self {
            index,
            start,
            end,
            downloaded_bytes: 0,
        }
    }

    /// Total bytes in this segment (inclusive end).
    pub fn len(&self) -> u64 {
        self.end.saturating_sub(self.start).saturating_add(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn remaining(&self) -> u64 {
        self.len().saturating_sub(self.downloaded_bytes)
    }

    pub fn is_complete(&self) -> bool {
        self.downloaded_bytes >= self.len()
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
    /// Number of retry attempts already spent on the current run.
    pub retry_count: u32,
    /// Optional integrity hint from the server (`Content-MD5`), if any.
    /// NEXUS does not trust it as a sole proof of integrity; it is stored
    /// for reporting only.
    pub content_md5: Option<String>,
    /// Absolute path of the temporary partial file, if one exists.
    pub temp_path: Option<String>,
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
    }

    #[test]
    fn segment_progress_helpers() {
        let mut segment = Segment::new(0, 0, 99);
        assert_eq!(segment.len(), 100);
        assert_eq!(segment.next_offset(), 0);
        segment.downloaded_bytes = 40;
        assert_eq!(segment.remaining(), 60);
        assert!(!segment.is_complete());
        segment.downloaded_bytes = 100;
        assert!(segment.is_complete());
    }
}
