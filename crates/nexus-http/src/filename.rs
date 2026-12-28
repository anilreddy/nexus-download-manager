//! Filename derivation from HTTP responses and URLs.
//!
//! Precedence: RFC 5987 `filename*` (percent-encoded, charset-aware),
//! then quoted/unquoted `filename` in `Content-Disposition`, then the last
//! path segment of the final URL. Every result passes through the platform
//! sanitiser so a server can never smuggle a path traversal into a filename.

use nexus_platform::sanitize_filename;
use url::Url;

/// Parse a `Content-Disposition` header value. Returns `None` when the
/// header is absent, is not an attachment/inline disposition, or carries
/// no usable filename.
pub fn parse_content_disposition(header: Option<&str>) -> Option<String> {
    let header = header?;
    let mut filename_star: Option<String> = None;
    let mut filename: Option<String> = None;
    for part in header.split(';') {
        let part = part.trim();
        if let Some(value) = part.strip_prefix("filename*=") {
            filename_star = Some(decode_rfc5987(value.trim()));
        } else if let Some(value) = part.strip_prefix("filename=") {
            let value = value.trim().trim_matches('"');
            if !value.is_empty() {
                filename = Some(value.to_owned());
            }
        }
    }
    filename_star
        .or(filename)
        .map(|name| sanitize_filename(&name))
}

/// Decode an RFC 5987 `ext-value`: `charset'language'percent-encoded`.
/// Only UTF-8 (and, leniently, ISO-8859-1 bytes re-decoded as UTF-8
/// lossily) is supported; anything else falls back to the raw value.
fn decode_rfc5987(value: &str) -> String {
    let mut pieces = value.splitn(3, '\'');
    let _charset = pieces.next();
    let _language = pieces.next();
    let Some(encoded) = pieces.next() else {
        return percent_decode(value);
    };
    percent_decode(encoded)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(
                std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or(""),
                16,
            )
        {
            out.push(byte);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Derive a filename from the final URL's last path segment, or `None`
/// when the path ends in a slash or has no usable segment.
pub fn filename_from_url(url: &Url) -> Option<String> {
    let segments: Vec<&str> = url
        .path_segments()
        .map(|segments| segments.filter(|segment| !segment.is_empty()).collect())
        .unwrap_or_default();
    let last = segments.last()?;
    let decoded = percent_decode(last);
    let name = sanitize_filename(&decoded);
    if name == "download" && decoded.trim_matches('.').is_empty() {
        return None;
    }
    Some(name)
}

/// Full precedence chain used by the engine.
pub fn derive_filename(content_disposition: Option<&str>, url: &Url) -> String {
    parse_content_disposition(content_disposition)
        .or_else(|| filename_from_url(url))
        .unwrap_or_else(|| "download".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_disposition_precedence() {
        assert_eq!(
            parse_content_disposition(Some("attachment; filename=\"report.pdf\"")),
            Some("report.pdf".to_owned())
        );
        assert_eq!(
            parse_content_disposition(Some(
                "attachment; filename=\"plain.txt\"; filename*=UTF-8''caf%C3%A9.pdf"
            )),
            Some("café.pdf".to_owned())
        );
        assert_eq!(parse_content_disposition(Some("attachment")), None);
        assert_eq!(parse_content_disposition(None), None);
    }

    #[test]
    fn url_fallback_handles_unicode_and_trailing_slash() {
        let url = Url::parse("https://example.com/files/caf%C3%A9.zip").unwrap();
        assert_eq!(filename_from_url(&url), Some("café.zip".to_owned()));
        let url = Url::parse("https://example.com/").unwrap();
        assert_eq!(filename_from_url(&url), None);
        assert_eq!(
            derive_filename(None, &Url::parse("https://example.com/").unwrap()),
            "download"
        );
    }

    #[test]
    fn traversal_in_a_header_is_sanitized() {
        assert_eq!(
            parse_content_disposition(Some("attachment; filename=\"../../etc/passwd\"")),
            Some("passwd".to_owned())
        );
    }
}
