use crate::engines::WorkerEngines;
use nexus_core::{
    AllocationRequest, DownloadStatus, DownloadTask, Queue, QueueItem, QueueState, Schedule,
    ScheduleAction, ScheduleTarget, ScheduledOccurrence, Timestamp, allocate_bandwidth,
    due_occurrence, plan_queue_resumes_for_queue, plan_queue_retries_for_queue, plan_queue_starts,
    plan_queue_starts_for_queue,
};
use nexus_storage::{DownloadRepository, Phase4Repository};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Start queued work in deterministic priority/position order. Rule-created
/// tasks enter this path in `Queued` state; ordinary pending tasks retain the
/// engines' existing immediate-start behavior. Every tick also reconciles the
/// rates of already-active tasks, so changing a queue cap takes effect without
/// waiting for another task to be started.
pub async fn run_queue_scheduler(
    engine: &WorkerEngines,
    tasks: &[DownloadTask],
    downloads: &DownloadRepository,
    phase4: &Phase4Repository,
    global_limit: u32,
) -> Result<(), String> {
    let queues = phase4
        .list_queues()
        .await
        .map_err(|error| error.to_string())?;
    let items = phase4
        .list_queue_items()
        .await
        .map_err(|error| error.to_string())?;
    let starts = plan_queue_starts(&queues, &items, tasks, global_limit);
    start_with_queue_rates(engine, tasks, downloads, &queues, &items, starts)
        .await
        .map(|_| ())
}

#[derive(Debug, Default, Eq, PartialEq)]
struct QueueRatePlan {
    /// Zero means unlimited only for an unlimited queue. Limited-queue
    /// allocations are always positive; a zero allocation is never passed to
    /// an engine as an unlimited rate.
    rates: HashMap<Uuid, u64>,
    starts: Vec<Uuid>,
    pause: Vec<Uuid>,
}

fn queue_items_in_order(queue_id: Uuid, items: &[QueueItem]) -> Vec<&QueueItem> {
    let mut items = items
        .iter()
        .filter(|item| item.queue_id == queue_id)
        .collect::<Vec<_>>();
    items.sort_by(|left, right| {
        right
            .priority
            .rank()
            .cmp(&left.priority.rank())
            .then_with(|| left.position.cmp(&right.position))
            .then_with(|| left.task_id.cmp(&right.task_id))
    });
    items
}

fn allocation_request(item: &QueueItem) -> AllocationRequest {
    AllocationRequest {
        task_id: item.task_id,
        queue_id: Some(item.queue_id),
        priority: item.priority,
        queue_limit_bps: 0,
        per_download_limit_bps: 0,
    }
}

/// Build a deterministic rate plan without performing engine or database I/O.
/// Active tasks are allocated first. New starts receive only the remaining
/// queue budget, preventing a high-priority queued task from starving work
/// that is already transferring.
fn plan_queue_rates(
    queues: &[Queue],
    items: &[QueueItem],
    tasks: &[DownloadTask],
    requested_starts: &[Uuid],
) -> QueueRatePlan {
    let requested = requested_starts.iter().copied().collect::<HashSet<_>>();
    let mut plan = QueueRatePlan::default();
    let mut allowed_starts = HashSet::new();

    for queue in queues {
        let queue_items = queue_items_in_order(queue.id, items);
        let active = queue_items
            .iter()
            .filter(|item| {
                tasks
                    .iter()
                    .any(|task| task.id == item.task_id && task.status.is_active())
            })
            .map(|item| item.task_id)
            .collect::<Vec<_>>();
        let requested_for_queue = queue_items
            .iter()
            .filter(|item| requested.contains(&item.task_id) && !active.contains(&item.task_id))
            .map(|item| item.task_id)
            .collect::<Vec<_>>();

        if queue.state != QueueState::Active {
            // A paused/scheduled queue must not leave an active unlimited
            // task running while the worker notices the state change.
            for task_id in active {
                plan.rates.insert(task_id, 1);
                plan.pause.push(task_id);
            }
            continue;
        }

        if queue.bandwidth_limit_bps == 0 {
            for task_id in active.iter().chain(requested_for_queue.iter()) {
                plan.rates.insert(*task_id, 0);
            }
            allowed_starts.extend(requested_for_queue);
            continue;
        }

        let mut remaining_active = active;
        let mut active_rates = HashMap::new();
        let mut queue_paused = false;
        loop {
            if remaining_active.is_empty() {
                break;
            }
            let requests = queue_items
                .iter()
                .filter(|item| remaining_active.contains(&item.task_id))
                .map(|item| allocation_request(item))
                .collect::<Vec<_>>();
            let allocations = allocate_bandwidth(queue.bandwidth_limit_bps, &requests);
            let zero = allocations
                .iter()
                .filter(|allocation| allocation.rate_bps == 0)
                .map(|allocation| allocation.task_id)
                .collect::<HashSet<_>>();
            if zero.is_empty() {
                for allocation in allocations {
                    active_rates.insert(allocation.task_id, allocation.rate_bps);
                    plan.rates.insert(allocation.task_id, allocation.rate_bps);
                }
                break;
            }
            // There are more active tasks than available bytes/second. Pause
            // the lowest-priority zero-share tasks and recompute the shares of
            // the survivors. A zero engine rate would mean unlimited, so the
            // temporary rate is one byte/second while pause takes effect.
            for task_id in &zero {
                plan.rates.insert(*task_id, 1);
                plan.pause.push(*task_id);
            }
            queue_paused = true;
            remaining_active.retain(|task_id| !zero.contains(task_id));
        }

        if queue_paused {
            // Suppress new starts only in the queue whose active tasks need to
            // pause. An unrelated queue must retain its available budget.
            continue;
        }
        let used = active_rates
            .values()
            .fold(0_u64, |total, rate| total.saturating_add(*rate));
        let available = queue.bandwidth_limit_bps.saturating_sub(used);
        let requests = queue_items
            .iter()
            .filter(|item| requested_for_queue.contains(&item.task_id))
            .map(|item| allocation_request(item))
            .collect::<Vec<_>>();
        for allocation in allocate_bandwidth(available, &requests) {
            if allocation.rate_bps > 0 {
                plan.rates.insert(allocation.task_id, allocation.rate_bps);
                allowed_starts.insert(allocation.task_id);
            }
        }
    }

    plan.starts = requested_starts
        .iter()
        .copied()
        .filter(|task_id| allowed_starts.contains(task_id))
        .collect();
    plan.pause.sort();
    plan.pause.dedup();
    plan
}

async fn start_with_queue_rates(
    engine: &WorkerEngines,
    tasks: &[DownloadTask],
    downloads: &DownloadRepository,
    queues: &[Queue],
    items: &[QueueItem],
    starts: Vec<Uuid>,
) -> Result<Vec<Uuid>, String> {
    let plan = plan_queue_rates(queues, items, tasks, &starts);
    for (task_id, rate) in &plan.rates {
        engine
            .set_task_rate_limit(*task_id, tasks, downloads, *rate)
            .await
            .map_err(|error| error.to_string())?;
    }
    for task_id in &plan.pause {
        engine
            .pause(*task_id, tasks, downloads)
            .await
            .map_err(|error| error.to_string())?;
    }
    let starts = plan.starts;
    for task_id in &starts {
        engine
            .resume(*task_id, tasks, downloads)
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(starts)
}

/// Resume one task through the queue-aware path. The rate is assigned before
/// the engine starts, which is important for manual and remote resumes as
/// well as for the periodic scheduler. Unqueued tasks retain their existing
/// engine-level global/per-download limits.
pub async fn resume_task(
    engine: &WorkerEngines,
    task_id: Uuid,
    tasks: &[DownloadTask],
    downloads: &DownloadRepository,
    phase4: &Phase4Repository,
    global_limit: u32,
) -> Result<(), String> {
    let mut all_tasks = downloads
        .list_tasks()
        .await
        .map_err(|error| error.to_string())?;
    for task in tasks {
        if let Some(saved) = all_tasks.iter_mut().find(|saved| saved.id == task.id) {
            // Engine events and remote refreshes can make the worker snapshot
            // newer than SQLite. Prefer that snapshot for lifecycle decisions.
            *saved = task.clone();
        } else {
            all_tasks.push(task.clone());
        }
    }
    let task = all_tasks
        .iter()
        .find(|task| task.id == task_id)
        .cloned()
        .ok_or_else(|| format!("task {task_id} was not found"))?;
    let queues = phase4
        .list_queues()
        .await
        .map_err(|error| error.to_string())?;
    let items = phase4
        .list_queue_items()
        .await
        .map_err(|error| error.to_string())?;
    let Some(item) = items.iter().find(|item| item.task_id == task_id) else {
        return engine
            .resume(task_id, &all_tasks, downloads)
            .await
            .map_err(|error| error.to_string());
    };
    let queue = queues
        .iter()
        .find(|queue| queue.id == item.queue_id)
        .ok_or_else(|| format!("queue {} was not found", item.queue_id))?;
    if queue.state != QueueState::Active {
        return Err(format!("queue {} is not active", queue.id));
    }
    if matches!(
        task.status,
        DownloadStatus::Completed | DownloadStatus::Cancelled
    ) {
        return engine
            .resume(task_id, &all_tasks, downloads)
            .await
            .map_err(|error| error.to_string());
    }
    if task.status.is_active() {
        let plan = plan_queue_rates(&queues, &items, &all_tasks, &[]);
        if plan.pause.contains(&task_id) {
            return Err("queue bandwidth capacity reached".to_owned());
        }
        return start_with_queue_rates(engine, &all_tasks, downloads, &queues, &items, Vec::new())
            .await
            .map(|_| ());
    }
    let starts = match task.status {
        DownloadStatus::Pending | DownloadStatus::Queued => {
            plan_queue_starts_for_queue(&queues, &items, &all_tasks, global_limit, item.queue_id)
        }
        DownloadStatus::Paused => {
            plan_queue_resumes_for_queue(&queues, &items, &all_tasks, global_limit, item.queue_id)
        }
        // Failed tasks use the engines' explicit retry path, but only after
        // the same global and per-queue concurrency budget has a free slot.
        DownloadStatus::Failed => {
            plan_queue_retries_for_queue(&queues, &items, &all_tasks, global_limit, item.queue_id)
        }
        DownloadStatus::Initializing | DownloadStatus::Downloading => Vec::new(),
        DownloadStatus::Completed | DownloadStatus::Cancelled => Vec::new(),
    };
    if !starts.contains(&task_id) {
        return Err("global or queue concurrency limit reached".to_owned());
    }
    let started = start_with_queue_rates(
        engine,
        &all_tasks,
        downloads,
        &queues,
        &items,
        vec![task_id],
    )
    .await?;
    if started.contains(&task_id) {
        Ok(())
    } else {
        Err("queue bandwidth capacity reached".to_owned())
    }
}

struct ScheduleContext<'a> {
    engine: &'a WorkerEngines,
    tasks: &'a [DownloadTask],
    downloads: &'a DownloadRepository,
    phase4: &'a Phase4Repository,
    global_limit: u32,
}

/// Execute at most one due occurrence per schedule and persist the execution
/// instant. Using `now`, rather than the old occurrence timestamp, prevents a
/// restart or a long-running worker from replaying every missed recurrence.
pub async fn run_due_schedules(
    schedules: &mut [Schedule],
    now: Timestamp,
    engine: &WorkerEngines,
    tasks: &[DownloadTask],
    downloads: &DownloadRepository,
    phase4: &Phase4Repository,
    global_limit: u32,
) -> Result<(), String> {
    let context = ScheduleContext {
        engine,
        tasks,
        downloads,
        phase4,
        global_limit,
    };
    let mut errors = Vec::new();
    for schedule in schedules {
        let occurrence = match due_occurrence(schedule, now) {
            Ok(Some(occurrence)) => occurrence,
            Ok(None) => continue,
            Err(error) => {
                errors.push(format!("schedule {}: {error}", schedule.id));
                continue;
            }
        };
        if let Err(error) = execute_schedule(&occurrence, now, &context).await {
            errors.push(format!("schedule {}: {error}", schedule.id));
            continue;
        }
        schedule.last_run_at = Some(now);
        schedule.updated_at = now;
        if let Err(error) = phase4.update_schedule(schedule).await {
            errors.push(format!("schedule {}: {error}", schedule.id));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

async fn execute_schedule(
    occurrence: &ScheduledOccurrence,
    now: Timestamp,
    context: &ScheduleContext<'_>,
) -> Result<(), String> {
    match occurrence.target {
        ScheduleTarget::Task(task_id) => execute_task(occurrence, task_id, context).await,
        ScheduleTarget::Queue(queue_id) => execute_queue(occurrence, queue_id, now, context).await,
    }
}

async fn execute_task(
    occurrence: &ScheduledOccurrence,
    task_id: Uuid,
    context: &ScheduleContext<'_>,
) -> Result<(), String> {
    let task = match context.tasks.iter().find(|task| task.id == task_id) {
        Some(task) => task.clone(),
        None => context
            .downloads
            .get_task(task_id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("scheduled task {task_id} was not found"))?,
    };
    if matches!(
        task.status,
        DownloadStatus::Completed | DownloadStatus::Cancelled
    ) {
        return Ok(());
    }
    match occurrence.action {
        ScheduleAction::Pause => {
            if task.status.is_active() {
                context
                    .engine
                    .pause(task_id, context.tasks, context.downloads)
                    .await
                    .map_err(|error| error.to_string())?;
            }
        }
        ScheduleAction::Start | ScheduleAction::Resume => {
            if !task.status.is_active() {
                resume_task(
                    context.engine,
                    task_id,
                    context.tasks,
                    context.downloads,
                    context.phase4,
                    context.global_limit,
                )
                .await?;
            }
        }
    }
    Ok(())
}

async fn execute_queue(
    occurrence: &ScheduledOccurrence,
    queue_id: Uuid,
    now: Timestamp,
    context: &ScheduleContext<'_>,
) -> Result<(), String> {
    let mut queues = context
        .phase4
        .list_queues()
        .await
        .map_err(|error| error.to_string())?;
    let items = context
        .phase4
        .list_queue_items()
        .await
        .map_err(|error| error.to_string())?;
    let queue_index = queues
        .iter()
        .position(|queue| queue.id == queue_id)
        .ok_or_else(|| format!("scheduled queue {queue_id} was not found"))?;
    match occurrence.action {
        ScheduleAction::Pause => {
            for item in items.iter().filter(|item| item.queue_id == queue_id) {
                if context
                    .tasks
                    .iter()
                    .any(|task| task.id == item.task_id && task.status.is_active())
                {
                    context
                        .engine
                        .pause(item.task_id, context.tasks, context.downloads)
                        .await
                        .map_err(|error| error.to_string())?;
                }
            }
            queues[queue_index].state = QueueState::Paused;
        }
        ScheduleAction::Start | ScheduleAction::Resume => {
            queues[queue_index].state = QueueState::Active;
            queues[queue_index].updated_at = now;
            // Persist the requested state before starting work. If bandwidth
            // is insufficient, the queue is still active but the schedule
            // reports the partial failure instead of silently succeeding.
            context
                .phase4
                .update_queue(&queues[queue_index])
                .await
                .map_err(|error| error.to_string())?;
            let task_ids = if occurrence.action == ScheduleAction::Start {
                plan_queue_starts_for_queue(
                    &queues,
                    &items,
                    context.tasks,
                    context.global_limit,
                    queue_id,
                )
            } else {
                plan_queue_resumes_for_queue(
                    &queues,
                    &items,
                    context.tasks,
                    context.global_limit,
                    queue_id,
                )
            };
            let started = start_with_queue_rates(
                context.engine,
                context.tasks,
                context.downloads,
                &queues,
                &items,
                task_ids.clone(),
            )
            .await?;
            if task_ids.iter().any(|task_id| !started.contains(task_id)) {
                return Err("queue or bandwidth capacity reached".to_owned());
            }
            return Ok(());
        }
    }
    queues[queue_index].updated_at = now;
    context
        .phase4
        .update_queue(&queues[queue_index])
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_core::{
        DownloadEngine, DownloadProtocol, DownloadsConfig, EventBusReceiver, Priority,
        bounded_event_channel,
    };
    use nexus_http::HttpEngine;
    use nexus_storage::Database;
    use std::{
        io::{Read as _, Write as _},
        sync::Arc,
        time::{Duration, Instant},
    };

    fn task(id: Uuid, status: DownloadStatus) -> DownloadTask {
        let mut task = DownloadTask::new(
            "file.bin",
            "https://example.com/file.bin",
            DownloadProtocol::Https,
            "/downloads",
        )
        .unwrap();
        task.id = id;
        task.status = status;
        task
    }

    struct SchedulerHarness {
        _directory: tempfile::TempDir,
        _database: Database,
        downloads: DownloadRepository,
        phase4: Phase4Repository,
        task: DownloadTask,
        http: Arc<HttpEngine>,
        worker: Arc<WorkerEngines>,
        _events: EventBusReceiver,
    }

    fn start_scheduler_server() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                let mut request = Vec::new();
                let mut buffer = [0_u8; 2_048];
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            request.extend_from_slice(&buffer[..read]);
                            if request.windows(4).any(|window| window == b"\r\n\r\n")
                                || request.len() > 16_384
                            {
                                break;
                            }
                        }
                    }
                }
                let is_head = request.starts_with(b"HEAD ");
                let body = vec![7_u8; 1_024];
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"scheduler-v1\"\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                if stream.write_all(headers.as_bytes()).is_err() {
                    continue;
                }
                if !is_head {
                    let _ = stream.write_all(&body);
                }
            }
        });
        format!("http://{address}")
    }

    async fn scheduler_harness(
        source: String,
        with_active_task: bool,
        bandwidth_limit_bps: u64,
    ) -> SchedulerHarness {
        let directory = tempfile::tempdir().unwrap();
        let database = Database::connect(":memory:").await.unwrap();
        let downloads = DownloadRepository::new(database.clone());
        let phase4 = Phase4Repository::new(database.clone());
        let mut queue = Queue::new("Scheduler integration").unwrap();
        queue.max_concurrent = Some(1);
        queue.bandwidth_limit_bps = bandwidth_limit_bps;
        phase4.create_queue(&queue).await.unwrap();

        let mut failed = DownloadTask::new(
            "file",
            source.clone(),
            DownloadProtocol::Http,
            directory.path(),
        )
        .unwrap();
        failed.status = DownloadStatus::Failed;
        downloads.insert_task(&failed).await.unwrap();
        let failed_position = if with_active_task { 1 } else { 0 };
        phase4
            .put_queue_item(&QueueItem::new(
                failed.id,
                queue.id,
                failed_position,
            ))
            .await
            .unwrap();

        if with_active_task {
            let mut active = DownloadTask::new(
                "active",
                source,
                DownloadProtocol::Http,
                directory.path(),
            )
            .unwrap();
            active.status = DownloadStatus::Downloading;
            downloads.insert_task(&active).await.unwrap();
            phase4
                .put_queue_item(&QueueItem::new(active.id, queue.id, 0))
                .await
                .unwrap();
        }

        let (bus, events) = bounded_event_channel(256);
        let http = HttpEngine::with_defaults(DownloadsConfig::default(), None, bus).unwrap();
        let mut queued = failed.clone();
        queued.status = DownloadStatus::Queued;
        http.create_task(queued).await.unwrap();
        if with_active_task {
            let active = downloads
                .list_tasks()
                .await
                .unwrap()
                .into_iter()
                .find(|task| task.id != failed.id && task.status.is_active())
                .unwrap();
            let mut queued = active;
            queued.status = DownloadStatus::Queued;
            http.create_task(queued).await.unwrap();
        }
        let worker = Arc::new(WorkerEngines::new(http.clone(), None).unwrap());
        SchedulerHarness {
            _directory: directory,
            _database: database,
            downloads,
            phase4,
            task: failed,
            http,
            worker,
            _events: events,
        }
    }

    #[test]
    fn active_tasks_receive_budget_before_new_starts() {
        let queue = Queue::new("Work").unwrap();
        let mut queue = queue;
        queue.bandwidth_limit_bps = 100;
        let active_id = Uuid::new_v4();
        let start_id = Uuid::new_v4();
        let items = vec![
            QueueItem::new(active_id, queue.id, 0),
            QueueItem::new(start_id, queue.id, 1),
        ];
        let tasks = vec![
            task(active_id, DownloadStatus::Downloading),
            task(start_id, DownloadStatus::Queued),
        ];
        let plan = plan_queue_rates(&[queue], &items, &tasks, &[start_id]);
        assert_eq!(plan.rates[&active_id], 100);
        assert!(plan.starts.is_empty());
        assert!(plan.pause.is_empty());
    }

    #[test]
    fn zero_allocation_never_becomes_an_unlimited_engine_rate() {
        let queue = Queue::new("Tiny").unwrap();
        let mut queue = queue;
        queue.bandwidth_limit_bps = 1;
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let items = vec![
            QueueItem::new(first, queue.id, 0),
            QueueItem::new(second, queue.id, 1),
        ];
        let tasks = vec![
            task(first, DownloadStatus::Downloading),
            task(second, DownloadStatus::Downloading),
        ];
        let plan = plan_queue_rates(&[queue], &items, &tasks, &[]);
        assert_eq!(plan.pause.len(), 1);
        assert!(plan.pause.contains(&first) || plan.pause.contains(&second));
        assert!(plan.rates.values().all(|rate| *rate > 0));
        assert!(plan.starts.is_empty());
    }

    #[test]
    fn queue_rate_plan_is_deterministic_and_respects_priority() {
        let queue = Queue::new("Work").unwrap();
        let mut queue = queue;
        queue.bandwidth_limit_bps = 1;
        let low = Uuid::new_v4();
        let high = Uuid::new_v4();
        let mut low_item = QueueItem::new(low, queue.id, 0);
        low_item.priority = Priority::Low;
        let mut high_item = QueueItem::new(high, queue.id, 1);
        high_item.priority = Priority::High;
        let items = vec![low_item, high_item];
        let tasks = vec![
            task(low, DownloadStatus::Queued),
            task(high, DownloadStatus::Queued),
        ];
        let first = plan_queue_rates(&[queue.clone()], &items, &tasks, &[low, high]);
        let second = plan_queue_rates(&[queue], &items, &tasks, &[low, high]);
        assert_eq!(first, second);
        assert_eq!(first.rates[&high], 1);
        assert!(!first.starts.contains(&low));
        assert!(!first.rates.contains_key(&low));
    }

    #[test]
    fn one_queues_pause_does_not_suppress_another_queues_start() {
        let mut constrained = Queue::new("Constrained").unwrap();
        constrained.bandwidth_limit_bps = 1;
        let mut independent = Queue::new("Independent").unwrap();
        independent.bandwidth_limit_bps = 100;
        let high = Uuid::new_v4();
        let low = Uuid::new_v4();
        let waiting = Uuid::new_v4();
        let independent_start = Uuid::new_v4();
        let mut high_item = QueueItem::new(high, constrained.id, 0);
        high_item.priority = Priority::High;
        let mut low_item = QueueItem::new(low, constrained.id, 1);
        low_item.priority = Priority::Low;
        let items = vec![
            high_item,
            low_item,
            QueueItem::new(waiting, constrained.id, 2),
            QueueItem::new(independent_start, independent.id, 0),
        ];
        let tasks = vec![
            task(high, DownloadStatus::Downloading),
            task(low, DownloadStatus::Downloading),
            task(waiting, DownloadStatus::Queued),
            task(independent_start, DownloadStatus::Queued),
        ];

        let plan = plan_queue_rates(
            &[constrained, independent],
            &items,
            &tasks,
            &[waiting, independent_start],
        );
        assert_eq!(plan.pause, vec![low]);
        assert!(!plan.starts.contains(&waiting));
        assert!(plan.starts.contains(&independent_start));
        assert!(plan.rates[&independent_start] > 0);
    }

    #[tokio::test]
    async fn failed_retry_respects_queue_concurrency_before_engine_resume() {
        let harness = scheduler_harness("http://127.0.0.1:9/file".to_owned(), true, 0)
            .await;
        let error = resume_task(
            &harness.worker,
            harness.task.id,
            &[],
            &harness.downloads,
            &harness.phase4,
            2,
        )
        .await
        .unwrap_err();
        assert!(error.contains("concurrency"), "{error}");
        assert_eq!(
            harness.http.inspect(harness.task.id).await.unwrap().status,
            DownloadStatus::Queued
        );
    }

    #[tokio::test]
    async fn scheduled_failed_resume_runs_through_queue_aware_engine_path() {
        let mut harness = scheduler_harness(start_scheduler_server(), false, 1_000_000).await;
        let schedule = Schedule::new(
            ScheduleTarget::Task(harness.task.id),
            ScheduleAction::Resume,
            Timestamp::from_unix_millis(1),
            "UTC",
        )
        .unwrap();
        harness.phase4.create_schedule(&schedule).await.unwrap();
        let mut schedules = vec![schedule];

        run_due_schedules(
            &mut schedules,
            Timestamp::now(),
            &harness.worker,
            &[],
            &harness.downloads,
            &harness.phase4,
            2,
        )
        .await
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let current = harness.http.inspect(harness.task.id).await.unwrap();
            if current.status == DownloadStatus::Completed {
                break;
            }
            assert_ne!(current.status, DownloadStatus::Failed, "{:?}", current.error);
            assert!(Instant::now() < deadline, "scheduled retry did not finish");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            harness.http.task_rate_limit(harness.task.id).await.unwrap(),
            1_000_000
        );
        assert!(schedules[0].last_run_at.is_some());
        assert!(
            harness.phase4.list_schedules().await.unwrap()[0]
                .last_run_at
                .is_some()
        );
        let bytes = std::fs::read(harness._directory.path().join("file")).unwrap();
        assert_eq!(bytes, vec![7_u8; 1_024]);
    }
}
