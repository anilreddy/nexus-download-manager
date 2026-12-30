use super::{Database, StorageError};
use nexus_core::{
    DownloadProtocol, DownloadStatus, DownloadTask, FilePriority, InfoHash, PieceHash,
    ResumeMetadata, Segment, TaskError, Timestamp, TorrentFile, TorrentMetadata, TorrentVersion,
    TrackerInfo, UserSettings,
};
use sqlx::FromRow;
use std::{collections::HashSet, path::PathBuf, str::FromStr};
use uuid::Uuid;

/// Persist only a non-secret HTTP(S) URL. The live engine retains its own URL
/// in memory; a database reload deliberately cannot resurrect a signed URL.
fn persisted_url(value: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(value) else {
        return value.to_owned();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return value.to_owned();
    }
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    parsed.set_query(None);
    parsed.set_fragment(None);
    parsed.to_string()
}

/// Normalize URL-shaped browser keys without retaining credentials or signed
/// query values. Opaque keys and already-hashed keys remain stable across
/// database reopen and scrub passes.
pub(crate) fn normalize_browser_duplicate_key(value: &str) -> String {
    let is_http_url = url::Url::parse(value.trim())
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https"));
    if is_http_url {
        nexus_core::duplicate_key(value)
    } else {
        value.to_owned()
    }
}

fn persisted_error(error: &Option<TaskError>) -> (Option<String>, Option<String>) {
    let Some(error) = error else {
        return (None, None);
    };
    let code = if error.code.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.' | b'-')
    }) {
        error.code.clone()
    } else {
        "download_error".to_owned()
    };
    let lowercase = error.message.to_ascii_lowercase();
    let sensitive = error.message.contains(['?', '#'])
        || error.message.contains("http://")
        || error.message.contains("https://")
        || [
            "token",
            "secret",
            "signature",
            "authorization",
            "cookie",
            "password",
        ]
        .iter()
        .any(|needle| lowercase.contains(needle));
    let message = if sensitive {
        "download failed; sensitive details were redacted".to_owned()
    } else {
        error.message.clone()
    };
    (Some(code), Some(message))
}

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
    strict_network: i64,
    retry_count: i64,
    content_md5: Option<String>,
    temp_path: Option<String>,
    final_url: Option<String>,
    final_path: Option<String>,
    expected_sha256: Option<String>,
    server_connection_limit: Option<i64>,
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
        if !protocol.accepts_source(&self.source_uri) {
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
        let server_connection_limit = self
            .server_connection_limit
            .map(|limit| {
                u32::try_from(limit).map_err(|_| {
                    StorageError::InvalidTask("negative server connection limit".to_owned())
                })
            })
            .transpose()?;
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
                strict_network: self.strict_network != 0,
                retry_count,
                content_md5: self.content_md5,
                expected_sha256: self.expected_sha256,
                final_url: self.final_url,
                final_path: self.final_path,
                temp_path: self.temp_path,
                server_connection_limit,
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
        if !task.protocol.accepts_source(&task.source_uri) {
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
        let (error_code, error_message) = persisted_error(&task.error);
        let server_connection_limit = task
            .resume
            .server_connection_limit
            .map(|limit| sqlite_u64(u64::from(limit), "server_connection_limit"))
            .transpose()?;
        Ok(Self {
            id: task.id.to_string(),
            filename: task.filename.clone(),
            source_uri: persisted_url(&task.source_uri),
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
            strict_network: i64::from(task.resume.strict_network),
            retry_count: i64::from(task.resume.retry_count),
            content_md5: task.resume.content_md5.clone(),
            temp_path: task.resume.temp_path.clone(),
            final_url: task.resume.final_url.as_deref().map(persisted_url),
            final_path: task.resume.final_path.clone(),
            expected_sha256: task.resume.expected_sha256.clone(),
            server_connection_limit,
        })
    }
}

#[derive(Debug, FromRow)]
struct TorrentMetadataRow {
    info_hash: String,
    name: String,
    version: String,
    piece_length: i64,
    total_size: i64,
    magnet_uri: Option<String>,
    metainfo: Option<Vec<u8>>,
}

#[derive(Debug, FromRow)]
struct TorrentFileRow {
    file_index: i64,
    path: String,
    size: i64,
    offset: i64,
    priority: String,
    selected: i64,
    padding: i64,
}

#[derive(Debug, FromRow)]
struct TorrentPieceRow {
    piece_index: i64,
    hash: Vec<u8>,
}

#[derive(Debug, FromRow)]
struct TorrentTrackerRow {
    tier: i64,
    url: String,
}

/// Validated torrent metadata plus the original bytes needed for offline
/// reconstruction when a saved task has no upstream session handle.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredTorrentMetadata {
    pub metadata: TorrentMetadata,
    pub metainfo: Option<Vec<u8>>,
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

fn invalid_torrent_metadata(error: impl std::fmt::Display) -> StorageError {
    StorageError::InvalidTask(format!("invalid torrent metadata: {error}"))
}

fn sqlite_u64(value: u64, field: &'static str) -> Result<i64, StorageError> {
    i64::try_from(value).map_err(|_| StorageError::ValueOutOfRange { field })
}

fn sqlite_usize(value: i64, field: &'static str) -> Result<usize, StorageError> {
    usize::try_from(value).map_err(|_| StorageError::ValueOutOfRange { field })
}

fn parse_torrent_version(value: &str) -> Result<TorrentVersion, StorageError> {
    match value {
        "v1" => Ok(TorrentVersion::V1),
        "v2" => Ok(TorrentVersion::V2),
        "hybrid" => Ok(TorrentVersion::Hybrid),
        other => Err(invalid_torrent_metadata(format!(
            "unknown torrent version `{other}`"
        ))),
    }
}

fn parse_file_priority(value: &str) -> Result<FilePriority, StorageError> {
    match value {
        "high" => Ok(FilePriority::High),
        "normal" => Ok(FilePriority::Normal),
        "low" => Ok(FilePriority::Low),
        other => Err(invalid_torrent_metadata(format!(
            "unknown file priority `{other}`"
        ))),
    }
}

fn parse_sqlite_flag(value: i64, field: &str) -> Result<bool, StorageError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid_torrent_metadata(format!(
            "{field} must be zero or one"
        ))),
    }
}

/// Remove secrets that were written by older versions. This runs after all
/// migrations and before the repository is exposed to the application.
pub(crate) async fn scrub_stored_secrets(pool: &sqlx::SqlitePool) -> Result<(), StorageError> {
    let rows =
        sqlx::query_as::<
            _,
            (
                String,
                String,
                Option<String>,
                Option<String>,
                Option<String>,
            ),
        >("SELECT id, source_uri, final_url, error_code, error_message FROM download_tasks")
        .fetch_all(pool)
        .await?;
    let mut transaction = pool.begin().await?;
    for (id, source, final_url, error_code, error_message) in rows {
        let source = persisted_url(&source);
        let final_url = final_url.as_deref().map(persisted_url);
        let error = match (error_code, error_message) {
            (Some(code), Some(message)) => Some(TaskError::new(code, message)),
            _ => None,
        };
        let (error_code, error_message) = persisted_error(&error);
        sqlx::query(
            "UPDATE download_tasks SET source_uri = ?, final_url = ?, error_code = ?, error_message = ? WHERE id = ?",
        )
        .bind(source)
        .bind(final_url)
        .bind(error_code)
        .bind(error_message)
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    }

    // Older browser keys could be a caller-supplied value or a full URL.
    // Migrate only URL-shaped keys from the task's now-redacted source; opaque
    // and current hashed keys are already stable. If two old URL keys collapse
    // to one canonical resource, retain one owner and remove the duplicate
    // rather than choosing a secret-bearing key.
    let submissions = sqlx::query_as::<_, (String, String, String)>(
        "SELECT b.duplicate_key, b.task_id, t.source_uri FROM browser_submissions b JOIN download_tasks t ON t.id = b.task_id",
    )
    .fetch_all(&mut *transaction)
    .await?;
    for (old_key, task_id, source) in submissions {
        // Only URL-shaped legacy keys need migration. Opaque caller-supplied
        // keys and current sha256 keys must remain stable for lookups after
        // reopening the database.
        if normalize_browser_duplicate_key(&old_key) == old_key {
            continue;
        }
        let new_key = nexus_core::duplicate_key(&source);
        let owner = sqlx::query_scalar::<_, String>(
            "SELECT task_id FROM browser_submissions WHERE duplicate_key = ?",
        )
        .bind(&new_key)
        .fetch_optional(&mut *transaction)
        .await?;
        if owner.as_deref().is_some_and(|owner| owner != task_id) {
            sqlx::query("DELETE FROM browser_submissions WHERE duplicate_key = ?")
                .bind(old_key)
                .execute(&mut *transaction)
                .await?;
        } else {
            sqlx::query("UPDATE browser_submissions SET duplicate_key = ? WHERE duplicate_key = ?")
                .bind(new_key)
                .bind(old_key)
                .execute(&mut *transaction)
                .await?;
        }
    }
    transaction.commit().await?;
    Ok(())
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
            "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path, final_url, final_path, expected_sha256, server_connection_limit, strict_network FROM download_tasks ORDER BY created_at DESC, id ASC",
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

    /// Load one bounded page without materializing the full task history or
    /// loading segments for rows outside the page. `total` is computed before
    /// pagination so callers can render correct result counts.
    pub async fn list_tasks_page(
        &self,
        status: Option<DownloadStatus>,
        limit: u16,
        offset: u32,
    ) -> Result<(Vec<DownloadTask>, usize), StorageError> {
        let limit = i64::from(limit).max(1);
        let offset = i64::from(offset);
        let total = if let Some(status) = status {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM download_tasks WHERE status = ?")
                .bind(status.as_str())
                .fetch_one(self.database.pool())
                .await?
        } else {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM download_tasks")
                .fetch_one(self.database.pool())
                .await?
        };
        let total = sqlite_usize(total, "task count")?;
        let rows = if let Some(status) = status {
            sqlx::query_as::<_, TaskRow>(
                "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path, final_url, final_path, expected_sha256, server_connection_limit, strict_network FROM download_tasks WHERE status = ? ORDER BY created_at DESC, id ASC LIMIT ? OFFSET ?",
            )
            .bind(status.as_str())
            .bind(limit)
            .bind(offset)
            .fetch_all(self.database.pool())
            .await?
        } else {
            sqlx::query_as::<_, TaskRow>(
                "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path, final_url, final_path, expected_sha256, server_connection_limit, strict_network FROM download_tasks ORDER BY created_at DESC, id ASC LIMIT ? OFFSET ?",
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(self.database.pool())
            .await?
        };
        let mut tasks = Vec::with_capacity(rows.len());
        for row in rows {
            let mut task = row.into_task()?;
            task.resume.segments = self.load_segments(task.id).await?;
            tasks.push(task);
        }
        Ok((tasks, total))
    }

    pub async fn get_task(&self, id: Uuid) -> Result<Option<DownloadTask>, StorageError> {
        let row = sqlx::query_as::<_, TaskRow>(
            "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path, final_url, final_path, expected_sha256, server_connection_limit, strict_network FROM download_tasks WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(self.database.pool())
        .await?;
        row.map(TaskRow::into_task).transpose()
    }

    pub async fn insert_task(&self, task: &DownloadTask) -> Result<(), StorageError> {
        let row = TaskRow::from_task(task)?;
        sqlx::query(
            "INSERT INTO download_tasks (id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path, final_url, final_path, expected_sha256, server_connection_limit, strict_network) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
        .bind(row.final_url)
        .bind(row.final_path)
        .bind(row.expected_sha256)
        .bind(row.server_connection_limit)
        .bind(row.strict_network)
        .execute(self.database.pool())
        .await?;
        Ok(())
    }

    /// Apply a reviewed metadata import in one SQLite transaction. Imported
    /// tasks and settings either both become visible or neither does; a crash
    /// therefore cannot leave a partially applied import to recover manually.
    /// This method does not start engines or touch downloaded files.
    pub async fn import_tasks_and_settings(
        &self,
        tasks: &[DownloadTask],
        settings: &UserSettings,
    ) -> Result<(), StorageError> {
        settings.validate()?;
        let rows = tasks
            .iter()
            .map(TaskRow::from_task)
            .collect::<Result<Vec<_>, _>>()?;
        let settings_json = serde_json::to_string(settings)?;
        let mut transaction = self.database.pool().begin().await?;
        for row in rows {
            sqlx::query(
                "INSERT INTO download_tasks (id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path, final_url, final_path, expected_sha256, server_connection_limit, strict_network) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
        .bind(row.final_url)
        .bind(row.final_path)
        .bind(row.expected_sha256)
        .bind(row.server_connection_limit)
        .bind(row.strict_network)
            .execute(&mut *transaction)
            .await?;
        }
        sqlx::query(
            "INSERT INTO app_settings (id, settings_json, updated_at) VALUES (1, ?, ?) ON CONFLICT(id) DO UPDATE SET settings_json = excluded.settings_json, updated_at = excluded.updated_at",
        )
        .bind(settings_json)
        .bind(Timestamp::now().as_unix_millis())
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn update_task(&self, task: &DownloadTask) -> Result<bool, StorageError> {
        let row = TaskRow::from_task(task)?;
        let result = sqlx::query(
            "UPDATE download_tasks SET filename = ?, source_uri = ?, protocol = ?, destination = ?, total_size = ?, downloaded_bytes = ?, status = ?, error_code = ?, error_message = ?, updated_at = ?, etag = ?, last_modified = ?, accept_ranges = ?, retry_count = ?, content_md5 = ?, temp_path = ?, final_url = ?, final_path = ?, expected_sha256 = ?, server_connection_limit = ?, strict_network = ? WHERE id = ?",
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
        .bind(row.final_url)
        .bind(row.final_path)
        .bind(row.expected_sha256)
        .bind(row.server_connection_limit)
        .bind(row.strict_network)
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
            "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path, final_url, final_path, expected_sha256, server_connection_limit, strict_network FROM download_tasks WHERE id = ?",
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
            "UPDATE download_tasks SET status = ?, downloaded_bytes = ?, error_code = ?, error_message = ?, updated_at = ?, etag = ?, last_modified = ?, accept_ranges = ?, retry_count = ?, content_md5 = ?, temp_path = ?, final_url = ?, final_path = ?, expected_sha256 = ?, server_connection_limit = ?, strict_network = ? WHERE id = ?",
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
        .bind(updated.final_url)
        .bind(updated.final_path)
        .bind(updated.expected_sha256)
        .bind(updated.server_connection_limit)
        .bind(updated.strict_network)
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
            "UPDATE download_tasks SET filename = ?, total_size = ?, downloaded_bytes = ?, status = ?, etag = ?, last_modified = ?, accept_ranges = ?, retry_count = ?, content_md5 = ?, temp_path = ?, final_url = ?, final_path = ?, expected_sha256 = ?, server_connection_limit = ?, strict_network = ?, updated_at = ? WHERE id = ?",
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
        .bind(row.final_url)
        .bind(row.final_path)
        .bind(row.expected_sha256)
        .bind(row.server_connection_limit)
        .bind(row.strict_network)
        .bind(row.updated_at)
        .bind(row.id.clone())
        .execute(&mut *transaction)
        .await?;
        let existing_indices = sqlx::query_scalar::<_, i64>(
            "SELECT segment_index FROM download_segments WHERE task_id = ?",
        )
        .bind(row.id.clone())
        .fetch_all(&mut *transaction)
        .await?
        .into_iter()
        .collect::<HashSet<_>>();
        let desired_indices = task
            .resume
            .segments
            .iter()
            .map(|segment| i64::from(segment.index))
            .collect::<HashSet<_>>();
        for index in existing_indices.difference(&desired_indices) {
            sqlx::query("DELETE FROM download_segments WHERE task_id = ? AND segment_index = ?")
                .bind(row.id.clone())
                .bind(index)
                .execute(&mut *transaction)
                .await?;
        }
        for segment in &task.resume.segments {
            sqlx::query(
                "INSERT INTO download_segments (task_id, segment_index, start_byte, end_byte, downloaded_bytes, retry_count) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(task_id, segment_index) DO UPDATE SET start_byte = excluded.start_byte, end_byte = excluded.end_byte, downloaded_bytes = excluded.downloaded_bytes, retry_count = excluded.retry_count",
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
            .bind(i64::from(segment.retry_count))
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn load_segments(&self, id: Uuid) -> Result<Vec<Segment>, StorageError> {
        let rows = sqlx::query_as::<_, (i64, i64, i64, i64, i64)>(
            "SELECT segment_index, start_byte, end_byte, downloaded_bytes, retry_count FROM download_segments WHERE task_id = ? ORDER BY segment_index ASC",
        )
        .bind(id.to_string())
        .fetch_all(self.database.pool())
        .await?;
        rows.into_iter()
            .map(|(index, start, end, downloaded, retry_count)| {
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
                    retry_count: u32::try_from(retry_count).map_err(|_| {
                        StorageError::InvalidTask("negative segment retry count".to_owned())
                    })?,
                    worker_id: None,
                    speed_bps: 0,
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
            "SELECT id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, error_code, error_message, created_at, updated_at, etag, last_modified, accept_ranges, retry_count, content_md5, temp_path, final_url, final_path, expected_sha256, server_connection_limit, strict_network FROM download_tasks WHERE status NOT IN ('completed', 'failed', 'cancelled') ORDER BY created_at ASC, id ASC",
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

    /// Replace the validated torrent metadata belonging to one task.
    pub async fn save_torrent_metadata(
        &self,
        task_id: Uuid,
        metadata: &TorrentMetadata,
        metainfo: Option<&[u8]>,
    ) -> Result<(), StorageError> {
        const MAX_METAINFO_BYTES: usize = 16 * 1024 * 1024;
        metadata.validate().map_err(invalid_torrent_metadata)?;
        if metainfo.is_some_and(|bytes| bytes.is_empty() || bytes.len() > MAX_METAINFO_BYTES) {
            return Err(invalid_torrent_metadata(
                "original metainfo is empty or exceeds the safety limit",
            ));
        }
        let id = task_id.to_string();
        let version = match metadata.version {
            TorrentVersion::V1 => "v1",
            TorrentVersion::V2 => "v2",
            TorrentVersion::Hybrid => "hybrid",
        };
        let mut transaction = self.database.pool().begin().await?;
        for query in [
            "DELETE FROM torrent_files WHERE task_id = ?",
            "DELETE FROM torrent_pieces WHERE task_id = ?",
            "DELETE FROM torrent_trackers WHERE task_id = ?",
            "DELETE FROM torrent_metadata WHERE task_id = ?",
        ] {
            sqlx::query(query)
                .bind(&id)
                .execute(&mut *transaction)
                .await?;
        }
        sqlx::query(
            "INSERT INTO torrent_metadata (task_id, info_hash, name, version, piece_length, total_size, magnet_uri, metainfo) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(metadata.info_hash.to_hex())
        .bind(&metadata.name)
        .bind(version)
        .bind(i64::from(metadata.piece_length))
        .bind(sqlite_u64(metadata.total_size, "torrent total_size")?)
        .bind(&metadata.magnet_uri)
        .bind(metainfo.map(|bytes| bytes.to_vec()))
        .execute(&mut *transaction)
        .await?;
        for (index, file) in metadata.files.iter().enumerate() {
            let index = i64::try_from(index).map_err(|_| StorageError::ValueOutOfRange {
                field: "torrent file index",
            })?;
            let priority = match file.priority {
                FilePriority::High => "high",
                FilePriority::Normal => "normal",
                FilePriority::Low => "low",
            };
            sqlx::query(
                "INSERT INTO torrent_files (task_id, file_index, path, size, offset, priority, selected, padding) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(index)
            .bind(&file.path)
            .bind(sqlite_u64(file.size, "torrent file size")?)
            .bind(sqlite_u64(file.offset, "torrent file offset")?)
            .bind(priority)
            .bind(i64::from(file.selected))
            .bind(i64::from(file.padding))
            .execute(&mut *transaction)
            .await?;
        }
        for (index, piece) in metadata.pieces.iter().enumerate() {
            let index = i64::try_from(index).map_err(|_| StorageError::ValueOutOfRange {
                field: "torrent piece index",
            })?;
            let hash = match piece {
                PieceHash::V1(hash) => hash.as_slice(),
                PieceHash::V2(hash) => hash.as_slice(),
            };
            sqlx::query("INSERT INTO torrent_pieces (task_id, piece_index, hash) VALUES (?, ?, ?)")
                .bind(&id)
                .bind(index)
                .bind(hash)
                .execute(&mut *transaction)
                .await?;
        }
        for tracker in &metadata.trackers {
            sqlx::query("INSERT INTO torrent_trackers (task_id, tier, url) VALUES (?, ?, ?)")
                .bind(&id)
                .bind(i64::from(tracker.tier))
                .bind(&tracker.url)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    /// Load and validate a task's torrent metadata. Missing rows are distinct
    /// from corrupt rows so callers can fall back to parsing the source.
    pub async fn load_torrent_metadata(
        &self,
        task_id: Uuid,
    ) -> Result<Option<StoredTorrentMetadata>, StorageError> {
        const MAX_METAINFO_BYTES: usize = 16 * 1024 * 1024;
        let id = task_id.to_string();
        let row = sqlx::query_as::<_, TorrentMetadataRow>(
            "SELECT info_hash, name, version, piece_length, total_size, magnet_uri, metainfo FROM torrent_metadata WHERE task_id = ?",
        )
        .bind(&id)
        .fetch_optional(self.database.pool())
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        if row
            .metainfo
            .as_ref()
            .is_some_and(|bytes| bytes.is_empty() || bytes.len() > MAX_METAINFO_BYTES)
        {
            return Err(invalid_torrent_metadata(
                "stored original metainfo is empty or exceeds the safety limit",
            ));
        }
        let info_hash = InfoHash::from_hex(&row.info_hash).map_err(invalid_torrent_metadata)?;
        let version = parse_torrent_version(&row.version)?;
        let piece_length = u32::try_from(row.piece_length)
            .map_err(|_| invalid_torrent_metadata("piece length is outside the u32 range"))?;
        let total_size = u64::try_from(row.total_size)
            .map_err(|_| invalid_torrent_metadata("negative torrent total size"))?;

        let file_rows = sqlx::query_as::<_, TorrentFileRow>(
            "SELECT file_index, path, size, offset, priority, selected, padding FROM torrent_files WHERE task_id = ? ORDER BY file_index",
        )
        .bind(&id)
        .fetch_all(self.database.pool())
        .await?;
        let mut files = Vec::with_capacity(file_rows.len());
        for (expected, row) in file_rows.into_iter().enumerate() {
            if sqlite_usize(row.file_index, "torrent file index")? != expected {
                return Err(invalid_torrent_metadata(
                    "torrent file indices are not contiguous",
                ));
            }
            files.push(TorrentFile {
                path: row.path,
                size: u64::try_from(row.size)
                    .map_err(|_| invalid_torrent_metadata("negative torrent file size"))?,
                offset: u64::try_from(row.offset)
                    .map_err(|_| invalid_torrent_metadata("negative torrent file offset"))?,
                priority: parse_file_priority(&row.priority)?,
                selected: parse_sqlite_flag(row.selected, "selected")?,
                padding: parse_sqlite_flag(row.padding, "padding")?,
            });
        }

        let piece_rows = sqlx::query_as::<_, TorrentPieceRow>(
            "SELECT piece_index, hash FROM torrent_pieces WHERE task_id = ? ORDER BY piece_index",
        )
        .bind(&id)
        .fetch_all(self.database.pool())
        .await?;
        let mut pieces = Vec::with_capacity(piece_rows.len());
        for (expected, row) in piece_rows.into_iter().enumerate() {
            if sqlite_usize(row.piece_index, "torrent piece index")? != expected {
                return Err(invalid_torrent_metadata(
                    "torrent piece indices are not contiguous",
                ));
            }
            let piece =
                match row.hash.len() {
                    20 => {
                        let hash = row.hash.try_into().map_err(|_| {
                            invalid_torrent_metadata("invalid v1 piece hash length")
                        })?;
                        PieceHash::V1(hash)
                    }
                    32 => {
                        let hash = row.hash.try_into().map_err(|_| {
                            invalid_torrent_metadata("invalid v2 piece hash length")
                        })?;
                        PieceHash::V2(hash)
                    }
                    _ => {
                        return Err(invalid_torrent_metadata(
                            "piece hash must contain 20 or 32 bytes",
                        ));
                    }
                };
            pieces.push(piece);
        }

        let tracker_rows = sqlx::query_as::<_, TorrentTrackerRow>(
            "SELECT tier, url FROM torrent_trackers WHERE task_id = ? ORDER BY tier, url",
        )
        .bind(&id)
        .fetch_all(self.database.pool())
        .await?;
        let trackers = tracker_rows
            .into_iter()
            .map(|row| {
                Ok(TrackerInfo {
                    tier: u32::try_from(row.tier).map_err(|_| {
                        invalid_torrent_metadata("tracker tier is outside the u32 range")
                    })?,
                    url: row.url,
                })
            })
            .collect::<Result<Vec<_>, StorageError>>()?;
        let metadata = TorrentMetadata {
            info_hash,
            name: row.name,
            version,
            piece_length,
            pieces,
            files,
            trackers,
            magnet_uri: row.magnet_uri,
            total_size,
        };
        metadata.validate().map_err(invalid_torrent_metadata)?;
        Ok(Some(StoredTorrentMetadata {
            metadata,
            metainfo: row.metainfo,
        }))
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
    use super::{DownloadRepository, parse_status};
    use crate::Database;
    use nexus_core::{
        DownloadProtocol, DownloadStatus, DownloadTask, FilePriority, InfoHash, PieceHash,
        TorrentFile, TorrentMetadata, TorrentVersion, TrackerInfo,
    };

    fn torrent_metadata() -> TorrentMetadata {
        TorrentMetadata {
            info_hash: InfoHash::from_bytes([7; 20]),
            name: "example".to_owned(),
            version: TorrentVersion::V1,
            piece_length: 4,
            pieces: vec![PieceHash::V1([9; 20])],
            files: vec![TorrentFile {
                path: "data.bin".to_owned(),
                size: 4,
                offset: 0,
                priority: FilePriority::Normal,
                selected: true,
                padding: false,
            }],
            trackers: vec![TrackerInfo {
                url: "udp://tracker.example:80/announce".to_owned(),
                tier: 0,
            }],
            magnet_uri: None,
            total_size: 4,
        }
    }

    async fn repository_with_task() -> (Database, DownloadRepository, DownloadTask) {
        let database = Database::connect(":memory:").await.unwrap();
        let repository = DownloadRepository::new(database.clone());
        let task = DownloadTask::new(
            "example",
            "magnet:?xt=urn:btih:0102030405060708090a0b0c0d0e0f1011121314",
            DownloadProtocol::BitTorrent,
            "downloads",
        )
        .unwrap();
        repository.insert_task(&task).await.unwrap();
        (database, repository, task)
    }

    #[test]
    fn stored_status_names_are_explicit() {
        assert_eq!(
            parse_status("downloading").unwrap(),
            DownloadStatus::Downloading
        );
        assert!(parse_status("unknown").is_err());
    }

    #[tokio::test]
    async fn torrent_metadata_round_trip_replaces_rows() {
        let (database, repository, task) = repository_with_task().await;
        let metadata = torrent_metadata();
        repository
            .save_torrent_metadata(task.id, &metadata, Some(b"original metainfo"))
            .await
            .unwrap();
        let loaded = repository
            .load_torrent_metadata(task.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.metadata, metadata);
        assert_eq!(
            loaded.metainfo.as_deref(),
            Some(b"original metainfo".as_slice())
        );

        let mut replacement = metadata;
        replacement.files[0].selected = false;
        repository
            .save_torrent_metadata(task.id, &replacement, None)
            .await
            .unwrap();
        let loaded = repository
            .load_torrent_metadata(task.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.metadata, replacement);
        assert_eq!(loaded.metainfo, None);
        database.close().await;
    }

    #[tokio::test]
    async fn torrent_metadata_rejects_corrupt_paths_and_cascades_with_task() {
        let (database, repository, task) = repository_with_task().await;
        let metadata = torrent_metadata();
        repository
            .save_torrent_metadata(task.id, &metadata, None)
            .await
            .unwrap();
        sqlx::query("UPDATE torrent_files SET path = '../escape' WHERE task_id = ?")
            .bind(task.id.to_string())
            .execute(database.pool())
            .await
            .unwrap();
        assert!(repository.load_torrent_metadata(task.id).await.is_err());

        // Restore a valid row before checking the foreign-key cascade.
        sqlx::query("UPDATE torrent_files SET path = 'data.bin' WHERE task_id = ?")
            .bind(task.id.to_string())
            .execute(database.pool())
            .await
            .unwrap();
        assert!(repository.delete_task(task.id).await.unwrap());
        assert!(
            repository
                .load_torrent_metadata(task.id)
                .await
                .unwrap()
                .is_none()
        );
        database.close().await;
    }
}
