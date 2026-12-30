//! URL validation and secret redaction for download sources.
//!
//! Parsing and network policy are separate operations. Desktop users can
//! explicitly choose a local/self-hosted server, while untrusted browser and
//! management inputs use [`validate_url_strict`], which rejects private,
//! loopback, link-local, and unspecified destinations. Redirect policy is
//! applied by the HTTP client in addition to this parser.

use std::net::IpAddr;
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
    #[error("URL credentials are not allowed for strict downloads")]
    CredentialsNotAllowed,
    #[error("URL resolves to a private or local network address")]
    PrivateNetwork,
}

/// Parse an HTTP(S) URL without applying a network-boundary policy.
///
/// This compatibility entry point is intended for an explicit desktop download
/// or a local test server. Call [`validate_url_strict`] for browser, remote
/// management, imported, or otherwise untrusted input.
pub fn validate_url(raw: &str) -> Result<Url, UrlValidationError> {
    parse_http_url(raw)
}

/// Parse and enforce the strict network boundary for untrusted URLs.
///
/// Literal IP addresses are checked immediately. Hostnames are checked again
/// by the HTTP transport's destination policy before connecting; callers must
/// not treat this function alone as DNS-rebinding protection.
pub fn validate_url_strict(raw: &str) -> Result<Url, UrlValidationError> {
    let url = parse_http_url(raw)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(UrlValidationError::CredentialsNotAllowed);
    }
    match url.host() {
        Some(url::Host::Ipv4(address)) => ensure_public_address(IpAddr::V4(address))?,
        Some(url::Host::Ipv6(address)) => ensure_public_address(IpAddr::V6(address))?,
        Some(url::Host::Domain(host)) if nexus_core::is_local_hostname(host) => {
            return Err(UrlValidationError::DisallowedHost);
        }
        Some(url::Host::Domain(_)) | None => {}
    }
    Ok(url)
}

fn parse_http_url(raw: &str) -> Result<Url, UrlValidationError> {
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
    if host.is_empty() {
        return Err(UrlValidationError::MissingHost);
    }
    Ok(url)
}

pub use nexus_core::is_public_address;

fn ensure_public_address(address: IpAddr) -> Result<(), UrlValidationError> {
    if is_public_address(address) {
        Ok(())
    } else {
        Err(UrlValidationError::PrivateNetwork)
    }
}

/// Return a literal IP without relying on `host_str()`, whose IPv6 form
/// includes brackets and therefore is not accepted by `IpAddr::from_str`.
fn literal_ip(url: &Url) -> Option<IpAddr> {
    match url.host()? {
        url::Host::Ipv4(address) => Some(IpAddr::V4(address)),
        url::Host::Ipv6(address) => Some(IpAddr::V6(address)),
        url::Host::Domain(_) => None,
    }
}

/// Remove userinfo, the complete query, and the fragment from a URL before it
/// is logged, stored in an error, or rendered. Signed query parameters are
/// credentials even when they do not appear in the userinfo component.
pub fn redacted_url(url: &Url) -> String {
    let mut copy = url.clone();
    if !copy.username().is_empty() || copy.password().is_some() {
        let _ = copy.set_username("***");
        let _ = copy.set_password(Some("***"));
    }
    copy.set_query(None);
    copy.set_fragment(None);
    copy.to_string()
}

/// Whether a redirect target preserves the HTTP(S) and TLS boundary.
///
/// A credentialed URL may only redirect to the same origin; otherwise a
/// redirect could forward its basic-auth credentials to another authority.
pub fn redirect_is_safe(from: &Url, to: &Url) -> bool {
    if to.scheme() != "http" && to.scheme() != "https" {
        return false;
    }
    if from.scheme() == "https" && to.scheme() == "http" {
        return false;
    }
    if to.host_str().is_none() {
        return false;
    }
    let credentialed = !from.username().is_empty()
        || from.password().is_some()
        || !to.username().is_empty()
        || to.password().is_some();
    if credentialed && !same_origin(from, to) {
        return false;
    }
    if let Some(to_ip) = literal_ip(to)
        && !is_public_address(to_ip)
    {
        // A compatibility-mode desktop transfer may remain on its explicit
        // local origin. A public hostname must never redirect to a private
        // literal merely because the source was not itself a literal IP.
        let local_same_origin = same_origin(from, to)
            && literal_ip(from).is_some_and(|address| !is_public_address(address));
        if !local_same_origin {
            return false;
        }
    }
    true
}

fn same_origin(from: &Url, to: &Url) -> bool {
    from.scheme() == to.scheme()
        && from.host_str().is_some_and(|host| {
            to.host_str()
                .is_some_and(|other| host.eq_ignore_ascii_case(other))
        })
        && from.port_or_known_default() == to.port_or_known_default()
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
    fn strict_policy_rejects_local_and_private_literal_addresses() {
        for raw in [
            "http://127.0.0.1/file",
            "http://localhost/file",
            "http://10.0.0.8/file",
            "http://192.168.1.8/file",
            "http://169.254.169.254/latest/meta-data",
            "http://[::1]/file",
            "http://[::ffff:127.0.0.1]/file",
            "http://[fc00::1]/file",
            "http://localhost./file",
            "http://printer.local./file",
        ] {
            assert!(validate_url_strict(raw).is_err(), "accepted {raw}");
        }
        assert!(validate_url_strict("https://example.com/file").is_ok());
        assert!(validate_url_strict("https://[2606:4700:4700::1111]/file").is_ok());
        assert!(validate_url("http://127.0.0.1/file").is_ok());
    }

    #[test]
    fn strict_policy_rejects_embedded_credentials_but_desktop_mode_allows_them() {
        assert!(matches!(
            validate_url_strict("https://user:secret@example.com/file"),
            Err(UrlValidationError::CredentialsNotAllowed)
        ));
        assert!(validate_url("https://user:secret@example.com/file").is_ok());
    }

    #[test]
    fn credentials_and_signed_query_values_are_never_in_the_redacted_form() {
        let url =
            validate_url("https://user:secret@example.com/file?token=signed-secret&x=1#private")
                .unwrap();
        let redacted = redacted_url(&url);
        assert!(!redacted.contains("secret"));
        assert!(!redacted.contains("signed-secret"));
        assert!(!redacted.contains("token="));
        assert!(!redacted.contains("private"));
        assert!(redacted.contains("example.com/file"));
    }

    #[test]
    fn https_to_http_and_credentialed_cross_origin_redirects_are_unsafe() {
        let from = validate_url("https://user:pass@example.com/a?token=secret").unwrap();
        let downgrade = validate_url("http://example.com/b").unwrap();
        let same = validate_url("https://example.com/b").unwrap();
        let other = validate_url("https://other.example.com/b").unwrap();
        assert!(!redirect_is_safe(&from, &downgrade));
        assert!(redirect_is_safe(&from, &same));
        assert!(!redirect_is_safe(&from, &other));
        let anonymous = validate_url("https://example.com/a").unwrap();
        assert!(redirect_is_safe(&anonymous, &other));
        let private_ipv6 = validate_url("http://[::1]/private").unwrap();
        assert!(!redirect_is_safe(&anonymous, &private_ipv6));
        let credentialed_target = validate_url("https://user:pass@other.example.com/file").unwrap();
        assert!(!redirect_is_safe(&anonymous, &credentialed_target));
        let local = validate_url("http://127.0.0.1:8080/start").unwrap();
        let local_redirect = local.join("/next").unwrap();
        assert!(redirect_is_safe(&local, &local_redirect));
    }
}
