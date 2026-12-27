use serde::{Deserialize, Serialize};
use std::{
    fmt,
    time::{SystemTime, UNIX_EPOCH},
};

/// A UTC timestamp represented as integer milliseconds since the Unix epoch.
///
/// The representation is intentionally simple and stable: Serde writes and
/// reads a JSON integer, and SQLite stores the same value in an `INTEGER`
/// column. No floating-point date or byte representation crosses a boundary.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Timestamp(i64);

impl Timestamp {
    pub const UNIX_EPOCH: Self = Self(0);

    pub fn now() -> Self {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        Self(millis)
    }

    pub const fn from_unix_millis(millis: i64) -> Self {
        Self(millis)
    }

    pub const fn as_unix_millis(self) -> i64 {
        self.0
    }

    /// A compact, locale-independent relative label for desktop lists.
    pub fn relative_to(self, now: Self) -> String {
        let seconds = now.0.saturating_sub(self.0).max(0) / 1_000;
        match seconds {
            0..=59 => "just now".to_owned(),
            60..=3_599 => format!("{}m ago", seconds / 60),
            3_600..=86_399 => format!("{}h ago", seconds / 3_600),
            _ => format!("{}d ago", seconds / 86_400),
        }
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} unix-ms", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_uses_integer_json() {
        let timestamp = Timestamp::from_unix_millis(1_700_000_000_123);
        let encoded = serde_json::to_string(&timestamp).unwrap();
        assert_eq!(encoded, "1700000000123");
        assert_eq!(
            serde_json::from_str::<Timestamp>(&encoded).unwrap(),
            timestamp
        );
    }

    #[test]
    fn relative_labels_are_bounded_and_nonnegative() {
        let now = Timestamp::from_unix_millis(10_000_000);
        assert_eq!(
            Timestamp::from_unix_millis(10_000_000).relative_to(now),
            "just now"
        );
        assert_eq!(
            Timestamp::from_unix_millis(9_000_000).relative_to(now),
            "16m ago"
        );
        assert_eq!(
            Timestamp::from_unix_millis(20_000_000).relative_to(now),
            "just now"
        );
    }
}
