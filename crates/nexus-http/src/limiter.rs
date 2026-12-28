//! Token-bucket speed limiter. A limit of 0 means unlimited. The bucket
//! refills continuously at the configured rate and caps at one second of
//! burst so a long idle period cannot dump a burst into the network.

use std::time::{Duration, Instant};
use tokio::sync::Mutex;

#[derive(Debug)]
pub struct TokenBucket {
    rate_bps: u64,
    tokens: f64,
    last_refill: Instant,
}

impl TokenBucket {
    pub fn new(rate_bps: u64) -> Self {
        Self {
            rate_bps,
            tokens: rate_bps as f64,
            last_refill: Instant::now(),
        }
    }

    pub fn unlimited() -> Self {
        Self::new(0)
    }

    pub const fn is_limited(&self) -> bool {
        self.rate_bps > 0
    }

    pub fn set_rate(&mut self, rate_bps: u64) {
        self.rate_bps = rate_bps;
        self.tokens = self.tokens.min(rate_bps as f64);
    }

    /// Wait until `bytes` tokens are available, then consume them.
    /// Returns immediately for unlimited buckets.
    pub async fn acquire(&mut self, bytes: u64) {
        if self.rate_bps == 0 || bytes == 0 {
            return;
        }
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        self.last_refill = now;
        let capacity = self.rate_bps as f64;
        self.tokens = (self.tokens + elapsed * capacity).min(capacity);
        self.tokens -= bytes as f64;
        if self.tokens < 0.0 {
            let wait = Duration::from_secs_f64(-self.tokens / capacity);
            tokio::time::sleep(wait).await;
            self.tokens = 0.0;
            self.last_refill = Instant::now();
        }
    }
}

/// A shareable limiter wrapping a token bucket in a mutex. Segment tasks
/// and single-stream downloads share one instance per scope (global or
/// per-download) so the cap is enforced across all concurrent streams.
#[derive(Debug)]
pub struct SharedLimiter {
    bucket: Mutex<TokenBucket>,
}

impl SharedLimiter {
    pub fn new(rate_bps: u64) -> Self {
        Self {
            bucket: Mutex::new(TokenBucket::new(rate_bps)),
        }
    }

    pub fn unlimited() -> Self {
        Self::new(0)
    }

    pub async fn acquire(&self, bytes: u64) {
        self.bucket.lock().await.acquire(bytes).await;
    }

    pub async fn set_rate(&self, rate_bps: u64) {
        self.bucket.lock().await.set_rate(rate_bps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unlimited_bucket_never_waits() {
        let start = Instant::now();
        TokenBucket::unlimited().acquire(10_000_000).await;
        assert!(start.elapsed() < Duration::from_millis(50));
    }

    #[tokio::test]
    async fn limited_bucket_throttles() {
        let mut bucket = TokenBucket::new(1_000);
        let start = Instant::now();
        bucket.acquire(2_000).await;
        assert!(start.elapsed() >= Duration::from_millis(900));
    }
}
