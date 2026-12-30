use crate::engines::WorkerEngines;
use nexus_core::{
    AllocationRequest, DownloadStatus, DownloadTask, Queue, QueueItem, QueueState, Schedule,
    ScheduleAction, ScheduleTarget, ScheduledOccurrence, Timestamp, allocate_bandwidth,
    due_occurrence, plan_queue_resumes, plan_queue_starts,
};
use std::collections::HashMap;
use nexus_storage::{DownloadRepository, Phase4Repository};
use uuid::Uuid;

/// Start queued work in deterministic priority/position order. Rule-created
/// tasks enter this path in `Queued` state; ordinary pending tasks retain the
/// engines' existing immediate-start behavior. Bandwidth-limited queues receive
/// an allocation before each resume, and active tasks already consume budget.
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
    let unqueued_active = tasks
        .iter()
        .filter(|task| task.status.is_active() && !items.iter().any(|item| item.task_id == task.id))
        .count();
    let unqueued_active = u32::try_from(unqueued_active).unwrap_or(u32::MAX);
    let queued_global_limit = global_limit.saturating_sub(unqueued_active);
    let starts = plan_queue_starts(&queues, &items, tasks, queued_global_limit);
    if starts.is_empty() {
        return Ok(());
    }

    start_with_queue_rates(engine, tasks, downloads, &queues, &items, starts).await
}

async fn start_with_queue_rates(
    engine: &WorkerEngines,
    tasks: &[DownloadTask],
    downloads: &DownloadRepository,
    queues: &[Queue],
    items: &[QueueItem],
    starts: Vec<Uuid>,
) -> Result<(), String> {
    let mut allocations = HashMap::new();
    for queue in queues {
        if queue.bandwidth_limit_bps == 0 {
            continue;
        }
        let mut active_rate = 0_u64;
        let mut active_unlimited = false;
        for item in items.iter().filter(|item| item.queue_id == queue.id) {
            let Some(task) = tasks.iter().find(|task| task.id == item.task_id) else {
                continue;
            };
            if !task.status.is_active() {
                continue;
            }
            let rate = engine
                .task_rate_limit(task.id, tasks, downloads)
                .await
                .map_err(|error| error.to_string())?;
            active_unlimited |= rate == 0;
            active_rate = active_rate.saturating_add(rate);
        }
        // An already-active unlimited task makes it unsafe to infer remaining
        // capacity. Leave it alone and do not start another limited task.
        if active_unlimited || active_rate >= queue.bandwidth_limit_bps {
            continue;
        }
        let available = queue.bandwidth_limit_bps - active_rate;
        let requests = starts
            .iter()
            .filter_map(|task_id| {
                let item = items
                    .iter()
                    .find(|item| item.task_id == *task_id && item.queue_id == queue.id)?;
                Some(AllocationRequest {
                    task_id: *task_id,
                    queue_id: Some(queue.id),
                    priority: item.priority,
                    queue_limit_bps: 0,
                    per_download_limit_bps: 0,
                })
            })
            .collect::<Vec<_>>();
        if requests.is_empty() {
            continue;
        }
        for allocation in allocate_bandwidth(available, &requests) {
            if allocation.rate_bps > 0 {
                allocations.insert(allocation.task_id, allocation.rate_bps);
            }
        }
    }

    for task_id in starts {
        let Some(item) = items.iter().find(|item| item.task_id == task_id) else {
            continue;
        };
        let Some(queue) = queues.iter().find(|queue| queue.id == item.queue_id) else {
            continue;
        };
        let rate = if queue.bandwidth_limit_bps == 0 {
            0
        } else {
            let Some(rate) = allocations.get(&task_id).copied() else {
                continue;
            };
            rate
        };
        engine
            .set_task_rate_limit(task_id, tasks, downloads, rate)
            .await
            .map_err(|error| error.to_string())?;
        engine
            .resume(task_id, tasks, downloads)
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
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
                context
                    .engine
                    .resume(task_id, context.tasks, context.downloads)
                    .await
                    .map_err(|error| error.to_string())?;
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
    let mut queue = context
        .phase4
        .get_queue(queue_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("scheduled queue {queue_id} was not found"))?;
    let items = context
        .phase4
        .list_queue_items_for(queue_id)
        .await
        .map_err(|error| error.to_string())?;
    match occurrence.action {
        ScheduleAction::Pause => {
            for item in &items {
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
            queue.state = QueueState::Paused;
        }
        ScheduleAction::Start | ScheduleAction::Resume => {
            queue.state = QueueState::Active;
            let queues = std::slice::from_ref(&queue);
            let task_ids = if occurrence.action == ScheduleAction::Start {
                plan_queue_starts(queues, &items, context.tasks, context.global_limit)
            } else {
                plan_queue_resumes(queues, &items, context.tasks, context.global_limit)
            };
            start_with_queue_rates(
                context.engine,
                context.tasks,
                context.downloads,
                queues,
                &items,
                task_ids,
            )
            .await?;
        }
    }
    queue.updated_at = now;
    context
        .phase4
        .update_queue(&queue)
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}
