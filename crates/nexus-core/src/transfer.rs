//! Transfer-time helpers: retry policy with jitter and a windowed
//! throughput tracker. Both are pure and deterministic apart from the
//! jitter seed, which is derived from the system clock at call time.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Exponential backoff with jitter for transient transfer failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(30),
        }
    }
}

impl RetryPolicy {
    pub fn new(max_retries: u32, base_delay: Duration, max_delay: Duration) -> Self {
        Self {
            max_retries,
            base_delay,
            max_delay,
        }
    }

    pub const fn retries_remaining(&self, attempts_spent: u32) -> u32 {
        self.max_retries.saturating_sub(attempts_spent)
    }

    /// Delay before attempt `attempt` (0-based). Caps at `max_delay` and
    /// adds up to 25% jitter so many downloads do not retry in lockstep.
    /// Returns `None` when no retries remain.
    pub fn delay_before(&self, attempt: u32) -> Option<Duration> {
        if attempt >= self.max_retries {
            return None;
        }
        let shift = attempt.min(10);
        let exponential = self.base_delay.saturating_mul(1_u32 << shift);
        let capped = exponential.min(self.max_delay);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.subsec_nanos())
            .unwrap_or(0);
        // Jitter in [0, 25%] of the capped delay, from a clock-derived seed.
        let jitter = capped.mul_f64(f64::from(nanos % 1_000_000) / 1_000_000.0 * 0.25);
        Some(capped + jitter)
    }

    /// Whether an HTTP status is worth retrying: network-level failures and
    /// 429 / 5xx responses are transient; 4xx (other than 429) are not.
    pub fn is_retryable_status(status: u16) -> bool {
        status == 429 || (500..600).contains(&status)
    }
}

/// Windowed throughput tracker: bytes are bucketed by arrival time and the
/// rate is computed over the last `window` of samples, so a single burst
/// does not dominate the reported speed.
#[derive(Debug)]
pub struct SpeedTracker {
    window: Duration,
    samples: Vec<(Instant, u64)>,
    total_bytes: u64,
    started: Instant,
}

impl SpeedTracker {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            samples: Vec::new(),
            total_bytes: 0,
            started: Instant::now(),
        }
    }

    pub fn record(&mut self, bytes: u64) {
        let now = Instant::now();
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.samples.push((now, bytes));
        self.prune(now);
    }

    fn prune(&mut self, now: Instant) {
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        let first_kept = self
            .samples
            .iter()
            .position(|(instant, _)| *instant >= cutoff)
            .unwrap_or(self.samples.len());
        self.samples.drain(..first_kept);
    }

    /// Bytes per second over the recent window; falls back to the
    /// since-start average when the window has too few samples.
    pub fn bytes_per_second(&self) -> u64 {
        let now = Instant::now();
        if self.samples.len() < 2 {
            let elapsed = now.duration_since(self.started).as_secs_f64();
            if elapsed <= 0.0 {
                return 0;
            }
            return (self.total_bytes as f64 / elapsed) as u64;
        }
        let first = self.samples.first().map(|(instant, _)| *instant);
        let Some(first) = first else { return 0 };
        let span = now.duration_since(first).as_secs_f64();
        if span <= 0.0 {
            return 0;
        }
        let bytes: u64 = self.samples.iter().map(|(_, bytes)| *bytes).sum();
        (bytes as f64 / span) as u64
    }

    /// Estimated seconds remaining at the current rate, or `None` when the
    /// rate or the remaining size is unknown.
    pub fn eta_seconds(&self, downloaded: u64, total: u64) -> Option<u64> {
        if total == 0 || downloaded >= total {
            return None;
        }
        let rate = self.bytes_per_second();
        if rate == 0 {
            return None;
        }
        Some(total.saturating_sub(downloaded) / rate)
    }

    pub const fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}

impl Default for SpeedTracker {
    fn default() -> Self {
        Self::new(Duration::from_secs(5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_policy_caps_delay_and_exhausts() {
        let policy = RetryPolicy::new(2, Duration::from_millis(100), Duration::from_secs(1));
        assert!(policy.delay_before(0).is_some());
        assert!(policy.delay_before(1).is_some());
        assert!(policy.delay_before(2).is_none());
        assert_eq!(policy.retries_remaining(1), 1);
        assert!(policy.delay_before(0).unwrap() <= Duration::from_millis(125));
    }

    #[test]
    fn retryable_statuses_are_transient_only() {
        assert!(RetryPolicy::is_retryable_status(429));
        assert!(RetryPolicy::is_retryable_status(503));
        assert!(!RetryPolicy::is_retryable_status(404));
        assert!(!RetryPolicy::is_retryable_status(200));
    }

    #[test]
    fn speed_tracker_reports_zero_without_data_and_eta() {
        let tracker = SpeedTracker::default();
        assert_eq!(tracker.bytes_per_second(), 0);
        assert_eq!(tracker.eta_seconds(0, 100), None);
        assert_eq!(tracker.eta_seconds(100, 100), None);
    }
}
