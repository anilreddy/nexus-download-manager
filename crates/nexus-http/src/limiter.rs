//! Token-bucket speed limiter. A limit of 0 means unlimited. The bucket
//! refills continuously at the configured rate and caps at one second of
//! burst so a long idle period cannot dump a burst into the network.

use std::{
    fmt,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::watch;

const MAX_PIECE_BYTES: u64 = 16 * 1024;

#[derive(Debug)]
pub struct TokenBucket {
    rate_bps: u64,
    tokens: f64,
    last_refill: Instant,
}

#[derive(Debug)]
enum BucketStep {
    Consumed,
    Wait(Duration),
    Unlimited,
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

    fn refill(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        self.last_refill = now;
        if self.rate_bps == 0 {
            self.tokens = 0.0;
            return;
        }
        let capacity = self.rate_bps as f64;
        self.tokens = (self.tokens + elapsed * capacity).min(capacity);
    }

    pub fn set_rate(&mut self, rate_bps: u64) {
        self.refill();
        self.rate_bps = rate_bps;
        self.tokens = if rate_bps == 0 {
            0.0
        } else {
            self.tokens.min(rate_bps as f64)
        };
    }

    /// Consume one bounded piece, or report how long this waiter must wait.
    /// Tokens are never allowed to become negative; cancelled waits therefore
    /// leave the shared bucket in a consistent state.
    fn step(&mut self, remaining: &mut u64) -> BucketStep {
        self.refill();
        if self.rate_bps == 0 {
            return BucketStep::Unlimited;
        }
        let piece = (*remaining).min(self.rate_bps).min(MAX_PIECE_BYTES);
        if self.tokens >= piece as f64 {
            self.tokens -= piece as f64;
            *remaining -= piece;
            return BucketStep::Consumed;
        }
        let wait = Duration::from_secs_f64(
            (piece as f64 - self.tokens) / self.rate_bps as f64,
        );
        BucketStep::Wait(wait)
    }

    /// Wait until `bytes` tokens are available, then consume them.
    /// Returns immediately for unlimited buckets. Large requests are consumed
    /// in bounded pieces so lowering the rate also bounds the next wait.
    pub async fn acquire(&mut self, mut bytes: u64) {
        while bytes > 0 {
            match self.step(&mut bytes) {
                BucketStep::Consumed => {}
                BucketStep::Wait(wait) => tokio::time::sleep(wait).await,
                BucketStep::Unlimited => return,
            }
        }
    }
}

/// A shareable limiter wrapping a token bucket. Segment tasks and
/// single-stream downloads share one instance per scope (global, per-download
/// or queue) so the cap is enforced across all concurrent streams. Rate
/// changes wake existing waiters and never require holding a lock across a
/// sleep.
pub struct SharedLimiter {
    bucket: Mutex<TokenBucket>,
    rate_changed: watch::Sender<u64>,
}

impl fmt::Debug for SharedLimiter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SharedLimiter")
            .field("rate_bps", &self.bucket.lock().unwrap().rate_bps)
            .finish()
    }
}

impl SharedLimiter {
    pub fn new(rate_bps: u64) -> Self {
        let (rate_changed, _) = watch::channel(rate_bps);
        Self {
            bucket: Mutex::new(TokenBucket::new(rate_bps)),
            rate_changed,
        }
    }

    pub fn unlimited() -> Self {
        Self::new(0)
    }

    pub async fn acquire(&self, mut bytes: u64) {
        while bytes > 0 {
            // Subscribe before reading the bucket. A concurrent rate change
            // either wakes this select or is already reflected in the step.
            let mut rate_changed = self.rate_changed.subscribe();
            let wait = {
                let mut bucket = self.bucket.lock().unwrap();
                match bucket.step(&mut bytes) {
                    BucketStep::Consumed => continue,
                    BucketStep::Unlimited => return,
                    BucketStep::Wait(wait) => wait,
                }
            };
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = rate_changed.changed() => {}
            }
        }
    }

    pub fn set_rate(&self, rate_bps: u64) {
        self.bucket.lock().unwrap().set_rate(rate_bps);
        let _ = self.rate_changed.send_replace(rate_bps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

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

    #[tokio::test]
    async fn shared_rate_change_wakes_a_large_wait() {
        let limiter = Arc::new(SharedLimiter::new(1));
        let waiting = {
            let limiter = limiter.clone();
            tokio::spawn(async move { limiter.acquire(1_024).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        limiter.set_rate(1_000_000);
        tokio::time::timeout(Duration::from_millis(500), waiting)
            .await
            .unwrap()
            .unwrap();
    }
}
