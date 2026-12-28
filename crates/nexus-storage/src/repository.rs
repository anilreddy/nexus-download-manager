use super::{Database, StorageError};
use nexus_core::{
    DownloadProtocol, DownloadStatus, DownloadTask, ResumeMetadata, Segment, TaskError, Timestamp,
    UserSettings,
};
use sqlx::FromRow;
use std::{path::PathBuf, str::FromStr};
use uuid::Uuid;

#[derive(Debug, FromRow)]
struct TaskRow {
    id: String,
    filename: String,
    source_uri: String,
    protocol: String,
    destination: String,
    total_size: i64,
    downloaded_bytes: i64,
    status: String,
    error_code: Option<String>,
    error_message: Option<String>,
    created_at: i64,
    updated_at: i64,
    etag: Option<String>,
    last_modified: Option<String>,
    accept_ranges: i64,
    retry_count: i64,
    content_md5: Option<String>,
    temp_path: Option<String>,
}

impl TaskRow {
    fn into_task(self) -> Result<DownloadTask, StorageError> {
        let id = Uuid::parse_str(&self.id)
            .map_err(|error| StorageError::InvalidTask(format!("invalid id: {error}")))?;
        let protocol = DownloadProtocol::from_str(&self.protocol)
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        let status = parse_status(&self.status)?;
        let total_size = u64::try_from(self.total_size)
            .map_err(|_| StorageError::InvalidTask("negative total size".to_owned()))?;
        let downloaded_bytes = u64::try_from(self.downloaded_bytes)
            .map_err(|_| StorageError::InvalidTask("negative downloaded bytes".to_owned()))?;
        if self.filename.trim().is_empty() {
            return Err(StorageError::InvalidTask("empty filename".to_owned()));
        }
        if self.source_uri.trim().is_empty() {
            return Err(StorageError::InvalidTask("empty source URI".to_owned()));
        }
        if self.destination.is_empty() {
            return Err(StorageError::InvalidTask("empty destination".to_owned()));
        }
        if DownloadProtocol::from_source_uri(&self.source_uri) != Some(protocol) {
            return Err(StorageError::InvalidTask(
                "source URI and protocol do not match".to_owned(),
            ));
        }
        if total_size != 0 && downloaded_bytes > total_size {
            return Err(StorageError::InvalidTask(
                "downloaded bytes exceed total size".to_owned(),
            ));
        }
        let error = match (self.error_code, self.error_message) {
            (None, None) => None,
            (Some(code), Some(message)) => Some(TaskError::new(code, message)),
            _ => {
                return Err(StorageError::InvalidTask(
                    "error code and message must both be present".to_owned(),
                ));
            }
        };
        let retry_count = u32::try_from(self.retry_count)
            .map_err(|_| StorageError::InvalidTask("negative retry count".to_owned()))?;
        Ok(DownloadTask {
            id,
            filename: self.filename,
            source_uri: self.source_uri,
            protocol,
            destination: PathBuf::from(self.destination),
            total_size,
            downloaded_bytes,
            status,
            created_at: Timestamp::from_unix_millis(self.created_at),
            updated_at: Timestamp::from_unix_millis(self.updated_at),
            error,
            resume: ResumeMetadata {
                etag: self.etag,
                last_modified: self.last_modified,
                accept_ranges: self.accept_ranges != 0,
                retry_count,
                content_md5: self.content_md5,
                temp_path: self.temp_path,
                segments: Vec::new(),
            },
        })
    }

    fn from_task(task: &DownloadTask) -> Result<Self, StorageError> {
        if task.filename.trim().is_empty()
            || task.source_uri.trim().is_empty()
            || task.destination.as_os_str().is_empty()
        {
            return Err(StorageError::InvalidTask(
                "task filename, source and destination must be present".to_owned(),
            ));
        }
        if DownloadProtocol::from_source_uri(&task.source_uri) != Some(task.protocol) {
            return Err(StorageError::InvalidTask(
                "source URI and protocol do not match".to_owned(),
            ));
        }
        if task.total_size != 0 && task.downloaded_bytes > task.total_size {
            return Err(StorageError::InvalidTask(
                "downloaded bytes exceed total size".to_owned(),
            ));
        }
        let destination = task.destination.to_str().ok_or_else(|| {
            StorageError::InvalidTask("destination is not valid UTF-8".to_owned())
        })?;
        let total_size =
            i64::try_from(task.total_size).map_err(|_| StorageError::ValueOutOfRange {
                field: "total_size",
            })?;
        let downloaded_bytes =
            i64::try_from(task.downloaded_bytes).map_err(|_| StorageError::ValueOutOfRange {
                field: "downloaded_bytes",
            })?;
        let (error_code, error_message) = match &task.error {
            Some(error) => (Some(error.code.clone()), Some(error.message.clone())),
            None => (None, None),
        };
        Ok(Self {
            id: task.id.to_string(),
            filename: task.filename.clone(),
            source_uri: task.source_uri.clone(),
            protocol: task.protocol.as_str().to_owned(),
            destination: destination.to_owned(),
            total_size,
            downloaded_bytes,
            status: task.status.as_str().to_owned(),
            error_code,
            error_message,
            created_at: task.created_at.as_unix_millis(),
            updated_at: task.updated_at.as_unix_millis(),
            etag: task.resume.etag.clone(),
            last_modified: task.resume.last_modified.clone(),
            accept_ranges: i64::from(task.resume.accept_ranges),
            retry_count: i64::from(task.resume.retry_count),
            content_md5: task.resume.content_md5.clone(),
            temp_path: task.resume.temp_path.clone(),
        })
    }
}

fn parse_status(value: &str) -> Result<DownloadStatus, StorageError> {
    match value {
        "pending" => Ok(DownloadStatus::Pending),
        "queued" => Ok(DownloadStatus::Queued),
        "initializing" => Ok(DownloadStatus::Initializing),
        "downloading" => Ok(DownloadStatus::Downloading),
        "paused" => Ok(DownloadStatus::Paused),
        "completed" => Ok(DownloadStatus::Completed),
        "failed" => Ok(DownloadStatus::Failed),
        "cancelled" => Ok(DownloadStatus::Cancelled),
        other => Err(StorageError::InvalidTask(format!(
            "unknown status `{other}`"
        ))),
    }
}

#[derive(Clone, Debug)]
pub struct DownloadRepository {
    database: Database,
}

impl DownloadRepository {
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    pub async fn list_tasks(&self) -> Result<Vec<DownloadTask>, StorageError> {
        // Keep SQL literals static: SQLx 0.9 rejects dynamically assembled
        // query strings in these APIs. Values are always bound parameters.
        let rows = sqlx::query_as::<_, TaskRow>(
            "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path FROM download_tasks ORDER BY created_at DESC, id ASC",
        )
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter().map(TaskRow::into_task).collect()
    }

    pub async fn get_task(&self, id: Uuid) -> Result<Option<DownloadTask>, StorageError> {
        let row = sqlx::query_as::<_, TaskRow>(
            "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path FROM download_tasks WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(self.database.pool())
        .await?;
        row.map(TaskRow::into_task).transpose()
    }

    pub async fn insert_task(&self, task: &DownloadTask) -> Result<(), StorageError> {
        let row = TaskRow::from_task(task)?;
        sqlx::query(
            "INSERT INTO download_tasks (id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(row.id)
        .bind(row.filename)
        .bind(row.source_uri)
        .bind(row.protocol)
        .bind(row.destination)
        .bind(row.total_size)
        .bind(row.downloaded_bytes)
        .bind(row.status)
        .bind(row.error_code)
        .bind(row.error_message)
        .bind(row.created_at)
        .bind(row.updated_at)
        .bind(row.etag)
        .bind(row.last_modified)
        .bind(row.accept_ranges)
        .bind(row.retry_count)
        .bind(row.content_md5)
        .bind(row.temp_path)
        .execute(self.database.pool())
        .await?;
        Ok(())
    }

    pub async fn update_task(&self, task: &DownloadTask) -> Result<bool, StorageError> {
        let row = TaskRow::from_task(task)?;
        let result = sqlx::query(
            "UPDATE download_tasks SET filename = ?, source_uri = ?, protocol = ?, destination = ?, total_size = ?, downloaded_bytes = ?, status = ?, error_code = ?, error_message = ?, updated_at = ?, etag = ?, last_modified = ?, accept_ranges = ?, retry_count = ?, content_md5 = ?, temp_path = ? WHERE id = ?",
        )
        .bind(row.filename)
        .bind(row.source_uri)
        .bind(row.protocol)
        .bind(row.destination)
        .bind(row.total_size)
        .bind(row.downloaded_bytes)
        .bind(row.status)
        .bind(row.error_code)
        .bind(row.error_message)
        .bind(row.updated_at)
        .bind(row.etag)
        .bind(row.last_modified)
        .bind(row.accept_ranges)
        .bind(row.retry_count)
        .bind(row.content_md5)
        .bind(row.temp_path)
        .bind(row.id)
        .execute(self.database.pool())
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Change status in a transaction, validating the domain transition before
    /// writing. The task's updated timestamp is changed only after validation.
    pub async fn update_status(
        &self,
        id: Uuid,
        next: DownloadStatus,
    ) -> Result<bool, StorageError> {
        let mut transaction = self.database.pool().begin().await?;
        let row = sqlx::query_as::<_, TaskRow>(
            "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path FROM download_tasks WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(row) = row else {
            transaction.rollback().await?;
            return Ok(false);
        };
        let mut task = row.into_task()?;
        task.transition_to(next)
            .map_err(|error| StorageError::InvalidTask(error.to_string()))?;
        let updated = TaskRow::from_task(&task)?;
        sqlx::query(
            "UPDATE download_tasks SET status = ?, downloaded_bytes = ?, error_code = ?, error_message = ?, updated_at = ?, etag = ?, last_modified = ?, accept_ranges = ?, retry_count = ?, content_md5 = ?, temp_path = ? WHERE id = ?",
        )
        .bind(updated.status)
        .bind(updated.downloaded_bytes)
        .bind(updated.error_code)
        .bind(updated.error_message)
        .bind(updated.updated_at)
        .bind(updated.etag)
        .bind(updated.last_modified)
        .bind(updated.accept_ranges)
        .bind(updated.retry_count)
        .bind(updated.content_md5)
        .bind(updated.temp_path)
        .bind(updated.id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Persist resume metadata and segment progress atomically: the task
    /// row and its segment rows are replaced in one transaction so a crash
    /// can never leave progress pointing at segments that were not saved.
    pub async fn save_resume_metadata(&self, task: &DownloadTask) -> Result<(), StorageError> {
        let row = TaskRow::from_task(task)?;
        let mut transaction = self.database.pool().begin().await?;
        sqlx::query(
            "UPDATE download_tasks SET filename = ?, total_size = ?, downloaded_bytes = ?, status = ?, etag = ?, last_modified = ?, accept_ranges = ?, retry_count = ?, content_md5 = ?, temp_path = ?, updated_at = ? WHERE id = ?",
        )
        .bind(row.filename)
        .bind(row.total_size)
        .bind(row.downloaded_bytes)
        .bind(row.status)
        .bind(row.etag)
        .bind(row.last_modified)
        .bind(row.accept_ranges)
        .bind(row.retry_count)
        .bind(row.content_md5)
        .bind(row.temp_path)
        .bind(row.updated_at)
        .bind(row.id.clone())
        .execute(&mut *transaction)
        .await?;
        sqlx::query("DELETE FROM download_segments WHERE task_id = ?")
            .bind(row.id.clone())
            .execute(&mut *transaction)
            .await?;
        for segment in &task.resume.segments {
            sqlx::query(
                "INSERT INTO download_segments (task_id, segment_index, start_byte, end_byte, downloaded_bytes) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(row.id.clone())
            .bind(i64::from(segment.index))
            .bind(i64::try_from(segment.start).map_err(|_| StorageError::ValueOutOfRange {
                field: "segment.start",
            })?)
            .bind(i64::try_from(segment.end).map_err(|_| StorageError::ValueOutOfRange {
                field: "segment.end",
            })?)
            .bind(i64::try_from(segment.downloaded_bytes).map_err(|_| {
                StorageError::ValueOutOfRange {
                    field: "segment.downloaded_bytes",
                }
            })?)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn load_segments(&self, id: Uuid) -> Result<Vec<Segment>, StorageError> {
        let rows = sqlx::query_as::<_, (i64, i64, i64, i64)>(
            "SELECT segment_index, start_byte, end_byte, downloaded_bytes FROM download_segments WHERE task_id = ? ORDER BY segment_index ASC",
        )
        .bind(id.to_string())
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter()
            .map(|(index, start, end, downloaded)| {
                Ok(Segment {
                    index: u32::try_from(index).map_err(|_| {
                        StorageError::InvalidTask("negative segment index".to_owned())
                    })?,
                    start: u64::try_from(start).map_err(|_| {
                        StorageError::InvalidTask("negative segment start".to_owned())
                    })?,
                    end: u64::try_from(end).map_err(|_| {
                        StorageError::InvalidTask("negative segment end".to_owned())
                    })?,
                    downloaded_bytes: u64::try_from(downloaded).map_err(|_| {
                        StorageError::InvalidTask("negative segment progress".to_owned())
                    })?,
                })
            })
            .collect()
    }

    /// Load a task together with its saved segments.
    pub async fn get_task_with_segments(
        &self,
        id: Uuid,
    ) -> Result<Option<DownloadTask>, StorageError> {
        let Some(mut task) = self.get_task(id).await? else {
            return Ok(None);
        };
        task.resume.segments = self.load_segments(id).await?;
        Ok(Some(task))
    }

    /// Tasks that were not in a terminal state when the application last
    /// ran: candidates for startup recovery.
    pub async fn incomplete_tasks(&self) -> Result<Vec<DownloadTask>, StorageError> {
        let rows = sqlx::query_as::<_, TaskRow>(
            "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path FROM download_tasks WHERE status NOT IN ('completed', 'failed', 'cancelled') ORDER BY created_at ASC, id ASC",
        )
        .fetch_all(self.database.pool())
        .await?;
        let mut tasks = Vec::with_capacity(rows.len());
        for row in rows {
            let mut task = row.into_task()?;
            task.resume.segments = self.load_segments(task.id).await?;
            tasks.push(task);
        }
        Ok(tasks)
    }

    /// Remove metadata only. This never deletes a downloaded file.
    pub async fn delete_task(&self, id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query("DELETE FROM download_tasks WHERE id = ?")
            .bind(id.to_string())
            .execute(self.database.pool())
            .await?;
        Ok(result.rows_affected() > 0)
    }
}

#[derive(Clone, Debug)]
pub struct SettingsRepository {
    database: Database,
}

impl SettingsRepository {
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    pub async fn get_settings(&self) -> Result<Option<UserSettings>, StorageError> {
        let json =
            sqlx::query_scalar::<_, String>("SELECT settings_json FROM app_settings WHERE id = 1")
                .fetch_optional(self.database.pool())
                .await?;
        json.map(|json| {
            let settings: UserSettings =
                serde_json::from_str(&json).map_err(StorageError::SettingsSerialization)?;
            settings.validate()?;
            Ok(settings)
        })
        .transpose()
    }

    pub async fn save_settings(&self, settings: &UserSettings) -> Result<(), StorageError> {
        settings.validate()?;
        let json = serde_json::to_string(settings)?;
        let mut transaction = self.database.pool().begin().await?;
        sqlx::query(
            "INSERT INTO app_settings (id, settings_json, updated_at) VALUES (1, ?, ?) ON CONFLICT(id) DO UPDATE SET settings_json = excluded.settings_json, updated_at = excluded.updated_at",
        )
        .bind(json)
        .bind(Timestamp::now().as_unix_millis())
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::parse_status;
    use nexus_core::DownloadStatus;

    #[test]
    fn stored_status_names_are_explicit() {
        assert_eq!(
            parse_status("downloading").unwrap(),
            DownloadStatus::Downloading
        );
        assert!(parse_status("unknown").is_err());
    }
}
