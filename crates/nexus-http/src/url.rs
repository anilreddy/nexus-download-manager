//! URL validation for download sources. Only `http` and `https` are
//! accepted, a host is required, and credentials are never included in a
//! string that may be logged: use [`redacted_url`] for every log line.

use thiserror::Error;
use url::Url;

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum UrlValidationError {
    #[error("URL cannot be empty")]
    Empty,
    #[error("URL is not valid: {0}")]
    Invalid(String),
    #[error("only http and https URLs are supported")]
    UnsupportedScheme,
    #[error("URL has no host")]
    MissingHost,
    #[error("URL host is not allowed")]
    DisallowedHost,
}

/// Validate a download URL and return its parsed form.
pub fn validate_url(raw: &str) -> Result<Url, UrlValidationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(UrlValidationError::Empty);
    }
    let url =
        Url::parse(trimmed).map_err(|error| UrlValidationError::Invalid(error.to_string()))?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(UrlValidationError::UnsupportedScheme);
    }
    let Some(host) = url.host_str() else {
        return Err(UrlValidationError::MissingHost);
    };
    if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1" {
        // Loopback is allowed for local testing and self-hosted servers.
    }
    if host.is_empty() {
        return Err(UrlValidationError::MissingHost);
    }
    Ok(url)
}

/// The URL with any userinfo replaced by `***`, safe for logs and errors.
pub fn redacted_url(url: &Url) -> String {
    let mut copy = url.clone();
    if copy.username() != "" || copy.password().is_some() {
        let _ = copy.set_username("***");
        let _ = copy.set_password(Some("***"));
    }
    copy.to_string()
}

/// Whether a redirect target is safe to follow: same scheme rules as the
/// original URL, and never a downgrade from https to http.
pub fn redirect_is_safe(from: &Url, to: &Url) -> bool {
    if to.scheme() != "http" && to.scheme() != "https" {
        return false;
    }
    if from.scheme() == "https" && to.scheme() == "http" {
        return false;
    }
    to.host_str().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_http_and_https_and_rejects_the_rest() {
        assert!(validate_url("https://example.com/file.zip").is_ok());
        assert!(validate_url("http://example.com/file.zip").is_ok());
        assert!(matches!(
            validate_url("ftp://example.com/file"),
            Err(UrlValidationError::UnsupportedScheme)
        ));
        assert!(matches!(
            validate_url("magnet:?xt=urn:btih:abcdef"),
            Err(UrlValidationError::UnsupportedScheme)
        ));
        assert!(matches!(validate_url(""), Err(UrlValidationError::Empty)));
        assert!(matches!(
            validate_url("https://"),
            Err(UrlValidationError::Invalid(_))
        ));
    }

    #[test]
    fn credentials_are_never_in_the_redacted_form() {
        let url = validate_url("https://user:secret@example.com/file").unwrap();
        let redacted = redacted_url(&url);
        assert!(!redacted.contains("secret"));
        assert!(!redacted.contains("user:"));
        assert!(redacted.contains("example.com"));
    }

    #[test]
    fn https_to_http_redirect_is_unsafe() {
        let from = validate_url("https://example.com/a").unwrap();
        let downgrade = validate_url("http://example.com/b").unwrap();
        let same = validate_url("https://other.example.com/b").unwrap();
        assert!(!redirect_is_safe(&from, &downgrade));
        assert!(redirect_is_safe(&from, &same));
    }
}
