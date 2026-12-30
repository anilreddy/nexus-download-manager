use super::{Database, StorageError, repository::normalize_browser_duplicate_key};
use nexus_core::{
    BandwidthProfile, Category, IntegrityAlgorithm, IntegrityState, IntegrityStatus,
    Phase4Settings, Priority, Queue, QueueItem, QueueState, Schedule, ScheduleAction,
    ScheduleTarget, TaskOrganisation, Timestamp,
};
use sqlx::FromRow;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, FromRow)]
struct QueueRow {
    id: String,
    name: String,
    position: i64,
    max_concurrent: Option<i64>,
    bandwidth_limit_bps: i64,
    state: String,
    created_at: i64,
    updated_at: i64,
}

impl QueueRow {
    fn into_queue(self) -> Result<Queue, StorageError> {
        Ok(Queue {
            id: parse_uuid(&self.id)?,
            name: self.name,
            position: nonnegative_u32(self.position, "queue.position")?,
            max_concurrent: self
                .max_concurrent
                .map(|value| nonnegative_u32(value, "queue.max_concurrent"))
                .transpose()?,
            bandwidth_limit_bps: nonnegative_u64(self.bandwidth_limit_bps, "queue.bandwidth")?,
            state: QueueState::parse(&self.state)
                .map_err(|error| StorageError::InvalidTask(error.to_string()))?,
            created_at: Timestamp::from_unix_millis(self.created_at),
            updated_at: Timestamp::from_unix_millis(self.updated_at),
        })
    }

    fn from_queue(queue: &Queue) -> Result<Self, StorageError> {
        queue
            .validate()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        Ok(Self {
            id: queue.id.to_string(),
            name: queue.name.clone(),
            position: i64::from(queue.position),
            max_concurrent: queue.max_concurrent.map(i64::from),
            bandwidth_limit_bps: sqlite_u64(queue.bandwidth_limit_bps, "queue.bandwidth")?,
            state: queue.state.as_str().to_owned(),
            created_at: queue.created_at.as_unix_millis(),
            updated_at: queue.updated_at.as_unix_millis(),
        })
    }
}

#[derive(Debug, FromRow)]
struct QueueItemRow {
    task_id: String,
    queue_id: String,
    position: i64,
    priority: String,
    added_at: i64,
}

impl QueueItemRow {
    fn into_item(self) -> Result<QueueItem, StorageError> {
        Ok(QueueItem {
            task_id: parse_uuid(&self.task_id)?,
            queue_id: parse_uuid(&self.queue_id)?,
            position: nonnegative_u32(self.position, "queue_item.position")?,
            priority: Priority::parse(&self.priority)
                .map_err(|error| StorageError::InvalidTask(error.to_string()))?,
            added_at: Timestamp::from_unix_millis(self.added_at),
        })
    }

    fn from_item(item: &QueueItem) -> Self {
        Self {
            task_id: item.task_id.to_string(),
            queue_id: item.queue_id.to_string(),
            position: i64::from(item.position),
            priority: item.priority.as_str().to_owned(),
            added_at: item.added_at.as_unix_millis(),
        }
    }
}

#[derive(Debug, FromRow)]
struct CategoryRow {
    id: String,
    name: String,
    extensions_json: String,
    destination: String,
    created_at: i64,
    updated_at: i64,
}

impl CategoryRow {
    fn into_category(self) -> Result<Category, StorageError> {
        let destination = self.destination;
        if destination.is_empty() {
            return Err(StorageError::InvalidTask(
                "empty category destination".to_owned(),
            ));
        }
        Ok(Category {
            id: parse_uuid(&self.id)?,
            name: self.name,
            extensions: serde_json::from_str(&self.extensions_json)?,
            destination: PathBuf::from(destination),
            created_at: Timestamp::from_unix_millis(self.created_at),
            updated_at: Timestamp::from_unix_millis(self.updated_at),
        })
    }

    fn from_category(category: &Category) -> Result<Self, StorageError> {
        category
            .validate()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        let destination = category.destination.to_str().ok_or_else(|| {
            StorageError::InvalidTask("category destination is not UTF-8".to_owned())
        })?;
        Ok(Self {
            id: category.id.to_string(),
            name: category.name.clone(),
            extensions_json: serde_json::to_string(&category.extensions)?,
            destination: destination.to_owned(),
            created_at: category.created_at.as_unix_millis(),
            updated_at: category.updated_at.as_unix_millis(),
        })
    }
}

#[derive(Debug, FromRow)]
struct OrganisationRow {
    task_id: String,
    category_id: Option<String>,
    tags_json: String,
    scheduled_at: Option<i64>,
    integrity_state: String,
    integrity_algorithm: Option<String>,
    integrity_expected: Option<String>,
    integrity_actual: Option<String>,
    integrity_checked_at: Option<i64>,
    integrity_error: Option<String>,
}

impl OrganisationRow {
    fn into_organisation(self) -> Result<TaskOrganisation, StorageError> {
        let algorithm = self
            .integrity_algorithm
            .as_deref()
            .map(IntegrityAlgorithm::parse)
            .transpose()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        let state = IntegrityState::parse(&self.integrity_state)
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        let organisation = TaskOrganisation {
            task_id: parse_uuid(&self.task_id)?,
            category_id: self.category_id.as_deref().map(parse_uuid).transpose()?,
            tags: serde_json::from_str(&self.tags_json)?,
            scheduled_at: self.scheduled_at.map(Timestamp::from_unix_millis),
            integrity: IntegrityStatus {
                state,
                algorithm,
                expected: self.integrity_expected,
                actual: self.integrity_actual,
                checked_at: self.integrity_checked_at.map(Timestamp::from_unix_millis),
                error: self.integrity_error,
            },
        };
        organisation
            .validate()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        Ok(organisation)
    }

    fn from_organisation(organisation: &TaskOrganisation) -> Result<Self, StorageError> {
        organisation
            .validate()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        Ok(Self {
            task_id: organisation.task_id.to_string(),
            category_id: organisation.category_id.map(|id| id.to_string()),
            tags_json: serde_json::to_string(&organisation.tags)?,
            scheduled_at: organisation
                .scheduled_at
                .map(|value| value.as_unix_millis()),
            integrity_state: organisation.integrity.state.as_str().to_owned(),
            integrity_algorithm: organisation
                .integrity
                .algorithm
                .map(|value| value.as_str().to_owned()),
            integrity_expected: organisation.integrity.expected.clone(),
            integrity_actual: organisation.integrity.actual.clone(),
            integrity_checked_at: organisation
                .integrity
                .checked_at
                .map(|value| value.as_unix_millis()),
            integrity_error: organisation.integrity.error.clone(),
        })
    }
}

#[derive(Debug, FromRow)]
struct ScheduleRow {
    id: String,
    target_kind: String,
    target_id: String,
    action: String,
    run_at: i64,
    timezone: String,
    recurrence_json: String,
    quiet_start: Option<i64>,
    quiet_end: Option<i64>,
    enabled: i64,
    last_run_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
}

impl ScheduleRow {
    fn into_schedule(self) -> Result<Schedule, StorageError> {
        let target_id = parse_uuid(&self.target_id)?;
        let target = match self.target_kind.as_str() {
            "task" => ScheduleTarget::Task(target_id),
            "queue" => ScheduleTarget::Queue(target_id),
            other => {
                return Err(StorageError::InvalidTask(format!(
                    "unknown schedule target kind: {other}"
                )));
            }
        };
        let quiet_hours = match (self.quiet_start, self.quiet_end) {
            (Some(start), Some(end)) => Some(nexus_core::QuietHours {
                start_minute: nonnegative_u16(start, "schedule.quiet_start")?,
                end_minute: nonnegative_u16(end, "schedule.quiet_end")?,
            }),
            (None, None) => None,
            _ => {
                return Err(StorageError::InvalidTask(
                    "quiet hours require both start and end".to_owned(),
                ));
            }
        };
        let schedule = Schedule {
            id: parse_uuid(&self.id)?,
            target,
            action: ScheduleAction::parse(&self.action)
                .map_err(|error| StorageError::InvalidTask(error.to_string()))?,
            run_at: Timestamp::from_unix_millis(self.run_at),
            timezone: self.timezone,
            recurrence: serde_json::from_str(&self.recurrence_json)?,
            quiet_hours,
            enabled: parse_flag(self.enabled, "schedule.enabled")?,
            last_run_at: self.last_run_at.map(Timestamp::from_unix_millis),
            created_at: Timestamp::from_unix_millis(self.created_at),
            updated_at: Timestamp::from_unix_millis(self.updated_at),
        };
        schedule
            .validate()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        Ok(schedule)
    }

    fn from_schedule(schedule: &Schedule) -> Result<Self, StorageError> {
        schedule
            .validate()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        let (target_kind, target_id) = match schedule.target {
            ScheduleTarget::Task(id) => ("task", id),
            ScheduleTarget::Queue(id) => ("queue", id),
        };
        Ok(Self {
            id: schedule.id.to_string(),
            target_kind: target_kind.to_owned(),
            target_id: target_id.to_string(),
            action: schedule.action.as_str().to_owned(),
            run_at: schedule.run_at.as_unix_millis(),
            timezone: schedule.timezone.clone(),
            recurrence_json: serde_json::to_string(&schedule.recurrence)?,
            quiet_start: schedule
                .quiet_hours
                .map(|quiet| i64::from(quiet.start_minute)),
            quiet_end: schedule
                .quiet_hours
                .map(|quiet| i64::from(quiet.end_minute)),
            enabled: i64::from(schedule.enabled),
            last_run_at: schedule.last_run_at.map(|value| value.as_unix_millis()),
            created_at: schedule.created_at.as_unix_millis(),
            updated_at: schedule.updated_at.as_unix_millis(),
        })
    }
}

#[derive(Debug, FromRow)]
struct BandwidthProfileRow {
    id: String,
    name: String,
    global_download_bps: i64,
    per_download_bps: i64,
    torrent_upload_bps: i64,
    starts_at: Option<i64>,
    ends_at: Option<i64>,
    timezone: String,
    enabled: i64,
    created_at: i64,
    updated_at: i64,
}

impl BandwidthProfileRow {
    fn into_profile(self) -> Result<BandwidthProfile, StorageError> {
        let profile = BandwidthProfile {
            id: parse_uuid(&self.id)?,
            name: self.name,
            global_download_bps: nonnegative_u64(
                self.global_download_bps,
                "profile.global_download",
            )?,
            per_download_bps: nonnegative_u64(self.per_download_bps, "profile.per_download")?,
            torrent_upload_bps: nonnegative_u64(self.torrent_upload_bps, "profile.torrent_upload")?,
            starts_at: self.starts_at.map(Timestamp::from_unix_millis),
            ends_at: self.ends_at.map(Timestamp::from_unix_millis),
            timezone: self.timezone,
            enabled: parse_flag(self.enabled, "profile.enabled")?,
            created_at: Timestamp::from_unix_millis(self.created_at),
            updated_at: Timestamp::from_unix_millis(self.updated_at),
        };
        profile
            .validate()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        Ok(profile)
    }

    fn from_profile(profile: &BandwidthProfile) -> Result<Self, StorageError> {
        profile
            .validate()
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        Ok(Self {
            id: profile.id.to_string(),
            name: profile.name.clone(),
            global_download_bps: sqlite_u64(
                profile.global_download_bps,
                "profile.global_download",
            )?,
            per_download_bps: sqlite_u64(profile.per_download_bps, "profile.per_download")?,
            torrent_upload_bps: sqlite_u64(profile.torrent_upload_bps, "profile.torrent_upload")?,
            starts_at: profile.starts_at.map(|value| value.as_unix_millis()),
            ends_at: profile.ends_at.map(|value| value.as_unix_millis()),
            timezone: profile.timezone.clone(),
            enabled: i64::from(profile.enabled),
            created_at: profile.created_at.as_unix_millis(),
            updated_at: profile.updated_at.as_unix_millis(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Phase4Repository {
    database: Database,
}

impl Phase4Repository {
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    pub async fn list_queues(&self) -> Result<Vec<Queue>, StorageError> {
        let rows = sqlx::query_as::<_, QueueRow>(
            "SELECT id, name, position, max_concurrent, bandwidth_limit_bps, state, created_at, updated_at FROM download_queues ORDER BY position, id",
        )
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter().map(QueueRow::into_queue).collect()
    }

    pub async fn get_queue(&self, id: Uuid) -> Result<Option<Queue>, StorageError> {
        let row = sqlx::query_as::<_, QueueRow>(
            "SELECT id, name, position, max_concurrent, bandwidth_limit_bps, state, created_at, updated_at FROM download_queues WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(self.database.pool())
        .await?;
        row.map(QueueRow::into_queue).transpose()
    }

    pub async fn create_queue(&self, queue: &Queue) -> Result<(), StorageError> {
        let row = QueueRow::from_queue(queue)?;
        sqlx::query(
            "INSERT INTO download_queues (id, name, position, max_concurrent, bandwidth_limit_bps, state, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(row.id)
        .bind(row.name)
        .bind(row.position)
        .bind(row.max_concurrent)
        .bind(row.bandwidth_limit_bps)
        .bind(row.state)
        .bind(row.created_at)
        .bind(row.updated_at)
        .execute(self.database.pool())
        .await?;
        Ok(())
    }

    pub async fn update_queue(&self, queue: &Queue) -> Result<bool, StorageError> {
        let row = QueueRow::from_queue(queue)?;
        let result = sqlx::query(
            "UPDATE download_queues SET name = ?, position = ?, max_concurrent = ?, bandwidth_limit_bps = ?, state = ?, updated_at = ? WHERE id = ?",
        )
        .bind(row.name)
        .bind(row.position)
        .bind(row.max_concurrent)
        .bind(row.bandwidth_limit_bps)
        .bind(row.state)
        .bind(row.updated_at)
        .bind(row.id)
        .execute(self.database.pool())
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn delete_queue(&self, id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query("DELETE FROM download_queues WHERE id = ?")
            .bind(id.to_string())
            .execute(self.database.pool())
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn reorder_queues(&self, ordered: &[(Uuid, u32)]) -> Result<(), StorageError> {
        let mut transaction = self.database.pool().begin().await?;
        for (id, position) in ordered {
            let result = sqlx::query("UPDATE download_queues SET position = ? WHERE id = ?")
                .bind(i64::from(*position))
                .bind(id.to_string())
                .execute(&mut *transaction)
                .await?;
            if result.rows_affected() == 0 {
                transaction.rollback().await?;
                return Err(StorageError::InvalidTask(
                    "unknown queue in reorder".to_owned(),
                ));
            }
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn list_queue_items(&self) -> Result<Vec<QueueItem>, StorageError> {
        let rows = sqlx::query_as::<_, QueueItemRow>(
            "SELECT task_id, queue_id, position, priority, added_at FROM queue_items ORDER BY queue_id, position, task_id",
        )
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter().map(QueueItemRow::into_item).collect()
    }

    pub async fn list_queue_items_for(
        &self,
        queue_id: Uuid,
    ) -> Result<Vec<QueueItem>, StorageError> {
        let rows = sqlx::query_as::<_, QueueItemRow>(
            "SELECT task_id, queue_id, position, priority, added_at FROM queue_items WHERE queue_id = ? ORDER BY position, task_id",
        )
        .bind(queue_id.to_string())
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter().map(QueueItemRow::into_item).collect()
    }

    /// Insert or move a task in one statement. The task row remains owned by
    /// the existing download repository and is never replaced here.
    pub async fn put_queue_item(&self, item: &QueueItem) -> Result<(), StorageError> {
        let row = QueueItemRow::from_item(item);
        sqlx::query(
            "INSERT INTO queue_items (task_id, queue_id, position, priority, added_at) VALUES (?, ?, ?, ?, ?) ON CONFLICT(task_id) DO UPDATE SET queue_id = excluded.queue_id, position = excluded.position, priority = excluded.priority, added_at = excluded.added_at",
        )
        .bind(row.task_id)
        .bind(row.queue_id)
        .bind(row.position)
        .bind(row.priority)
        .bind(row.added_at)
        .execute(self.database.pool())
        .await?;
        Ok(())
    }

    pub async fn remove_queue_item(&self, task_id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query("DELETE FROM queue_items WHERE task_id = ?")
            .bind(task_id.to_string())
            .execute(self.database.pool())
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn reorder_queue_items(
        &self,
        queue_id: Uuid,
        ordered: &[(Uuid, u32)],
    ) -> Result<(), StorageError> {
        let mut transaction = self.database.pool().begin().await?;
        for (task_id, position) in ordered {
            let result = sqlx::query(
                "UPDATE queue_items SET position = ? WHERE task_id = ? AND queue_id = ?",
            )
            .bind(i64::from(*position))
            .bind(task_id.to_string())
            .bind(queue_id.to_string())
            .execute(&mut *transaction)
            .await?;
            if result.rows_affected() == 0 {
                transaction.rollback().await?;
                return Err(StorageError::InvalidTask(
                    "unknown queue item in reorder".to_owned(),
                ));
            }
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn list_categories(&self) -> Result<Vec<Category>, StorageError> {
        let rows = sqlx::query_as::<_, CategoryRow>(
            "SELECT id, name, extensions_json, destination, created_at, updated_at FROM download_categories ORDER BY name, id",
        )
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter().map(CategoryRow::into_category).collect()
    }

    pub async fn create_category(&self, category: &Category) -> Result<(), StorageError> {
        let row = CategoryRow::from_category(category)?;
        sqlx::query(
            "INSERT INTO download_categories (id, name, extensions_json, destination, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(row.id)
        .bind(row.name)
        .bind(row.extensions_json)
        .bind(row.destination)
        .bind(row.created_at)
        .bind(row.updated_at)
        .execute(self.database.pool())
        .await?;
        Ok(())
    }

    pub async fn update_category(&self, category: &Category) -> Result<bool, StorageError> {
        let row = CategoryRow::from_category(category)?;
        let result = sqlx::query(
            "UPDATE download_categories SET name = ?, extensions_json = ?, destination = ?, updated_at = ? WHERE id = ?",
        )
        .bind(row.name)
        .bind(row.extensions_json)
        .bind(row.destination)
        .bind(row.updated_at)
        .bind(row.id)
        .execute(self.database.pool())
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn delete_category(&self, id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query("DELETE FROM download_categories WHERE id = ?")
            .bind(id.to_string())
            .execute(self.database.pool())
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn list_organisations(&self) -> Result<Vec<TaskOrganisation>, StorageError> {
        let rows = sqlx::query_as::<_, OrganisationRow>(
            "SELECT task_id, category_id, tags_json, scheduled_at, integrity_state, integrity_algorithm, integrity_expected, integrity_actual, integrity_checked_at, integrity_error FROM task_organisation ORDER BY task_id",
        )
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter()
            .map(OrganisationRow::into_organisation)
            .collect()
    }

    pub async fn get_organisation(
        &self,
        task_id: Uuid,
    ) -> Result<Option<TaskOrganisation>, StorageError> {
        let row = sqlx::query_as::<_, OrganisationRow>(
            "SELECT task_id, category_id, tags_json, scheduled_at, integrity_state, integrity_algorithm, integrity_expected, integrity_actual, integrity_checked_at, integrity_error FROM task_organisation WHERE task_id = ?",
        )
        .bind(task_id.to_string())
        .fetch_optional(self.database.pool())
        .await?;
        row.map(OrganisationRow::into_organisation).transpose()
    }

    pub async fn upsert_organisation(
        &self,
        organisation: &TaskOrganisation,
    ) -> Result<(), StorageError> {
        let row = OrganisationRow::from_organisation(organisation)?;
        sqlx::query(
            "INSERT INTO task_organisation (task_id, category_id, tags_json, scheduled_at, integrity_state, integrity_algorithm, integrity_expected, integrity_actual, integrity_checked_at, integrity_error) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(task_id) DO UPDATE SET category_id = excluded.category_id, tags_json = excluded.tags_json, scheduled_at = excluded.scheduled_at, integrity_state = excluded.integrity_state, integrity_algorithm = excluded.integrity_algorithm, integrity_expected = excluded.integrity_expected, integrity_actual = excluded.integrity_actual, integrity_checked_at = excluded.integrity_checked_at, integrity_error = excluded.integrity_error",
        )
        .bind(row.task_id)
        .bind(row.category_id)
        .bind(row.tags_json)
        .bind(row.scheduled_at)
        .bind(row.integrity_state)
        .bind(row.integrity_algorithm)
        .bind(row.integrity_expected)
        .bind(row.integrity_actual)
        .bind(row.integrity_checked_at)
        .bind(row.integrity_error)
        .execute(self.database.pool())
        .await?;
        Ok(())
    }

    pub async fn list_schedules(&self) -> Result<Vec<Schedule>, StorageError> {
        let rows = sqlx::query_as::<_, ScheduleRow>(
            "SELECT id, target_kind, target_id, action, run_at, timezone, recurrence_json, quiet_start, quiet_end, enabled, last_run_at, created_at, updated_at FROM download_schedules ORDER BY run_at, id",
        )
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter().map(ScheduleRow::into_schedule).collect()
    }

    pub async fn create_schedule(&self, schedule: &Schedule) -> Result<(), StorageError> {
        let row = ScheduleRow::from_schedule(schedule)?;
        sqlx::query(
            "INSERT INTO download_schedules (id, target_kind, target_id, action, run_at, timezone, recurrence_json, quiet_start, quiet_end, enabled, last_run_at, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(row.id)
        .bind(row.target_kind)
        .bind(row.target_id)
        .bind(row.action)
        .bind(row.run_at)
        .bind(row.timezone)
        .bind(row.recurrence_json)
        .bind(row.quiet_start)
        .bind(row.quiet_end)
        .bind(row.enabled)
        .bind(row.last_run_at)
        .bind(row.created_at)
        .bind(row.updated_at)
        .execute(self.database.pool())
        .await?;
        Ok(())
    }

    pub async fn update_schedule(&self, schedule: &Schedule) -> Result<bool, StorageError> {
        let row = ScheduleRow::from_schedule(schedule)?;
        let result = sqlx::query(
            "UPDATE download_schedules SET target_kind = ?, target_id = ?, action = ?, run_at = ?, timezone = ?, recurrence_json = ?, quiet_start = ?, quiet_end = ?, enabled = ?, last_run_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(row.target_kind)
        .bind(row.target_id)
        .bind(row.action)
        .bind(row.run_at)
        .bind(row.timezone)
        .bind(row.recurrence_json)
        .bind(row.quiet_start)
        .bind(row.quiet_end)
        .bind(row.enabled)
        .bind(row.last_run_at)
        .bind(row.updated_at)
        .bind(row.id)
        .execute(self.database.pool())
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn delete_schedule(&self, id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query("DELETE FROM download_schedules WHERE id = ?")
            .bind(id.to_string())
            .execute(self.database.pool())
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn list_bandwidth_profiles(&self) -> Result<Vec<BandwidthProfile>, StorageError> {
        let rows = sqlx::query_as::<_, BandwidthProfileRow>(
            "SELECT id, name, global_download_bps, per_download_bps, torrent_upload_bps, starts_at, ends_at, timezone, enabled, created_at, updated_at FROM bandwidth_profiles ORDER BY name, id",
        )
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter()
            .map(BandwidthProfileRow::into_profile)
            .collect()
    }

    pub async fn save_bandwidth_profile(
        &self,
        profile: &BandwidthProfile,
    ) -> Result<(), StorageError> {
        // Preserve the caller's timestamp: this method takes an immutable
        // profile, so generating a different database timestamp would make a
        // subsequent round trip disagree with the supplied value.
        let row = BandwidthProfileRow::from_profile(profile)?;
        sqlx::query(
            "INSERT INTO bandwidth_profiles (id, name, global_download_bps, per_download_bps, torrent_upload_bps, starts_at, ends_at, timezone, enabled, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET name = excluded.name, global_download_bps = excluded.global_download_bps, per_download_bps = excluded.per_download_bps, torrent_upload_bps = excluded.torrent_upload_bps, starts_at = excluded.starts_at, ends_at = excluded.ends_at, timezone = excluded.timezone, enabled = excluded.enabled, updated_at = excluded.updated_at",
        )
        .bind(row.id)
        .bind(row.name)
        .bind(row.global_download_bps)
        .bind(row.per_download_bps)
        .bind(row.torrent_upload_bps)
        .bind(row.starts_at)
        .bind(row.ends_at)
        .bind(row.timezone)
        .bind(row.enabled)
        .bind(row.created_at)
        .bind(row.updated_at)
        .execute(self.database.pool())
        .await?;
        Ok(())
    }

    pub async fn delete_bandwidth_profile(&self, id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query("DELETE FROM bandwidth_profiles WHERE id = ?")
            .bind(id.to_string())
            .execute(self.database.pool())
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn get_browser_submission(
        &self,
        duplicate_key: &str,
    ) -> Result<Option<Uuid>, StorageError> {
        let key = normalize_browser_duplicate_key(duplicate_key);
        let row = sqlx::query_as::<_, (String,)>(
            "SELECT task_id FROM browser_submissions WHERE duplicate_key = ?",
        )
        .bind(&key)
        .fetch_optional(self.database.pool())
        .await?;
        row.map(|(task_id,)| parse_uuid(&task_id)).transpose()
    }

    /// Record a submission and return the task that owns the key. The
    /// transaction makes a concurrent duplicate return the existing task
    /// instead of creating a second download.
    pub async fn record_browser_submission(
        &self,
        duplicate_key: &str,
        task_id: Uuid,
    ) -> Result<Uuid, StorageError> {
        if duplicate_key.is_empty() || duplicate_key.len() > 8_192 {
            return Err(StorageError::InvalidTask(
                "invalid browser duplicate key".to_owned(),
            ));
        }
        // Normalize URL-shaped legacy keys just like the application does.
        // Opaque caller-supplied keys retain their existing representation.
        let key = normalize_browser_duplicate_key(duplicate_key);
        // The unique key is the concurrency boundary. Inserting with
        // ON CONFLICT DO NOTHING avoids a check-then-insert race between
        // desktop processes; the subsequent read returns the winning owner.
        sqlx::query(
            "INSERT INTO browser_submissions (duplicate_key, task_id, created_at) VALUES (?, ?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(&key)
        .bind(task_id.to_string())
        .bind(Timestamp::now().as_unix_millis())
        .execute(self.database.pool())
        .await?;
        let row = sqlx::query_as::<_, (String,)>(
            "SELECT task_id FROM browser_submissions WHERE duplicate_key = ?",
        )
        .bind(&key)
        .fetch_optional(self.database.pool())
        .await?;
        match row {
            Some((existing_task,)) => parse_uuid(&existing_task),
            None => Err(StorageError::InvalidTask(
                "browser submission task already has another duplicate key".to_owned(),
            )),
        }
    }

    pub async fn get_settings(&self) -> Result<Option<Phase4Settings>, StorageError> {
        let row = sqlx::query_as::<_, (String, i64)>(
            "SELECT settings_json, updated_at FROM phase4_settings WHERE id = 1",
        )
        .fetch_optional(self.database.pool())
        .await?;
        row.map(|(json, _)| {
            serde_json::from_str::<Phase4Settings>(&json)
                .map_err(StorageError::SettingsSerialization)
        })
        .transpose()
    }

    pub async fn save_settings(&self, settings: &Phase4Settings) -> Result<(), StorageError> {
        let json = serde_json::to_string(settings)?;
        sqlx::query(
            "INSERT INTO phase4_settings (id, settings_json, updated_at) VALUES (1, ?, ?) ON CONFLICT(id) DO UPDATE SET settings_json = excluded.settings_json, updated_at = excluded.updated_at",
        )
        .bind(json)
        .bind(Timestamp::now().as_unix_millis())
        .execute(self.database.pool())
        .await?;
        Ok(())
    }
}

fn parse_uuid(value: &str) -> Result<Uuid, StorageError> {
    Uuid::parse_str(value).map_err(|error| StorageError::InvalidTask(error.to_string()))
}

fn sqlite_u64(value: u64, field: &'static str) -> Result<i64, StorageError> {
    i64::try_from(value).map_err(|_| StorageError::ValueOutOfRange { field })
}

fn nonnegative_u64(value: i64, field: &'static str) -> Result<u64, StorageError> {
    u64::try_from(value).map_err(|_| StorageError::InvalidTask(format!("negative {field}")))
}

fn nonnegative_u32(value: i64, field: &'static str) -> Result<u32, StorageError> {
    u32::try_from(value).map_err(|_| StorageError::InvalidTask(format!("invalid {field}")))
}

fn nonnegative_u16(value: i64, field: &'static str) -> Result<u16, StorageError> {
    u16::try_from(value).map_err(|_| StorageError::InvalidTask(format!("invalid {field}")))
}

fn parse_flag(value: i64, field: &str) -> Result<bool, StorageError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(StorageError::InvalidTask(format!(
            "{field} must be zero or one"
        ))),
    }
}
