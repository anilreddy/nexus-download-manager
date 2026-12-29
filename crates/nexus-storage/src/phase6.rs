//! Persistent, append-only audit records for deterministic remote rules.
//!
//! Rule definitions live in the versioned `UserSettings` JSON document. This
//! repository stores only the evaluation audit trail; it never stores source
//! URLs, credentials, downloaded content, or resume metadata.

use super::{Database, StorageError};
use nexus_core::{NotificationCategory, RemoteRuleAuditEntry, RemoteRuleNotification, Timestamp};
use sqlx::FromRow;
use uuid::Uuid;

const MAX_AUDIT_BATCH: usize = 4_096;
const MAX_AUDIT_ACTION_BYTES: usize = 64;

/// One durable audit row. `id` is database-assigned and provides a stable
/// ordering independent of the per-evaluation sequence number.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleAuditRecord {
    pub id: u64,
    pub entry: RemoteRuleAuditEntry,
    pub recorded_at: Timestamp,
}

#[derive(Debug, FromRow)]
struct AuditRow {
    id: i64,
    evaluation_sequence: i64,
    task_id: String,
    rule_id: String,
    action_index: i64,
    action: String,
    conflict: i64,
    recorded_at: i64,
}

impl AuditRow {
    fn into_record(self) -> Result<RuleAuditRecord, StorageError> {
        let id = u64::try_from(self.id)
            .map_err(|_| StorageError::InvalidTask("negative audit id".to_owned()))?;
        let evaluation_sequence = u64::try_from(self.evaluation_sequence)
            .map_err(|_| StorageError::InvalidTask("negative audit sequence".to_owned()))?;
        let action_index = usize::try_from(self.action_index)
            .map_err(|_| StorageError::InvalidTask("negative audit action index".to_owned()))?;
        if self.action.len() > MAX_AUDIT_ACTION_BYTES || self.action.chars().any(char::is_control) {
            return Err(StorageError::InvalidTask(
                "invalid stored audit action".to_owned(),
            ));
        }
        let conflict = match self.conflict {
            0 => false,
            1 => true,
            _ => {
                return Err(StorageError::InvalidTask(
                    "invalid stored audit conflict flag".to_owned(),
                ));
            }
        };
        Ok(RuleAuditRecord {
            id,
            entry: RemoteRuleAuditEntry {
                sequence: evaluation_sequence,
                task_id: parse_uuid(&self.task_id)?,
                rule_id: parse_uuid(&self.rule_id)?,
                action_index,
                action: self.action,
                conflict,
            },
            recorded_at: Timestamp::from_unix_millis(self.recorded_at),
        })
    }
}

#[derive(Clone, Debug)]
pub struct RuleAuditRepository {
    database: Database,
}

impl RuleAuditRepository {
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    /// Append one evaluation's audit entries atomically. The database ID, not
    /// the caller-provided sequence, determines durable log ordering.
    pub async fn append(&self, entries: &[RemoteRuleAuditEntry]) -> Result<(), StorageError> {
        if entries.len() > MAX_AUDIT_BATCH {
            return Err(StorageError::InvalidTask(
                "rule audit batch exceeds the safety limit".to_owned(),
            ));
        }
        let recorded_at = Timestamp::now().as_unix_millis();
        let mut transaction = self.database.pool().begin().await?;
        for entry in entries {
            if entry.action.is_empty()
                || entry.action.len() > MAX_AUDIT_ACTION_BYTES
                || entry.action.chars().any(char::is_control)
            {
                transaction.rollback().await?;
                return Err(StorageError::InvalidTask(
                    "rule audit action is empty, too long, or contains controls".to_owned(),
                ));
            }
            let sequence =
                i64::try_from(entry.sequence).map_err(|_| StorageError::ValueOutOfRange {
                    field: "rule_audit.sequence",
                })?;
            let action_index =
                i64::try_from(entry.action_index).map_err(|_| StorageError::ValueOutOfRange {
                    field: "rule_audit.action_index",
                })?;
            sqlx::query(
                "INSERT INTO remote_rule_audit (evaluation_sequence, task_id, rule_id, action_index, action, conflict, recorded_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(sequence)
            .bind(entry.task_id.to_string())
            .bind(entry.rule_id.to_string())
            .bind(action_index)
            .bind(&entry.action)
            .bind(i64::from(entry.conflict))
            .bind(recorded_at)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    /// Return the oldest matching records up to `limit`. A zero limit returns
    /// an empty page; callers should enforce a small upper bound at the API.
    pub async fn list(
        &self,
        task_id: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<RuleAuditRecord>, StorageError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let limit = i64::try_from(limit).map_err(|_| StorageError::ValueOutOfRange {
            field: "rule_audit.limit",
        })?;
        let rows = match task_id {
            Some(task_id) => {
                sqlx::query_as::<_, AuditRow>(
                    "SELECT id, evaluation_sequence, task_id, rule_id, action_index, action, conflict, recorded_at FROM remote_rule_audit WHERE task_id = ? ORDER BY id ASC LIMIT ?",
                )
                .bind(task_id.to_string())
                .bind(limit)
                .fetch_all(self.database.pool())
                .await?
            }
            None => {
                sqlx::query_as::<_, AuditRow>(
                    "SELECT id, evaluation_sequence, task_id, rule_id, action_index, action, conflict, recorded_at FROM remote_rule_audit ORDER BY id ASC LIMIT ?",
                )
                .bind(limit)
                .fetch_all(self.database.pool())
                .await?
            }
        };
        rows.into_iter().map(AuditRow::into_record).collect()
    }

    /// Replace a task's rule-driven notification overrides atomically. Categories
    /// absent from the new evaluation return to the global user preference.
    pub async fn set_task_notifications(
        &self,
        task_id: Uuid,
        notifications: &[RemoteRuleNotification],
    ) -> Result<(), StorageError> {
        let recorded_at = Timestamp::now().as_unix_millis();
        let mut transaction = self.database.pool().begin().await?;
        sqlx::query("DELETE FROM remote_task_notifications WHERE task_id = ?")
            .bind(task_id.to_string())
            .execute(&mut *transaction)
            .await?;
        for notification in notifications {
            sqlx::query(
                "INSERT INTO remote_task_notifications (task_id, category, enabled, recorded_at) VALUES (?, ?, ?, ?)",
            )
            .bind(task_id.to_string())
            .bind(notification.category.as_str())
            .bind(i64::from(notification.enabled))
            .bind(recorded_at)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    /// `None` means that no rule override exists and global preferences apply.
    pub async fn task_notification_enabled(
        &self,
        task_id: Uuid,
        category: NotificationCategory,
    ) -> Result<Option<bool>, StorageError> {
        let enabled = sqlx::query_scalar::<_, i64>(
            "SELECT enabled FROM remote_task_notifications WHERE task_id = ? AND category = ?",
        )
        .bind(task_id.to_string())
        .bind(category.as_str())
        .fetch_optional(self.database.pool())
        .await?;
        enabled
            .map(|value| match value {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(StorageError::InvalidTask(
                    "invalid stored notification flag".to_owned(),
                )),
            })
            .transpose()
    }
}

fn parse_uuid(value: &str) -> Result<Uuid, StorageError> {
    Uuid::parse_str(value).map_err(|error| StorageError::InvalidTask(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_core::RemoteRuleAuditEntry;

    fn entry(task_id: Uuid, sequence: u64) -> RemoteRuleAuditEntry {
        RemoteRuleAuditEntry {
            sequence,
            task_id,
            rule_id: Uuid::from_u128(42),
            action_index: 0,
            action: "destination".to_owned(),
            conflict: sequence % 2 == 1,
        }
    }

    #[tokio::test]
    async fn audit_rows_are_durable_and_ordered() {
        let database = Database::connect(":memory:").await.unwrap();
        let repository = RuleAuditRepository::new(database.clone());
        let task_id = Uuid::from_u128(7);
        repository
            .append(&[entry(task_id, 0), entry(task_id, 1)])
            .await
            .unwrap();
        let records = repository.list(Some(task_id), 10).await.unwrap();
        assert_eq!(records.len(), 2);
        assert!(records[0].id < records[1].id);
        assert!(records[1].entry.conflict);
        assert!(repository.list(None, 1).await.unwrap().len() == 1);
        database.close().await;
    }

    #[tokio::test]
    async fn invalid_audit_action_does_not_append_a_partial_batch() {
        let database = Database::connect(":memory:").await.unwrap();
        let repository = RuleAuditRepository::new(database.clone());
        let task_id = Uuid::from_u128(8);
        let mut invalid = entry(task_id, 0);
        invalid.action = "bad\naction".to_owned();
        assert!(
            repository
                .append(&[entry(task_id, 0), invalid])
                .await
                .is_err()
        );
        assert!(repository.list(None, 10).await.unwrap().is_empty());
        database.close().await;
    }
}
