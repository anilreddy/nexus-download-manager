use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Pending,
    Queued,
    Initializing,
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Queued => "queued",
            Self::Initializing => "initializing",
            Self::Downloading => "downloading",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::Queued => "Queued",
            Self::Initializing => "Initializing",
            Self::Downloading => "Downloading",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }

    pub const fn is_active(self) -> bool {
        matches!(self, Self::Initializing | Self::Downloading)
    }

    pub const fn is_queued(self) -> bool {
        matches!(self, Self::Pending | Self::Queued)
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Allowed lifecycle transitions. Repeating the current state is idempotent
    /// so repositories can persist the same snapshot without a special case.
    pub const fn can_transition_to(self, next: Self) -> bool {
        if self as u8 == next as u8 {
            return true;
        }
        match self {
            Self::Pending => matches!(
                next,
                Self::Queued | Self::Initializing | Self::Failed | Self::Cancelled
            ),
            Self::Queued => matches!(
                next,
                Self::Initializing | Self::Paused | Self::Failed | Self::Cancelled
            ),
            Self::Initializing => matches!(
                next,
                Self::Downloading | Self::Paused | Self::Failed | Self::Cancelled
            ),
            Self::Downloading => matches!(
                next,
                Self::Paused | Self::Completed | Self::Failed | Self::Cancelled
            ),
            Self::Paused => matches!(
                next,
                Self::Queued | Self::Downloading | Self::Failed | Self::Cancelled
            ),
            Self::Completed | Self::Failed | Self::Cancelled => false,
        }
    }
}

impl fmt::Display for DownloadStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("invalid download status transition from {from} to {to}")]
pub struct StatusTransitionError {
    pub from: DownloadStatus,
    pub to: DownloadStatus,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_is_explicit_and_terminal_states_stay_terminal() {
        assert!(DownloadStatus::Pending.can_transition_to(DownloadStatus::Queued));
        assert!(DownloadStatus::Downloading.can_transition_to(DownloadStatus::Paused));
        assert!(DownloadStatus::Paused.can_transition_to(DownloadStatus::Downloading));
        assert!(!DownloadStatus::Completed.can_transition_to(DownloadStatus::Downloading));
        assert!(!DownloadStatus::Queued.can_transition_to(DownloadStatus::Completed));
        assert!(DownloadStatus::Paused.can_transition_to(DownloadStatus::Paused));
    }

    #[test]
    fn status_json_uses_snake_case() {
        assert_eq!(
            serde_json::to_string(&DownloadStatus::Initializing).unwrap(),
            "\"initializing\""
        );
    }
}
