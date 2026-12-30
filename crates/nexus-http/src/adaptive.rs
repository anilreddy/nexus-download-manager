//! Native adaptive range scheduling and connection budgets.
//!
//! The range table is the ownership boundary for segmented writes. A worker
//! may write only while it owns a segment and only through that segment's
//! current end offset. Splitting changes the victim's end and creates a new
//! suffix segment, so no byte can be assigned to two workers.

use nexus_core::Segment;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::Notify;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Shared, synchronized range ownership for one download.
pub struct SegmentTable {
    segments: Vec<Segment>,
    next_index: u32,
    retry_not_before: HashMap<u32, Instant>,
    writing: HashSet<u32>,
    pub changed: Notify,
}

impl SegmentTable {
    pub fn new(mut segments: Vec<Segment>) -> Self {
        for segment in &mut segments {
            segment.worker_id = None;
            segment.speed_bps = 0;
        }
        segments.sort_by_key(|segment| (segment.start, segment.index));
        let next_index = segments
            .iter()
            .map(|segment| segment.index)
            .max()
            .map_or(0, |index| index.saturating_add(1));
        Self {
            segments,
            next_index,
            retry_not_before: HashMap::new(),
            writing: HashSet::new(),
            changed: Notify::new(),
        }
    }

    /// Verify that the table is a exact, non-overlapping partition of the
    /// expected file. This is used before trusting recovered metadata.
    pub fn covers(&self, total: u64) -> bool {
        if total == 0 {
            return self.segments.is_empty();
        }
        let mut next = 0_u64;
        let mut indices = HashSet::new();
        let mut segments = self.segments.iter().collect::<Vec<_>>();
        segments.sort_by_key(|segment| (segment.start, segment.index));
        for segment in segments {
            if !segment.is_valid() || !indices.insert(segment.index) || segment.start != next {
                return false;
            }
            let Some(after) = segment.end.checked_add(1) else {
                return false;
            };
            next = after;
        }
        next == total
    }

    pub fn snapshot(&self) -> Vec<Segment> {
        let mut segments = self.segments.clone();
        segments.sort_by_key(|segment| (segment.start, segment.index));
        segments
    }

    /// Durable snapshot for SQLite. Live worker/speed fields are intentionally
    /// omitted; retry counts remain durable.
    pub fn durable_snapshot(&self) -> Vec<Segment> {
        self.snapshot()
            .into_iter()
            .map(|mut segment| {
                segment.worker_id = None;
                segment.speed_bps = 0;
                segment
            })
            .collect()
    }

    pub fn total_downloaded(&self) -> u64 {
        self.segments.iter().fold(0_u64, |total, segment| {
            total.saturating_add(segment.downloaded_bytes)
        })
    }

    pub fn all_complete(&self) -> bool {
        !self.segments.is_empty() && self.segments.iter().all(Segment::is_complete)
    }

    pub fn clear_live_state(&mut self) {
        for segment in &mut self.segments {
            segment.worker_id = None;
            segment.speed_bps = 0;
        }
        self.retry_not_before.clear();
        self.writing.clear();
        self.changed.notify_waiters();
    }

    /// Claim the largest unassigned range, or split the largest range owned
    /// by another worker when no unassigned range is available. The victim
    /// retains its already downloaded prefix and gives up only the suffix.
    pub fn claim(&mut self, worker_id: u32, min_split: u64) -> Option<Segment> {
        // A worker has one assignment at a time. This also makes accidental
        // double-claims by a stale worker harmless.
        if self
            .segments
            .iter()
            .any(|segment| segment.worker_id == Some(worker_id) && !segment.is_complete())
        {
            return None;
        }
        let now = Instant::now();
        self.retry_not_before.retain(|_, retry_at| *retry_at > now);
        let deferred = |segment: &Segment| {
            self.retry_not_before
                .get(&segment.index)
                .is_some_and(|retry_at| *retry_at > now)
        };

        let unassigned = self
            .segments
            .iter()
            .enumerate()
            .filter(|(_, segment)| {
                segment.worker_id.is_none()
                    && !segment.is_complete()
                    && segment.is_valid()
                    && !deferred(segment)
            })
            // Equal ranges are claimed from the lowest offset first, making
            // scheduling deterministic without changing the largest-range
            // priority.
            .max_by_key(|(_, segment)| {
                (segment.remaining(), std::cmp::Reverse(segment.start))
            })
            .map(|(index, _)| index);
        if let Some(index) = unassigned {
            self.segments[index].worker_id = Some(worker_id);
            self.segments[index].speed_bps = 0;
            let segment = self.segments[index];
            self.changed.notify_waiters();
            return Some(segment);
        }

        let victim = self
            .segments
            .iter()
            .enumerate()
            .filter(|(_, segment)| {
                segment.worker_id.is_some()
                    && segment.worker_id != Some(worker_id)
                    && !segment.is_complete()
                    && segment.is_valid()
                    && !deferred(segment)
                    && !self.writing.contains(&segment.index)
            })
            .max_by_key(|(_, segment)| segment.remaining())
            .map(|(index, _)| index)?;
        let min_split = min_split.max(1);
        let next = self.segments[victim].next_offset();
        let old_end = self.segments[victim].end;
        let remaining = old_end.saturating_sub(next).saturating_add(1);
        if remaining < min_split.saturating_mul(2) {
            return None;
        }
        let split = next.saturating_add(remaining / 2);
        if split <= next || split > old_end {
            return None;
        }
        // Both sides retain at least min_split bytes. In particular, never
        // split a slow tail into ranges that cannot make useful progress.
        if split - next < min_split || old_end - split + 1 < min_split {
            return None;
        }
        self.segments[victim].end = split - 1;
        let index = self.next_index;
        self.next_index = self.next_index.saturating_add(1);
        let stolen = Segment {
            index,
            start: split,
            end: old_end,
            downloaded_bytes: 0,
            worker_id: Some(worker_id),
            retry_count: 0,
            speed_bps: 0,
        };
        self.segments.push(stolen);
        self.changed.notify_waiters();
        Some(stolen)
    }

    pub fn release(&mut self, worker_id: u32) {
        for segment in &mut self.segments {
            if segment.worker_id == Some(worker_id) && !segment.is_complete() {
                segment.worker_id = None;
                segment.speed_bps = 0;
                self.writing.remove(&segment.index);
            }
        }
        self.changed.notify_waiters();
    }

    /// Record durable progress only for the current owner and never allow a
    /// stale worker to move a range backwards or beyond its current end.
    pub fn record_progress(
        &mut self,
        index: u32,
        worker_id: u32,
        downloaded: u64,
        speed_bps: u64,
    ) -> Option<u64> {
        let segment = self
            .segments
            .iter_mut()
            .find(|segment| segment.index == index)?;
        if segment.worker_id != Some(worker_id)
            || !segment.is_valid()
            || downloaded < segment.downloaded_bytes
            || downloaded > segment.len()
        {
            return None;
        }
        if downloaded > segment.downloaded_bytes {
            segment.retry_count = 0;
        }
        segment.downloaded_bytes = downloaded;
        segment.speed_bps = speed_bps;
        self.writing.remove(&index);
        self.changed.notify_waiters();
        Some(self.total_downloaded())
    }

    /// Mark a write as in flight and return the current end offset. The
    /// expected absolute position must still match; otherwise the range was
    /// split while the response was arriving and the chunk must be discarded.
    pub fn begin_write(&mut self, index: u32, worker_id: u32, position: u64) -> Option<u64> {
        let segment = self
            .segments
            .iter_mut()
            .find(|segment| segment.index == index)?;
        if segment.worker_id != Some(worker_id)
            || !segment.is_valid()
            || segment.is_complete()
            || segment.next_offset() != position
        {
            return None;
        }
        self.writing.insert(index);
        Some(segment.end)
    }

    /// Current writable window. The end can have been shrunk by a steal after
    /// the HTTP request was opened, so workers must consult this before every
    /// write rather than trusting their original request range.
    pub fn write_window(&self, index: u32, worker_id: u32) -> Option<(u64, u64)> {
        let segment = self
            .segments
            .iter()
            .find(|segment| segment.index == index)?;
        if segment.worker_id != Some(worker_id) || !segment.is_valid() || segment.is_complete() {
            return None;
        }
        let offset = segment.next_offset();
        (offset <= segment.end).then_some((offset, segment.end))
    }

    pub fn complete(&mut self, index: u32, worker_id: u32) -> bool {
        let Some(segment) = self
            .segments
            .iter_mut()
            .find(|segment| segment.index == index)
        else {
            return false;
        };
        if segment.worker_id != Some(worker_id) || !segment.is_complete() {
            return false;
        }
        segment.worker_id = None;
        segment.speed_bps = 0;
        self.writing.remove(&index);
        self.retry_not_before.remove(&index);
        self.changed.notify_waiters();
        true
    }

    pub fn record_retry(&mut self, index: u32) -> Option<u32> {
        let segment = self
            .segments
            .iter_mut()
            .find(|segment| segment.index == index)?;
        segment.retry_count = segment.retry_count.saturating_add(1);
        segment.worker_id = None;
        segment.speed_bps = 0;
        self.writing.remove(&index);
        Some(segment.retry_count)
    }

    pub fn defer(&mut self, index: u32, delay: Duration) {
        let retry_at = Instant::now() + delay;
        self.retry_not_before
            .entry(index)
            .and_modify(|existing| *existing = (*existing).max(retry_at))
            .or_insert(retry_at);
        self.changed.notify_waiters();
    }

    pub fn next_retry_delay(&self) -> Option<Duration> {
        let now = Instant::now();
        self.retry_not_before
            .values()
            .filter(|retry_at| **retry_at > now)
            .map(|retry_at| retry_at.duration_since(now))
            .min()
    }
}

/// A small adaptive controller. It increases only after a measured 10%
/// improvement, holds on diminishing returns, and backs off after three
/// stagnant samples. All inputs are explicit durations for deterministic tests.
#[derive(Debug)]
pub struct AdaptiveController {
    max: u32,
    adaptive: bool,
    target: u32,
    last_speed: u64,
    samples: u32,
    stagnant: u32,
}

impl AdaptiveController {
    pub fn new(max: u32, adaptive: bool) -> Self {
        let max = max.clamp(1, 32);
        let target = if adaptive { max.min(2) } else { max };
        Self {
            max,
            adaptive,
            target,
            last_speed: 0,
            samples: 0,
            stagnant: 0,
        }
    }

    pub fn target(&self) -> u32 {
        self.target
    }

    pub fn set_max(&mut self, max: u32) {
        self.max = max.clamp(1, 32);
        self.target = self.target.min(self.max).max(1);
        if !self.adaptive {
            self.target = self.max;
        }
    }

    pub fn sample(&mut self, bytes: u64, elapsed: Duration) -> u32 {
        if elapsed.is_zero() {
            return self.target;
        }
        let speed = (bytes as f64 / elapsed.as_secs_f64()) as u64;
        self.samples = self.samples.saturating_add(1);
        if self.samples >= 2 && self.last_speed > 0 {
            let improved = speed as f64 >= self.last_speed as f64 * 1.10;
            if improved && self.target < self.max {
                self.target += 1;
                self.stagnant = 0;
            } else if !improved {
                self.stagnant = self.stagnant.saturating_add(1);
                if self.stagnant >= 3 && self.target > 1 {
                    self.target -= 1;
                    self.stagnant = 0;
                }
            }
        }
        self.last_speed = speed;
        self.target
    }
}

#[derive(Debug)]
struct BudgetState {
    active: u32,
    target: u32,
}

/// Limits how many workers may claim work without counting idle workers as
/// active connections. Target changes wake workers waiting for capacity.
#[derive(Debug)]
pub struct WorkerBudget {
    state: Mutex<BudgetState>,
    pub changed: Notify,
}

impl WorkerBudget {
    pub fn new(target: u32) -> Self {
        Self {
            state: Mutex::new(BudgetState {
                active: 0,
                target: target.max(1),
            }),
            changed: Notify::new(),
        }
    }

    pub fn try_enter(&self) -> bool {
        let mut state = lock(&self.state);
        if state.active >= state.target {
            return false;
        }
        state.active += 1;
        true
    }

    pub fn exit(&self) {
        let mut state = lock(&self.state);
        state.active = state.active.saturating_sub(1);
        self.changed.notify_waiters();
    }

    pub fn set_target(&self, target: u32) {
        lock(&self.state).target = target.max(1);
        self.changed.notify_waiters();
    }

    pub fn target(&self) -> u32 {
        lock(&self.state).target
    }
}

#[derive(Debug)]
struct HostState {
    active: usize,
    limit: u32,
    retry_after: Option<Instant>,
    learned: bool,
}

/// Resizable process-wide connection budget. Unlike a fixed semaphore, this
/// can honor Settings changes while requests are in flight. Permits are
/// returned by RAII on every exit path.
#[derive(Debug)]
pub struct GlobalConnectionBudget {
    state: Mutex<(usize, usize)>,
    pub changed: Notify,
}

impl GlobalConnectionBudget {
    pub fn new(limit: usize) -> Self {
        Self {
            state: Mutex::new((0, limit.max(1))),
            changed: Notify::new(),
        }
    }

    pub fn set_limit(&self, limit: usize) {
        lock(&self.state).1 = limit.max(1);
        self.changed.notify_waiters();
    }

    pub async fn acquire(self: &Arc<Self>) -> GlobalConnectionPermit {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let acquired = {
                let mut state = lock(&self.state);
                if state.0 < state.1 {
                    state.0 += 1;
                    true
                } else {
                    false
                }
            };
            if acquired {
                return GlobalConnectionPermit {
                    budget: self.clone(),
                };
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                _ = &mut notified => {}
            }
        }
    }
}

pub struct GlobalConnectionPermit {
    budget: Arc<GlobalConnectionBudget>,
}

impl Drop for GlobalConnectionPermit {
    fn drop(&mut self) {
        {
            let mut state = lock(&self.budget.state);
            state.0 = state.0.saturating_sub(1);
        }
        self.budget.changed.notify_waiters();
    }
}

/// Per-authority connection budget. Rejections lower the learned limit and
/// optionally impose a Retry-After cooldown for subsequent workers.
#[derive(Debug)]
pub struct HostLimits {
    states: Mutex<HashMap<String, HostState>>,
    changed: Notify,
}

impl Default for HostLimits {
    fn default() -> Self {
        Self::new()
    }
}

impl HostLimits {
    pub fn new() -> Self {
        Self {
            states: Mutex::new(HashMap::new()),
            changed: Notify::new(),
        }
    }

    pub fn limit(&self, host: &str) -> Option<u32> {
        lock(&self.states)
            .get(host)
            .filter(|state| state.learned)
            .map(|state| state.limit)
    }

    pub fn retry_delay(&self, host: &str) -> Option<Duration> {
        let now = Instant::now();
        lock(&self.states)
            .get(host)
            .and_then(|state| state.retry_after)
            .filter(|retry_at| *retry_at > now)
            .map(|retry_at| retry_at.duration_since(now))
    }

    pub fn set_limit(&self, host: &str, limit: u32) {
        let mut states = lock(&self.states);
        states
            .entry(host.to_owned())
            .and_modify(|state| {
                state.limit = state.limit.min(limit.clamp(1, 32));
                state.learned = true;
            })
            .or_insert_with(|| HostState {
                active: 0,
                limit: limit.clamp(1, 32),
                retry_after: None,
                learned: true,
            });
        self.changed.notify_waiters();
    }

    pub async fn acquire(self: &Arc<Self>, host: String, cap: u32) -> HostPermit {
        let cap = cap.clamp(1, 32);
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let step = {
                let mut states = lock(&self.states);
                let state = states.entry(host.clone()).or_insert_with(|| HostState {
                    active: 0,
                    limit: 32,
                    retry_after: None,
                    learned: false,
                });
                let now = Instant::now();
                if state.retry_after.is_some_and(|retry_at| retry_at <= now) {
                    state.retry_after = None;
                }
                if let Some(retry_at) = state.retry_after {
                    AcquireStep::Wait(retry_at.duration_since(now))
                } else if state.active < usize::try_from(state.limit.min(cap)).unwrap_or(usize::MAX)
                {
                    state.active += 1;
                    AcquireStep::Acquired
                } else {
                    // A bounded wait also covers a limit change that did not
                    // happen to deliver a notification to this waiter.
                    AcquireStep::Wait(Duration::from_millis(50))
                }
            };
            match step {
                AcquireStep::Acquired => {
                    return HostPermit {
                        limits: self.clone(),
                        host,
                    };
                }
                AcquireStep::Wait(wait) => {
                    tokio::select! {
                        _ = tokio::time::sleep(wait) => {}
                        _ = &mut notified => {}
                    }
                }
            }
        }
    }

    pub fn reject(&self, host: &str, retry_after: Option<Duration>) -> u32 {
        let limit = {
            let mut states = lock(&self.states);
            let state = states.entry(host.to_owned()).or_insert_with(|| HostState {
                active: 0,
                limit: 32,
                retry_after: None,
                learned: false,
            });
            let active_limit = state.active.saturating_sub(1).max(1) as u32;
            state.limit = state.limit.min(active_limit).clamp(1, 32);
            state.learned = true;
            if let Some(delay) = retry_after {
                let retry_at = Instant::now() + delay;
                state.retry_after = Some(
                    state
                        .retry_after
                        .map_or(retry_at, |existing| existing.max(retry_at)),
                );
            }
            state.limit
        };
        self.changed.notify_waiters();
        limit
    }
}

enum AcquireStep {
    Acquired,
    Wait(Duration),
}

/// RAII permit: dropping it always returns the host slot, including on a
/// cancelled request or a disk error.
pub struct HostPermit {
    limits: Arc<HostLimits>,
    host: String,
}

impl Drop for HostPermit {
    fn drop(&mut self) {
        let mut states = lock(&self.limits.states);
        if let Some(state) = states.get_mut(&self.host) {
            state.active = state.active.saturating_sub(1);
        }
        drop(states);
        self.limits.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_core::segment_boundaries;

    fn assert_partition(table: &SegmentTable, total: u64) {
        let segments = table.snapshot();
        assert!(table.covers(total));
        let mut next = 0;
        for segment in segments {
            assert_eq!(segment.start, next);
            assert!(segment.is_valid());
            next = segment.end + 1;
        }
        assert_eq!(next, total);
    }

    #[test]
    fn idle_workers_take_largest_range_and_split_without_overlap() {
        let mut table = SegmentTable::new(segment_boundaries(4_000_000, 2, 100_000));
        let first = table.claim(0, 100_000).unwrap();
        let second = table.claim(1, 100_000).unwrap();
        assert_eq!(first.start, 0);
        assert_eq!(second.start, 2_000_000);
        let stolen = table.claim(2, 100_000).unwrap();
        assert!(stolen.start > second.start);
        assert!(stolen.end >= stolen.start);
        assert_partition(&table, 4_000_000);
        assert!(table.write_window(second.index, 1).is_some());
        assert!(table.write_window(second.index, 2).is_none());
    }

    #[test]
    fn small_tail_is_not_split_and_retry_is_deferred() {
        let mut table = SegmentTable::new(vec![Segment::new(0, 0, 199)]);
        let assignment = table.claim(0, 100).unwrap();
        table.record_progress(assignment.index, 0, 150, 10).unwrap();
        assert!(table.claim(1, 100).is_none());
        table.release(0);
        table.record_retry(assignment.index).unwrap();
        table.defer(assignment.index, Duration::from_secs(60));
        assert!(table.claim(1, 100).is_none());
        assert!(table.next_retry_delay().is_some());
    }

    #[test]
    fn adaptive_controller_ramps_conservatively_and_backs_off() {
        let mut controller = AdaptiveController::new(8, true);
        assert_eq!(controller.target(), 2);
        controller.sample(100, Duration::from_secs(1));
        assert_eq!(controller.target(), 2);
        controller.sample(200, Duration::from_secs(1));
        assert_eq!(controller.target(), 3);
        for _ in 0..3 {
            controller.sample(200, Duration::from_secs(1));
        }
        assert!(controller.target() < 3);
        controller.set_max(1);
        assert_eq!(controller.target(), 1);
    }

    #[tokio::test]
    async fn global_budget_resizes_and_releases_permits() {
        let budget = Arc::new(GlobalConnectionBudget::new(1));
        let first = budget.acquire().await;
        assert!(
            tokio::time::timeout(Duration::from_millis(20), budget.acquire())
                .await
                .is_err()
        );
        drop(first);
        let second = tokio::time::timeout(Duration::from_secs(1), budget.acquire())
            .await
            .unwrap();
        budget.set_limit(2);
        let third = budget.acquire().await;
        drop(third);
        drop(second);
    }

    #[tokio::test]
    async fn host_limit_is_learned_only_when_configured_or_rejected() {
        let limits = Arc::new(HostLimits::new());
        assert_eq!(limits.limit("example"), None);
        let permit = limits.clone().acquire("example".to_owned(), 4).await;
        assert_eq!(limits.limit("example"), None);
        drop(permit);
        limits.set_limit("example", 2);
        assert_eq!(limits.limit("example"), Some(2));
        limits.set_limit("example", 8);
        assert_eq!(limits.limit("example"), Some(2));
    }

    #[test]
    fn recovered_ranges_must_cover_exact_file() {
        let table = SegmentTable::new(vec![Segment::new(0, 0, 99)]);
        assert!(!table.covers(101));
        assert!(table.covers(100));

        let duplicate = SegmentTable::new(vec![Segment::new(0, 0, 49), Segment::new(0, 50, 99)]);
        assert!(!duplicate.covers(100));

        let invalid_progress = SegmentTable::new(vec![Segment {
            downloaded_bytes: 101,
            ..Segment::new(0, 0, 99)
        }]);
        assert!(!invalid_progress.covers(100));
    }
}
