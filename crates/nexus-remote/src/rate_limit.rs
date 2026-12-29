use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};

const DEFAULT_CAPACITY: u32 = 60;
const DEFAULT_REFILL_PER_SECOND: f64 = 6.0;
const DEFAULT_MAX_CLIENTS: usize = 1024;

#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<LimiterState>>,
}

struct LimiterState {
    buckets: HashMap<String, Bucket>,
    capacity: f64,
    refill_per_second: f64,
    max_clients: usize,
}

struct Bucket {
    tokens: f64,
    updated_at: Instant,
}

impl RateLimiter {
    pub fn new(capacity: u32, refill_per_second: f64, max_clients: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(LimiterState {
                buckets: HashMap::new(),
                capacity: f64::from(capacity.max(1)),
                refill_per_second: refill_per_second.max(0.001),
                max_clients: max_clients.max(1),
            })),
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(
            DEFAULT_CAPACITY,
            DEFAULT_REFILL_PER_SECOND,
            DEFAULT_MAX_CLIENTS,
        )
    }

    /// Return false once the client's bounded token bucket is exhausted.
    /// The client map itself is capped to prevent memory growth from spoofed or
    /// changing source addresses.
    pub fn check(&self, client: &str) -> bool {
        let now = Instant::now();
        let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        if !state.buckets.contains_key(client) && state.buckets.len() >= state.max_clients {
            return false;
        }
        let capacity = state.capacity;
        let refill_per_second = state.refill_per_second;
        let bucket = state.buckets.entry(client.to_owned()).or_insert(Bucket {
            tokens: capacity,
            updated_at: now,
        });
        let elapsed = now.duration_since(bucket.updated_at).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * refill_per_second).min(capacity);
        bucket.updated_at = now;
        if bucket.tokens < 1.0 {
            return false;
        }
        bucket.tokens -= 1.0;
        true
    }

    pub fn clear(&self) {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .buckets
            .clear();
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::with_defaults()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_per_client_and_bounded() {
        let limiter = RateLimiter::new(2, 0.001, 2);
        assert!(limiter.check("one"));
        assert!(limiter.check("one"));
        assert!(!limiter.check("one"));
        assert!(limiter.check("two"));
        assert!(!limiter.check("three"));
        limiter.clear();
        assert!(limiter.check("three"));
    }

    #[test]
    fn tokens_refill_without_unbounded_growth() {
        let limiter = RateLimiter::new(1, 1000.0, 8);
        assert!(limiter.check("client"));
        assert!(!limiter.check("client"));
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert!(limiter.check("client"));
    }
}
