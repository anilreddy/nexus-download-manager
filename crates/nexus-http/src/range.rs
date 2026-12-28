//! `Content-Range` parsing and validation. A range response is only
//! trusted when its unit is `bytes`, its start/end match the range that
//! was requested, and its total matches the known file size (when known).

use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContentRange {
    pub start: u64,
    pub end: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ContentRangeError {
    #[error("Content-Range header is missing")]
    Missing,
    #[error("Content-Range header is malformed: {0}")]
    Malformed(String),
    #[error("Content-Range unit is not bytes")]
    NotBytes,
    #[error("Content-Range {start}-{end} does not match requested {expected_start}-{expected_end}")]
    Mismatch {
        start: u64,
        end: u64,
        expected_start: u64,
        expected_end: u64,
    },
    #[error("Content-Range total {total} does not match expected size {expected}")]
    TotalMismatch { total: u64, expected: u64 },
}

/// Parse `bytes <start>-<end>/<total>` or `bytes <start>-<end>/*`.
pub fn parse_content_range(header: &str) -> Result<ContentRange, ContentRangeError> {
    let header = header.trim();
    let Some(rest) = header.strip_prefix("bytes ") else {
        return Err(ContentRangeError::NotBytes);
    };
    let (range, total) = rest
        .split_once('/')
        .ok_or_else(|| ContentRangeError::Malformed(header.to_owned()))?;
    let (start, end) = range
        .split_once('-')
        .ok_or_else(|| ContentRangeError::Malformed(header.to_owned()))?;
    let start: u64 = start
        .parse()
        .map_err(|_| ContentRangeError::Malformed(header.to_owned()))?;
    let end: u64 = end
        .parse()
        .map_err(|_| ContentRangeError::Malformed(header.to_owned()))?;
    if end < start {
        return Err(ContentRangeError::Malformed(header.to_owned()));
    }
    let total = if total == "*" {
        None
    } else {
        Some(
            total
                .parse()
                .map_err(|_| ContentRangeError::Malformed(header.to_owned()))?,
        )
    };
    Ok(ContentRange { start, end, total })
}

/// Validate a parsed range against what was requested and the known size.
pub fn validate_content_range(
    range: ContentRange,
    expected_start: u64,
    expected_end: u64,
    expected_total: Option<u64>,
) -> Result<(), ContentRangeError> {
    if range.start != expected_start || range.end != expected_end {
        return Err(ContentRangeError::Mismatch {
            start: range.start,
            end: range.end,
            expected_start,
            expected_end,
        });
    }
    if let (Some(total), Some(expected)) = (range.total, expected_total)
        && total != expected
    {
        return Err(ContentRangeError::TotalMismatch { total, expected });
    }
    Ok(())
}

/// Parse a `Content-Length` header value, rejecting negative or
/// non-numeric values.
pub fn parse_content_length(header: Option<&str>) -> Option<u64> {
    header?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_validates_ranges() {
        let range = parse_content_range("bytes 0-99/1000").unwrap();
        assert_eq!(
            range,
            ContentRange {
                start: 0,
                end: 99,
                total: Some(1000)
            }
        );
        validate_content_range(range, 0, 99, Some(1000)).unwrap();
        assert!(parse_content_range("bytes */1000").is_err());
        assert!(parse_content_range("items 0-99/1000").is_err());
        assert_eq!(parse_content_range("bytes 500-999/*").unwrap().total, None);
    }

    #[test]
    fn mismatches_are_rejected() {
        let range = parse_content_range("bytes 100-199/1000").unwrap();
        assert!(validate_content_range(range, 0, 99, Some(1000)).is_err());
        assert!(validate_content_range(range, 100, 199, Some(999)).is_err());
    }

    #[test]
    fn content_length_parsing() {
        assert_eq!(parse_content_length(Some("42")), Some(42));
        assert_eq!(parse_content_length(Some(" -1 ")), None);
        assert_eq!(parse_content_length(None), None);
    }
}
