use serde::{Deserialize, Serialize};
use std::{
    num::NonZeroU32,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;

const MAX_PIECE_BYTES: u32 = 16 * 1024;

#[derive(Default, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitsConfig {
    pub upload_bps: Option<NonZeroU32>,
    pub download_bps: Option<NonZeroU32>,
}

#[derive(Debug)]
enum BucketStep {
    Consumed,
    Wait(Duration),
    Unlimited,
}

#[derive(Debug)]
struct Bucket {
    rate_bps: u32,
    tokens: f64,
    last_refill: Instant,
}

impl Bucket {
    fn new(rate_bps: u32) -> Self {
        Self {
            rate_bps,
            tokens: f64::from(rate_bps),
            last_refill: Instant::now(),
        }
    }

    fn refill(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        self.last_refill = now;
        if self.rate_bps == 0 {
            self.tokens = 0.0;
            return;
        }
        let capacity = f64::from(self.rate_bps);
        self.tokens = (self.tokens + elapsed * capacity).min(capacity);
    }

    fn step(&mut self, remaining: &mut u32) -> BucketStep {
        self.refill();
        if self.rate_bps == 0 {
            return BucketStep::Unlimited;
        }
        // A request larger than the bucket's one-second burst must not fail
        // with governor's `InsufficientCapacity`. Consume bounded pieces and
        // recompute the piece after every rate change instead.
        let piece = (*remaining).min(self.rate_bps).min(MAX_PIECE_BYTES);
        if self.tokens >= f64::from(piece) {
            self.tokens -= f64::from(piece);
            *remaining -= piece;
            return BucketStep::Consumed;
        }
        let wait = Duration::from_secs_f64(
            (f64::from(piece) - self.tokens) / f64::from(self.rate_bps),
        );
        BucketStep::Wait(wait)
    }
}

struct Limit {
    bucket: Mutex<Bucket>,
    current_bps: AtomicU32,
    changed: watch::Sender<u32>,
}

impl Limit {
    fn new(bps: Option<NonZeroU32>) -> Self {
        let rate_bps = bps.map(|value| value.get()).unwrap_or(0);
        let (changed, _) = watch::channel(rate_bps);
        Self {
            bucket: Mutex::new(Bucket::new(rate_bps)),
            current_bps: AtomicU32::new(rate_bps),
            changed,
        }
    }

    async fn acquire(&self, size: NonZeroU32) -> crate::Result<()> {
        let mut remaining = size.get();
        while remaining > 0 {
            let mut changed = self.changed.subscribe();
            let wait = {
                let mut bucket = self.bucket.lock().unwrap();
                match bucket.step(&mut remaining) {
                    BucketStep::Consumed => continue,
                    BucketStep::Unlimited => return Ok(()),
                    BucketStep::Wait(wait) => wait,
                }
            };
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = changed.changed() => {}
            }
        }
        Ok(())
    }

    fn set(&self, limit: Option<NonZeroU32>) {
        let rate_bps = limit.map(|value| value.get()).unwrap_or(0);
        {
            let mut bucket = self.bucket.lock().unwrap();
            bucket.refill();
            bucket.rate_bps = rate_bps;
            bucket.tokens = if rate_bps == 0 {
                0.0
            } else {
                bucket.tokens.min(f64::from(rate_bps))
            };
        }
        self.current_bps.store(rate_bps, Ordering::Relaxed);
        let _ = self.changed.send_replace(rate_bps);
    }

    fn get(&self) -> Option<NonZeroU32> {
        NonZeroU32::new(self.current_bps.load(Ordering::Relaxed))
    }
}

pub struct Limits {
    down: Limit,
    up: Limit,
}

impl Limits {
    pub fn new(config: LimitsConfig) -> Self {
        Self {
            down: Limit::new(config.download_bps),
            up: Limit::new(config.upload_bps),
        }
    }

    pub async fn prepare_for_upload(&self, len: NonZeroU32) -> crate::Result<()> {
        self.up.acquire(len).await
    }

    pub async fn prepare_for_download(&self, len: NonZeroU32) -> crate::Result<()> {
        self.down.acquire(len).await
    }

    pub fn set_upload_bps(&self, bps: Option<NonZeroU32>) {
        self.up.set(bps);
    }

    pub fn set_download_bps(&self, bps: Option<NonZeroU32>) {
        self.down.set(bps);
    }

    pub fn get_upload_bps(&self) -> Option<NonZeroU32> {
        self.up.get()
    }

    pub fn get_download_bps(&self) -> Option<NonZeroU32> {
        self.down.get()
    }

    pub fn get_config(&self) -> LimitsConfig {
        LimitsConfig {
            upload_bps: self.get_upload_bps(),
            download_bps: self.get_download_bps(),
        }
    }
}
