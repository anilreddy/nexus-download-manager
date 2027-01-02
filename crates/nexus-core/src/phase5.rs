//! Phase 5 contracts shared by the native UI and maintenance services.
//!
//! These types contain no networking, filesystem, GPUI, or database handles.
//! Update metadata is authenticated by `nexus-maintenance` before an offer is
//! allowed to reach the UI.

use super::UpdateChannel;
use serde::{Deserialize, Serialize};

/// One release artifact described by signed update metadata.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateAssetInfo {
    pub name: String,
    /// Stable package identifier, for example `windows-x64` or `linux-x64`.
    pub platform: String,
    pub url: String,
    /// Lower-case SHA-256 hex digest of the artifact bytes.
    pub sha256: String,
    pub size_bytes: u64,
}

/// The package platform supported by this build of BloodFlow.
pub fn current_platform() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "windows-x64"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "macos-arm64"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "macos-x64"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux-x64"
    } else {
        "unsupported"
    }
}

/// The non-sensitive portion of a verified update offer shown by the UI.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpdateOfferInfo {
    pub version: String,
    pub channel: UpdateChannel,
    /// Digest of the canonical signed payload. It binds the consent action to
    /// exactly the metadata the user reviewed.
    pub fingerprint: String,
    pub assets: Vec<UpdateAssetInfo>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UpdateStatusKind {
    #[default]
    Idle,
    Checking,
    OfferReady,
    Downloading,
    Verified,
    Failed,
}

/// Update state crosses the worker/UI boundary as data, never as a network or
/// filesystem handle. A verified offer is not an installation approval.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpdateStatus {
    pub kind: UpdateStatusKind,
    pub message: String,
    pub offer: Option<UpdateOfferInfo>,
}

impl Default for UpdateStatus {
    fn default() -> Self {
        Self {
            kind: UpdateStatusKind::Idle,
            message: "Updates require explicit approval and signature verification.".to_owned(),
            offer: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_status_does_not_imply_consent() {
        let status = UpdateStatus::default();
        assert_eq!(status.kind, UpdateStatusKind::Idle);
        assert!(status.offer.is_none());
        assert!(status.message.contains("explicit approval"));
    }

    #[test]
    fn channels_have_stable_serialized_names() {
        assert_eq!(UpdateChannel::Stable.as_str(), "stable");
        assert_eq!(UpdateChannel::Beta.as_str(), "beta");
        assert_eq!(
            serde_json::to_string(&UpdateChannel::Beta).unwrap(),
            "\"beta\""
        );
    }
}
