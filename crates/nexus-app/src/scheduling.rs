use crate::engines::WorkerEngines;
use nexus_core::{
    DownloadStatus, DownloadTask, QueueState, Schedule, ScheduleAction, ScheduleTarget,
    ScheduledOccurrence, Timestamp, due_occurrence, plan_queue_resumes, plan_queue_starts,
};
use nexus_storage::{DownloadRepository, Phase4Repository};
use uuid::Uuid;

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
        ScheduleTarget::Queue(queue_id) => {
            execute_queue(occurrence, queue_id, now, context).await
        }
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
            for task_id in task_ids {
                context
                    .engine
                    .resume(task_id, context.tasks, context.downloads)
                    .await
                    .map_err(|error| error.to_string())?;
            }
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
