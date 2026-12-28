use super::{DownloadProtocol, DownloadStatus, ResumeMetadata, StatusTransitionError, Timestamp};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TaskError {
    /// A stable machine-readable error code, suitable for logs and UI mapping.
    pub code: String,
    /// A concise user-facing message. Paths and credentials must not be placed
    /// in this field unless explicitly required by the caller.
    pub message: String,
}

impl TaskError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum TaskValidationError {
    #[error("filename cannot be empty")]
    EmptyFilename,
    #[error("source URI cannot be empty")]
    EmptySource,
    #[error("destination cannot be empty")]
    EmptyDestination,
    #[error("source URI does not match the selected protocol")]
    ProtocolMismatch,
    #[error("downloaded bytes cannot exceed total size")]
    InvalidProgress,
}

/// Metadata shared by every future download engine. It contains no network
/// state, file contents, or engine-specific pointers.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DownloadTask {
    pub id: Uuid,
    pub filename: String,
    pub source_uri: String,
    pub protocol: DownloadProtocol,
    pub destination: PathBuf,
    pub total_size: u64,
    pub downloaded_bytes: u64,
    pub status: DownloadStatus,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub error: Option<TaskError>,
    /// Validators, range support and segment progress needed for safe
    /// resume. Defaults to empty for Phase 1 records and new tasks.
    #[serde(default)]
    pub resume: ResumeMetadata,
}

impl DownloadTask {
    pub fn new(
        filename: impl Into<String>,
        source_uri: impl Into<String>,
        protocol: DownloadProtocol,
        destination: impl Into<PathBuf>,
    ) -> Result<Self, TaskValidationError> {
        Self::new_with_id(Uuid::new_v4(), filename, source_uri, protocol, destination)
    }

    pub fn new_with_id(
        id: Uuid,
        filename: impl Into<String>,
        source_uri: impl Into<String>,
        protocol: DownloadProtocol,
        destination: impl Into<PathBuf>,
    ) -> Result<Self, TaskValidationError> {
        let filename = filename.into();
        let source_uri = source_uri.into();
        let destination = destination.into();
        if filename.trim().is_empty() {
            return Err(TaskValidationError::EmptyFilename);
        }
        if source_uri.trim().is_empty() {
            return Err(TaskValidationError::EmptySource);
        }
        if destination.as_os_str().is_empty() {
            return Err(TaskValidationError::EmptyDestination);
        }
        if DownloadProtocol::from_source_uri(&source_uri) != Some(protocol) {
            return Err(TaskValidationError::ProtocolMismatch);
        }
        let now = Timestamp::now();
        Ok(Self {
            id,
            filename,
            source_uri,
            protocol,
            destination,
            total_size: 0,
            downloaded_bytes: 0,
            status: DownloadStatus::Pending,
            created_at: now,
            updated_at: now,
            error: None,
            resume: ResumeMetadata::default(),
        })
    }

    /// Integer percentage, calculated with widening arithmetic to avoid
    /// overflow. Unknown size is represented by zero unless already complete.
    pub fn progress_percent(&self) -> u8 {
        if self.total_size == 0 {
            return if self.status == DownloadStatus::Completed {
                100
            } else {
                0
            };
        }
        let progress = (u128::from(self.downloaded_bytes) * 100) / u128::from(self.total_size);
        progress.min(100) as u8
    }

    pub fn set_progress(
        &mut self,
        downloaded_bytes: u64,
        total_size: u64,
    ) -> Result<(), TaskValidationError> {
        if total_size != 0 && downloaded_bytes > total_size {
            return Err(TaskValidationError::InvalidProgress);
        }
        self.downloaded_bytes = downloaded_bytes;
        self.total_size = total_size;
        self.updated_at = Timestamp::now();
        Ok(())
    }

    pub fn transition_to(&mut self, next: DownloadStatus) -> Result<(), StatusTransitionError> {
        if !self.status.can_transition_to(next) {
            return Err(StatusTransitionError {
                from: self.status,
                to: next,
            });
        }
        self.status = next;
        self.updated_at = Timestamp::now();
        if next == DownloadStatus::Completed {
            self.downloaded_bytes = self.total_size;
            self.error = None;
        } else if next != DownloadStatus::Failed {
            self.error = None;
        }
        Ok(())
    }

    pub fn fail(&mut self, error: TaskError) {
        self.error = Some(error);
        self.status = DownloadStatus::Failed;
        self.updated_at = Timestamp::now();
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct DownloadStatistics {
    pub total_tasks: u64,
    pub active_tasks: u64,
    pub queued_tasks: u64,
    pub completed_tasks: u64,
    /// Bytes transferred across the supplied task snapshots.
    pub total_bytes: u64,
    /// Engine-provided rates; zero means that no engine is reporting a rate.
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
}

pub fn calculate_statistics(tasks: &[DownloadTask]) -> DownloadStatistics {
    calculate_statistics_from(tasks.iter())
}

/// Allocation-free statistics projection for callers holding task references
/// from more than one collection (for example, demo and persisted records).
pub fn calculate_statistics_from<'a>(
    tasks: impl IntoIterator<Item = &'a DownloadTask>,
) -> DownloadStatistics {
    let mut statistics = DownloadStatistics::default();
    for task in tasks {
        statistics.total_tasks = statistics.total_tasks.saturating_add(1);
        statistics.active_tasks += u64::from(task.status.is_active());
        statistics.queued_tasks += u64::from(task.status.is_queued());
        statistics.completed_tasks += u64::from(task.status == DownloadStatus::Completed);
        statistics.total_bytes = statistics.total_bytes.saturating_add(task.downloaded_bytes);
    }
    statistics
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> DownloadTask {
        DownloadTask::new_with_id(
            Uuid::nil(),
            "archive.zip",
            "https://example.com/archive.zip",
            DownloadProtocol::Https,
            "/tmp",
        )
        .unwrap()
    }

    #[test]
    fn progress_uses_integer_arithmetic_and_clamps() {
        let mut task = task();
        task.set_progress(1, 3).unwrap();
        assert_eq!(task.progress_percent(), 33);
        task.set_progress(u64::MAX, 0).unwrap();
        assert_eq!(task.progress_percent(), 0);
        task.status = DownloadStatus::Completed;
        assert_eq!(task.progress_percent(), 100);
    }

    #[test]
    fn task_validation_rejects_mismatched_protocol() {
        let error = DownloadTask::new(
            "file",
            "magnet:?xt=urn:btih:abcdef",
            DownloadProtocol::Http,
            "/tmp",
        )
        .unwrap_err();
        assert_eq!(error, TaskValidationError::ProtocolMismatch);
    }

    #[test]
    fn statistics_do_not_invent_transfer_rates() {
        let mut task = task();
        task.set_progress(50, 100).unwrap();
        task.status = DownloadStatus::Downloading;
        let statistics = calculate_statistics(&[task]);
        assert_eq!(statistics.total_tasks, 1);
        assert_eq!(statistics.active_tasks, 1);
        assert_eq!(statistics.total_bytes, 50);
        assert_eq!(statistics.download_speed_bps, 0);
    }
}
