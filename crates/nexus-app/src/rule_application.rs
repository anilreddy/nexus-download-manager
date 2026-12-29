//! Worker-side application of evaluated Phase 6 rules.
//!
//! The pure evaluator lives in `nexus-core`; this module connects its result to
//! the existing queue/category repositories and durable audit store. No rule
//! evaluation starts a transfer or performs network I/O.

use nexus_core::{
    QueueItem, RemoteRule, RemoteRuleEvaluation, TaskOrganisation, Timestamp,
    evaluate_remote_rules,
};
use nexus_storage::{Phase4Repository, RuleAuditRepository};
use uuid::Uuid;

pub struct RuleApplication<'a> {
    phase4: &'a Phase4Repository,
    audit: &'a RuleAuditRepository,
}

impl<'a> RuleApplication<'a> {
    pub fn new(phase4: &'a Phase4Repository, audit: &'a RuleAuditRepository) -> Self {
        Self { phase4, audit }
    }

    pub fn evaluate(
        &self,
        task: &nexus_core::DownloadTask,
        rules: &[RemoteRule],
    ) -> Result<RemoteRuleEvaluation, String> {
        let evaluation = evaluate_remote_rules(task, rules).map_err(|error| error.to_string())?;
        self.validate_queue_targets(&evaluation)?;
        Ok(evaluation)
    }

    /// Validate references before an engine task is created. Destination paths
    /// are resolved by the caller against the canonical download root.
    pub async fn validate_references(
        &self,
        evaluation: &RemoteRuleEvaluation,
    ) -> Result<(), String> {
        self.validate_queue_targets(evaluation)?;
        if let Some(category_id) = evaluation.category_id
            && !self
                .phase4
                .list_categories()
                .await
                .map_err(|error| error.to_string())?
                .iter()
                .any(|category| category.id == category_id)
        {
            return Err("rule destination category does not exist".to_owned());
        }
        for queue_id in [evaluation.bandwidth_queue_id, evaluation.priority_queue_id]
            .into_iter()
            .flatten()
        {
            if self
                .phase4
                .get_queue(queue_id)
                .await
                .map_err(|error| error.to_string())?
                .is_none()
            {
                return Err("rule queue does not exist".to_owned());
            }
        }
        Ok(())
    }

    fn validate_queue_targets(&self, evaluation: &RemoteRuleEvaluation) -> Result<(), String> {
        if let (Some(bandwidth), Some(priority)) = (
            evaluation.bandwidth_queue_id,
            evaluation.priority_queue_id,
        ) && bandwidth != priority
        {
            return Err(
                "bandwidth and priority rule actions must target the same queue".to_owned(),
            );
        }
        Ok(())
    }

    /// Persist category, queue, notification, and audit effects after the task
    /// row exists. The caller cancels/removes a newly created task if this
    /// fails, so an unreviewed rule result is never left running.
    pub async fn apply_metadata(
        &self,
        task_id: Uuid,
        evaluation: &RemoteRuleEvaluation,
    ) -> Result<(), String> {
        self.validate_references(evaluation).await?;

        if let Some(category_id) = evaluation.category_id {
            let mut organisation = self
                .phase4
                .get_organisation(task_id)
                .await
                .map_err(|error| error.to_string())?
                .unwrap_or_else(|| TaskOrganisation::new(task_id));
            organisation.category_id = Some(category_id);
            self.phase4
                .upsert_organisation(&organisation)
                .await
                .map_err(|error| error.to_string())?;
        }

        let queue_id = evaluation
            .priority_queue_id
            .or(evaluation.bandwidth_queue_id);
        if let Some(queue_id) = queue_id {
            let mut items = self
                .phase4
                .list_queue_items()
                .await
                .map_err(|error| error.to_string())?;
            let position = items
                .iter()
                .filter(|item| item.queue_id == queue_id)
                .count();
            let position = u32::try_from(position).map_err(|_| "queue position overflow")?;
            let mut item = items
                .iter_mut()
                .find(|item| item.task_id == task_id)
                .cloned()
                .unwrap_or_else(|| QueueItem::new(task_id, queue_id, position));
            item.queue_id = queue_id;
            item.position = position;
            if evaluation.priority_queue_id == Some(queue_id) {
                item.priority = evaluation.priority.unwrap_or(item.priority);
            }
            self.phase4
                .put_queue_item(&item)
                .await
                .map_err(|error| error.to_string())?;
        }

        if let (Some(queue_id), Some(limit)) = (
            evaluation.bandwidth_queue_id,
            evaluation.bandwidth_limit_bps,
        ) {
            let mut queue = self
                .phase4
                .get_queue(queue_id)
                .await
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "rule queue does not exist".to_owned())?;
            queue.bandwidth_limit_bps = limit;
            queue.updated_at = Timestamp::now();
            self.phase4
                .update_queue(&queue)
                .await
                .map_err(|error| error.to_string())?;
        }

        self.audit
            .set_task_notifications(task_id, &evaluation.notifications)
            .await
            .map_err(|error| error.to_string())?;
        self.audit
            .append(&evaluation.audit)
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}
