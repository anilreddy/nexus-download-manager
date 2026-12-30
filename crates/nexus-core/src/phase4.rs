//! Phase 4 domain types and deterministic planning primitives.
//!
//! These types deliberately contain no GPUI, networking, filesystem, or
//! database handles. The existing download task schema remains unchanged;
//! Phase 4 metadata is persisted in separate additive tables.

use super::{DownloadStatus, DownloadTask, Timestamp};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use thiserror::Error;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Highest,
    High,
    #[default]
    Normal,
    Low,
    Lowest,
}

impl Priority {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Highest => "highest",
            Self::High => "high",
            Self::Normal => "normal",
            Self::Low => "low",
            Self::Lowest => "lowest",
        }
    }

    /// Larger values are scheduled first. The ordering is stable for equal
    /// priorities because queue position is the secondary key.
    pub const fn rank(self) -> u8 {
        match self {
            Self::Highest => 4,
            Self::High => 3,
            Self::Normal => 2,
            Self::Low => 1,
            Self::Lowest => 0,
        }
    }

    pub fn parse(value: &str) -> Result<Self, Phase4Error> {
        match value {
            "highest" => Ok(Self::Highest),
            "high" => Ok(Self::High),
            "normal" => Ok(Self::Normal),
            "low" => Ok(Self::Low),
            "lowest" => Ok(Self::Lowest),
            other => Err(Phase4Error::InvalidPriority(other.to_owned())),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueState {
    #[default]
    Active,
    Paused,
    Scheduled,
}

impl QueueState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Scheduled => "scheduled",
        }
    }

    pub fn parse(value: &str) -> Result<Self, Phase4Error> {
        match value {
            "active" => Ok(Self::Active),
            "paused" => Ok(Self::Paused),
            "scheduled" => Ok(Self::Scheduled),
            other => Err(Phase4Error::InvalidQueueState(other.to_owned())),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    pub id: Uuid,
    pub name: String,
    pub position: u32,
    /// `None` means that the global application limit applies.
    pub max_concurrent: Option<u32>,
    /// Bytes/second; zero means unlimited.
    pub bandwidth_limit_bps: u64,
    pub state: QueueState,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Queue {
    pub fn new(name: impl Into<String>) -> Result<Self, Phase4Error> {
        let name = name.into();
        validate_name("queue", &name)?;
        let now = Timestamp::now();
        Ok(Self {
            id: Uuid::new_v4(),
            name,
            position: 0,
            max_concurrent: None,
            bandwidth_limit_bps: 0,
            state: QueueState::Active,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn validate(&self) -> Result<(), Phase4Error> {
        validate_name("queue", &self.name)?;
        if self.max_concurrent == Some(0) {
            return Err(Phase4Error::InvalidConcurrency);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct QueueItem {
    pub task_id: Uuid,
    pub queue_id: Uuid,
    pub position: u32,
    pub priority: Priority,
    pub added_at: Timestamp,
}

impl QueueItem {
    pub fn new(task_id: Uuid, queue_id: Uuid, position: u32) -> Self {
        Self {
            task_id,
            queue_id,
            position,
            priority: Priority::Normal,
            added_at: Timestamp::now(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrityAlgorithm {
    #[default]
    Sha256,
    Md5,
}

impl IntegrityAlgorithm {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Md5 => "md5",
        }
    }

    pub fn parse(value: &str) -> Result<Self, Phase4Error> {
        match value {
            "sha256" => Ok(Self::Sha256),
            "md5" => Ok(Self::Md5),
            other => Err(Phase4Error::InvalidIntegrityAlgorithm(other.to_owned())),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrityState {
    #[default]
    NotChecked,
    Pending,
    Verified,
    Failed,
}

impl IntegrityState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotChecked => "not_checked",
            Self::Pending => "pending",
            Self::Verified => "verified",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Result<Self, Phase4Error> {
        match value {
            "not_checked" => Ok(Self::NotChecked),
            "pending" => Ok(Self::Pending),
            "verified" => Ok(Self::Verified),
            "failed" => Ok(Self::Failed),
            other => Err(Phase4Error::InvalidIntegrityState(other.to_owned())),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct IntegrityStatus {
    pub state: IntegrityState,
    pub algorithm: Option<IntegrityAlgorithm>,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub checked_at: Option<Timestamp>,
    pub error: Option<String>,
}

impl Default for IntegrityStatus {
    fn default() -> Self {
        Self {
            state: IntegrityState::NotChecked,
            algorithm: None,
            expected: None,
            actual: None,
            checked_at: None,
            error: None,
        }
    }
}

impl IntegrityStatus {
    pub fn verified(algorithm: IntegrityAlgorithm, expected: String, actual: String) -> Self {
        Self {
            state: IntegrityState::Verified,
            algorithm: Some(algorithm),
            expected: Some(expected),
            actual: Some(actual),
            checked_at: Some(Timestamp::now()),
            error: None,
        }
    }

    pub fn failed(algorithm: IntegrityAlgorithm, expected: String, actual: String) -> Self {
        Self {
            state: IntegrityState::Failed,
            algorithm: Some(algorithm),
            expected: Some(expected),
            actual: Some(actual),
            checked_at: Some(Timestamp::now()),
            error: Some("checksum mismatch".to_owned()),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TaskOrganisation {
    pub task_id: Uuid,
    pub category_id: Option<Uuid>,
    pub tags: Vec<String>,
    pub scheduled_at: Option<Timestamp>,
    pub integrity: IntegrityStatus,
}

impl TaskOrganisation {
    pub fn new(task_id: Uuid) -> Self {
        Self {
            task_id,
            category_id: None,
            tags: Vec::new(),
            scheduled_at: None,
            integrity: IntegrityStatus::default(),
        }
    }

    pub fn validate(&self) -> Result<(), Phase4Error> {
        for tag in &self.tags {
            validate_tag(tag)?;
        }
        if let Some(expected) = &self.integrity.expected {
            validate_checksum(expected)?;
        }
        if let Some(actual) = &self.integrity.actual {
            validate_checksum(actual)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: Uuid,
    pub name: String,
    /// Lowercase filename extensions without a leading dot.
    pub extensions: Vec<String>,
    pub destination: PathBuf,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Category {
    pub fn new(
        name: impl Into<String>,
        destination: impl Into<PathBuf>,
    ) -> Result<Self, Phase4Error> {
        let name = name.into();
        validate_name("category", &name)?;
        let destination = destination.into();
        if destination.as_os_str().is_empty() {
            return Err(Phase4Error::EmptyDestination);
        }
        let now = Timestamp::now();
        Ok(Self {
            id: Uuid::new_v4(),
            name,
            extensions: Vec::new(),
            destination,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn validate(&self) -> Result<(), Phase4Error> {
        validate_name("category", &self.name)?;
        if self.destination.as_os_str().is_empty() {
            return Err(Phase4Error::EmptyDestination);
        }
        for extension in &self.extensions {
            validate_extension(extension)?;
        }
        Ok(())
    }

    pub fn matches_filename(&self, filename: &str) -> bool {
        let extension = filename.rsplit('.').next().unwrap_or_default();
        self.extensions
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(extension))
    }
}

/// Select the most specific matching extension, then the category position.
pub fn assign_category<'a>(filename: &str, categories: &'a [Category]) -> Option<&'a Category> {
    let extension = filename.rsplit('.').next().unwrap_or_default();
    let mut best: Option<(&Category, usize)> = None;
    for category in categories {
        for candidate in &category.extensions {
            if candidate.eq_ignore_ascii_case(extension)
                && best.is_none_or(|(_, length)| candidate.len() > length)
            {
                best = Some((category, candidate.len()));
            }
        }
    }
    best.map(|(category, _)| category)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleTarget {
    Task(Uuid),
    Queue(Uuid),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleAction {
    Start,
    Pause,
    Resume,
}

impl ScheduleAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Pause => "pause",
            Self::Resume => "resume",
        }
    }

    pub fn parse(value: &str) -> Result<Self, Phase4Error> {
        match value {
            "start" => Ok(Self::Start),
            "pause" => Ok(Self::Pause),
            "resume" => Ok(Self::Resume),
            other => Err(Phase4Error::InvalidScheduleAction(other.to_owned())),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monday => "monday",
            Self::Tuesday => "tuesday",
            Self::Wednesday => "wednesday",
            Self::Thursday => "thursday",
            Self::Friday => "friday",
            Self::Saturday => "saturday",
            Self::Sunday => "sunday",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recurrence {
    Once,
    Daily,
    Weekly { weekday: Weekday },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct QuietHours {
    /// Minutes after local midnight, inclusive.
    pub start_minute: u16,
    /// Minutes after local midnight, exclusive. May be earlier than start for
    /// an interval crossing midnight.
    pub end_minute: u16,
}

impl QuietHours {
    pub fn contains(self, minute: u16) -> bool {
        if minute >= 1_440 || self.start_minute >= 1_440 || self.end_minute >= 1_440 {
            return false;
        }
        if self.start_minute == self.end_minute {
            return false;
        }
        if self.start_minute < self.end_minute {
            minute >= self.start_minute && minute < self.end_minute
        } else {
            minute >= self.start_minute || minute < self.end_minute
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: Uuid,
    pub target: ScheduleTarget,
    pub action: ScheduleAction,
    /// UTC instant in milliseconds. The timezone is retained for recurrence
    /// and for displaying the user's intended local time.
    pub run_at: Timestamp,
    pub timezone: String,
    pub recurrence: Recurrence,
    pub quiet_hours: Option<QuietHours>,
    pub enabled: bool,
    pub last_run_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Schedule {
    pub fn new(
        target: ScheduleTarget,
        action: ScheduleAction,
        run_at: Timestamp,
        timezone: impl Into<String>,
    ) -> Result<Self, Phase4Error> {
        let timezone = timezone.into();
        if timezone.trim().is_empty() {
            return Err(Phase4Error::EmptyTimezone);
        }
        let now = Timestamp::now();
        Ok(Self {
            id: Uuid::new_v4(),
            target,
            action,
            run_at,
            timezone,
            recurrence: Recurrence::Once,
            quiet_hours: None,
            enabled: true,
            last_run_at: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn validate(&self) -> Result<(), Phase4Error> {
        if self.timezone.trim().is_empty() {
            return Err(Phase4Error::EmptyTimezone);
        }
        if let Some(quiet) = self.quiet_hours
            && (quiet.start_minute >= 1_440 || quiet.end_minute >= 1_440)
        {
            return Err(Phase4Error::InvalidQuietHours);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BandwidthProfile {
    pub id: Uuid,
    pub name: String,
    /// Zero means unlimited for each corresponding scope.
    pub global_download_bps: u64,
    pub per_download_bps: u64,
    pub torrent_upload_bps: u64,
    pub starts_at: Option<Timestamp>,
    pub ends_at: Option<Timestamp>,
    pub timezone: String,
    pub enabled: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl BandwidthProfile {
    pub fn new(name: impl Into<String>) -> Result<Self, Phase4Error> {
        let name = name.into();
        validate_name("bandwidth profile", &name)?;
        let now = Timestamp::now();
        Ok(Self {
            id: Uuid::new_v4(),
            name,
            global_download_bps: 0,
            per_download_bps: 0,
            torrent_upload_bps: 0,
            starts_at: None,
            ends_at: None,
            timezone: "UTC".to_owned(),
            enabled: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn validate(&self) -> Result<(), Phase4Error> {
        validate_name("bandwidth profile", &self.name)?;
        if self.timezone.trim().is_empty() {
            return Err(Phase4Error::EmptyTimezone);
        }
        if self.starts_at.is_some() && self.ends_at.is_some() && self.starts_at >= self.ends_at {
            return Err(Phase4Error::InvalidTimeRange);
        }
        Ok(())
    }

    pub fn is_active_at(&self, now: Timestamp) -> bool {
        self.enabled
            && self.starts_at.is_none_or(|start| now >= start)
            && self.ends_at.is_none_or(|end| now < end)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllocationRequest {
    pub task_id: Uuid,
    pub queue_id: Option<Uuid>,
    pub priority: Priority,
    pub queue_limit_bps: u64,
    pub per_download_limit_bps: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Allocation {
    pub task_id: Uuid,
    pub rate_bps: u64,
}

/// Deterministic fair-share allocation. Every request receives at least one
/// byte/second when the global budget is nonzero, then remaining budget is
/// distributed by priority in rounds without exceeding per-download or queue
/// caps. A zero global budget means unlimited and therefore no allocation is
/// imposed by this function.
pub fn allocate_bandwidth(
    global_limit_bps: u64,
    requests: &[AllocationRequest],
) -> Vec<Allocation> {
    if global_limit_bps == 0 {
        return requests
            .iter()
            .map(|request| Allocation {
                task_id: request.task_id,
                rate_bps: request.per_download_limit_bps,
            })
            .collect();
    }
    let mut rates = vec![0_u64; requests.len()];
    let mut queue_spent: HashMap<Option<Uuid>, u64> = HashMap::new();
    let mut remaining = global_limit_bps;
    let order: Vec<usize> = {
        let mut order: Vec<usize> = (0..requests.len()).collect();
        order.sort_by(|left, right| {
            requests[*right]
                .priority
                .rank()
                .cmp(&requests[*left].priority.rank())
                .then_with(|| requests[*left].task_id.cmp(&requests[*right].task_id))
        });
        order
    };
    // Recompute the quantum after capped requests leave the round. This
    // approximates priority-weighted fair sharing without iterating once per
    // byte or allowing a large request to consume the entire budget.
    loop {
        let active: Vec<usize> = order
            .iter()
            .copied()
            .filter(|index| {
                let request = &requests[*index];
                let queue_spent_for_request =
                    queue_spent.get(&request.queue_id).copied().unwrap_or(0);
                let per_download_room = if request.per_download_limit_bps == 0 {
                    remaining
                } else {
                    request.per_download_limit_bps.saturating_sub(rates[*index])
                };
                let queue_room = if request.queue_limit_bps == 0 {
                    remaining
                } else {
                    request
                        .queue_limit_bps
                        .saturating_sub(queue_spent_for_request)
                };
                per_download_room > 0 && queue_room > 0 && remaining > 0
            })
            .collect();
        if active.is_empty() {
            break;
        }
        let total_weight = active
            .iter()
            .map(|index| u64::from(requests[*index].priority.rank()) + 1)
            .sum::<u64>();
        let quantum = (remaining / total_weight).max(1);
        let mut progressed = false;
        for index in active {
            let request = &requests[index];
            let weight = u64::from(request.priority.rank()) + 1;
            let desired = quantum.saturating_mul(weight).min(remaining);
            let per_download_room = if request.per_download_limit_bps == 0 {
                remaining
            } else {
                request.per_download_limit_bps.saturating_sub(rates[index])
            };
            let queue_spent_for_request = queue_spent.get(&request.queue_id).copied().unwrap_or(0);
            let queue_room = if request.queue_limit_bps == 0 {
                remaining
            } else {
                request
                    .queue_limit_bps
                    .saturating_sub(queue_spent_for_request)
            };
            let grant = desired
                .min(per_download_room)
                .min(queue_room)
                .min(remaining);
            if grant == 0 {
                continue;
            }
            rates[index] = rates[index].saturating_add(grant);
            remaining = remaining.saturating_sub(grant);
            *queue_spent.entry(request.queue_id).or_insert(0) += grant;
            progressed = true;
        }
        if !progressed || remaining == 0 {
            break;
        }
    }
    requests
        .iter()
        .zip(rates)
        .map(|(request, rate_bps)| Allocation {
            task_id: request.task_id,
            rate_bps: if request.per_download_limit_bps == 0 {
                rate_bps
            } else {
                rate_bps.min(request.per_download_limit_bps)
            },
        })
        .collect()
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BrowserDownloadRequest {
    pub url: String,
    pub filename: Option<String>,
    pub queue_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
    pub tags: Vec<String>,
    /// A caller-provided stable key used only for duplicate suppression.
    pub duplicate_key: Option<String>,
}

impl BrowserDownloadRequest {
    pub fn validate(&self) -> Result<(), Phase4Error> {
        if self.url.trim().is_empty() || self.url.len() > 8_192 {
            return Err(Phase4Error::InvalidBrowserUrl);
        }
        if self.tags.len() > 32 || self.tags.iter().any(|tag| validate_tag(tag).is_err()) {
            return Err(Phase4Error::InvalidTags);
        }
        if let Some(filename) = &self.filename {
            validate_filename(filename)?;
        }
        if self
            .duplicate_key
            .as_ref()
            .is_some_and(|key| key.len() > 8_192)
        {
            return Err(Phase4Error::InvalidDuplicateKey);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationCategory {
    DownloadCompleted,
    DownloadFailed,
    QueueCompleted,
    ScheduledDownloadStarted,
    IntegrityVerificationFailed,
}

impl NotificationCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DownloadCompleted => "download_completed",
            Self::DownloadFailed => "download_failed",
            Self::QueueCompleted => "queue_completed",
            Self::ScheduledDownloadStarted => "scheduled_download_started",
            Self::IntegrityVerificationFailed => "integrity_verification_failed",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NotificationPreferences {
    pub download_completed: bool,
    pub download_failed: bool,
    pub queue_completed: bool,
    pub scheduled_download_started: bool,
    pub integrity_verification_failed: bool,
    /// Suppress repeated categories for this many milliseconds.
    pub cooldown_ms: u64,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            download_completed: true,
            download_failed: true,
            queue_completed: true,
            scheduled_download_started: true,
            integrity_verification_failed: true,
            cooldown_ms: 30_000,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Phase4Settings {
    pub notifications: NotificationPreferences,
    pub browser_integration_enabled: bool,
    /// Zero asks the operating system to select an available loopback port.
    pub browser_bridge_port: u16,
    /// Exact Chrome/Firefox extension origins allowed to use browser CORS.
    /// Empty disables browser CORS until the user approves an installation.
    #[serde(default)]
    pub browser_extension_origins: Vec<String>,
}

impl NotificationPreferences {
    pub fn allows(&self, category: NotificationCategory) -> bool {
        match category {
            NotificationCategory::DownloadCompleted => self.download_completed,
            NotificationCategory::DownloadFailed => self.download_failed,
            NotificationCategory::QueueCompleted => self.queue_completed,
            NotificationCategory::ScheduledDownloadStarted => self.scheduled_download_started,
            NotificationCategory::IntegrityVerificationFailed => self.integrity_verification_failed,
        }
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum Phase4Error {
    #[error("{0} name cannot be empty or contain control characters")]
    InvalidName(String),
    #[error("queue concurrency must be greater than zero")]
    InvalidConcurrency,
    #[error("invalid priority: {0}")]
    InvalidPriority(String),
    #[error("invalid queue state: {0}")]
    InvalidQueueState(String),
    #[error("invalid integrity algorithm: {0}")]
    InvalidIntegrityAlgorithm(String),
    #[error("invalid integrity state: {0}")]
    InvalidIntegrityState(String),
    #[error("invalid schedule action: {0}")]
    InvalidScheduleAction(String),
    #[error("timezone cannot be empty")]
    EmptyTimezone,
    #[error("timezone is invalid: {0}")]
    InvalidTimezone(String),
    #[error("schedule timestamp is outside the supported range")]
    ScheduleOutOfRange,
    #[error("schedule occurrence could not be calculated")]
    ScheduleCalculationFailed,
    #[error("quiet-hours minute must be less than 1440")]
    InvalidQuietHours,
    #[error("bandwidth profile time range is invalid")]
    InvalidTimeRange,
    #[error("destination cannot be empty")]
    EmptyDestination,
    #[error("tag must contain 1..=64 printable characters")]
    InvalidTag,
    #[error("invalid tags")]
    InvalidTags,
    #[error("filename must be a safe single path component")]
    InvalidFilename,
    #[error("checksum must be a nonempty hexadecimal string")]
    InvalidChecksum,
    #[error("extension must contain 1..=16 ASCII alphanumeric characters")]
    InvalidExtension,
    #[error("browser URL is empty or too long")]
    InvalidBrowserUrl,
    #[error("duplicate key is too long")]
    InvalidDuplicateKey,
    #[error("queue or task was not found")]
    NotFound,
    #[error("operation would violate queue concurrency or state constraints")]
    InvalidOperation,
}

impl From<jiff::Error> for Phase4Error {
    fn from(_: jiff::Error) -> Self {
        Self::ScheduleCalculationFailed
    }
}

fn validate_name(kind: &str, value: &str) -> Result<(), Phase4Error> {
    if value.trim().is_empty()
        || value.len() > 128
        || value.chars().any(|character| character.is_control())
    {
        return Err(Phase4Error::InvalidName(kind.to_owned()));
    }
    Ok(())
}

fn validate_tag(value: &str) -> Result<(), Phase4Error> {
    if value.is_empty() || value.len() > 64 || value.chars().any(|character| character.is_control())
    {
        return Err(Phase4Error::InvalidTag);
    }
    Ok(())
}

fn validate_filename(value: &str) -> Result<(), Phase4Error> {
    if value.is_empty()
        || value == "."
        || value == ".."
        || value.contains(['/', '\\'])
        || value.chars().any(|character| character.is_control())
    {
        return Err(Phase4Error::InvalidFilename);
    }
    Ok(())
}

fn validate_checksum(value: &str) -> Result<(), Phase4Error> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Phase4Error::InvalidChecksum);
    }
    Ok(())
}

fn validate_extension(value: &str) -> Result<(), Phase4Error> {
    if value.is_empty()
        || value.len() > 16
        || !value.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        return Err(Phase4Error::InvalidExtension);
    }
    Ok(())
}

/// Return queued task IDs in deterministic priority/position order while
/// respecting queue state and global/per-queue active limits. The caller
/// starts exactly the returned IDs; this function never performs I/O.
pub fn plan_queue_starts(
    queues: &[Queue],
    items: &[QueueItem],
    tasks: &[DownloadTask],
    global_limit: u32,
) -> Vec<Uuid> {
    plan_queue(queues, items, tasks, global_limit, None, |status| {
        matches!(status, DownloadStatus::Pending | DownloadStatus::Queued)
    })
}

/// Select starts for one queue while counting active work in every queue.
pub fn plan_queue_starts_for_queue(
    queues: &[Queue],
    items: &[QueueItem],
    tasks: &[DownloadTask],
    global_limit: u32,
    queue_id: Uuid,
) -> Vec<Uuid> {
    plan_queue(
        queues,
        items,
        tasks,
        global_limit,
        Some(queue_id),
        |status| matches!(status, DownloadStatus::Pending | DownloadStatus::Queued),
    )
}

/// Return paused task IDs in deterministic priority/position order while
/// respecting the same queue state and concurrency limits as [`plan_queue_starts`].
pub fn plan_queue_resumes(
    queues: &[Queue],
    items: &[QueueItem],
    tasks: &[DownloadTask],
    global_limit: u32,
) -> Vec<Uuid> {
    plan_queue(queues, items, tasks, global_limit, None, |status| {
        status == DownloadStatus::Paused
    })
}

/// Select paused task resumes for one queue without ignoring other queues.
pub fn plan_queue_resumes_for_queue(
    queues: &[Queue],
    items: &[QueueItem],
    tasks: &[DownloadTask],
    global_limit: u32,
    queue_id: Uuid,
) -> Vec<Uuid> {
    plan_queue(
        queues,
        items,
        tasks,
        global_limit,
        Some(queue_id),
        |status| status == DownloadStatus::Paused,
    )
}

/// Select failed tasks for an explicit retry without making the periodic
/// scheduler retry terminal work automatically. Other queues still count
/// towards the same global and per-queue concurrency budgets.
pub fn plan_queue_retries_for_queue(
    queues: &[Queue],
    items: &[QueueItem],
    tasks: &[DownloadTask],
    global_limit: u32,
    queue_id: Uuid,
) -> Vec<Uuid> {
    plan_queue(
        queues,
        items,
        tasks,
        global_limit,
        Some(queue_id),
        |status| status == DownloadStatus::Failed,
    )
}

fn plan_queue(
    queues: &[Queue],
    items: &[QueueItem],
    tasks: &[DownloadTask],
    global_limit: u32,
    target_queue: Option<Uuid>,
    predicate: impl Fn(DownloadStatus) -> bool,
) -> Vec<Uuid> {
    let active_by_queue = active_counts(queues, items, tasks);
    let queued_ids = items
        .iter()
        .map(|item| item.task_id)
        .collect::<HashSet<_>>();
    let unqueued_active = tasks
        .iter()
        .filter(|task| task.status.is_active() && !queued_ids.contains(&task.id))
        .count();
    let unqueued_active = u32::try_from(unqueued_active).unwrap_or(u32::MAX);
    let global_active = active_by_queue
        .values()
        .sum::<u32>()
        .saturating_add(unqueued_active);
    let mut slots = global_limit.saturating_sub(global_active);
    if slots == 0 {
        return Vec::new();
    }
    let mut candidates: Vec<&QueueItem> = items
        .iter()
        .filter(|item| {
            target_queue.is_none_or(|queue_id| item.queue_id == queue_id)
                && tasks
                    .iter()
                    .any(|task| task.id == item.task_id && predicate(task.status))
        })
        .collect();
    candidates.sort_by(|left, right| {
        right
            .priority
            .rank()
            .cmp(&left.priority.rank())
            .then_with(|| left.position.cmp(&right.position))
            .then_with(|| left.task_id.cmp(&right.task_id))
    });
    let mut result = Vec::new();
    let mut selected_by_queue: HashMap<Uuid, u32> = HashMap::new();
    for item in candidates {
        let Some(queue) = queues.iter().find(|queue| queue.id == item.queue_id) else {
            continue;
        };
        if queue.state != QueueState::Active || slots == 0 {
            continue;
        }
        let active = active_by_queue.get(&queue.id).copied().unwrap_or(0)
            + selected_by_queue.get(&queue.id).copied().unwrap_or(0);
        let queue_limit = queue.max_concurrent.unwrap_or(u32::MAX);
        if active >= queue_limit {
            continue;
        }
        result.push(item.task_id);
        *selected_by_queue.entry(queue.id).or_insert(0) += 1;
        slots -= 1;
    }
    result
}

fn active_counts(
    queues: &[Queue],
    items: &[QueueItem],
    tasks: &[DownloadTask],
) -> HashMap<Uuid, u32> {
    let mut counts = HashMap::new();
    for queue in queues {
        counts.insert(queue.id, 0);
    }
    for item in items {
        if let Some(task) = tasks.iter().find(|task| task.id == item.task_id)
            && task.status.is_active()
        {
            *counts.entry(item.queue_id).or_insert(0) += 1;
        }
    }
    counts
}

/// Derive a non-reversible duplicate key from safe URL components only.
/// Userinfo, query values, and fragments are credentials or signed data and
/// are excluded before hashing. Query variants therefore identify the same
/// resource without persisting the signed URL itself.
pub fn duplicate_key(url: &str) -> String {
    use sha2::{Digest as _, Sha256};

    let canonical = url::Url::parse(url.trim())
        .ok()
        .filter(|parsed| matches!(parsed.scheme(), "http" | "https"))
        .map(|mut parsed| {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.set_query(None);
            parsed.set_fragment(None);
            parsed.to_string()
        })
        .unwrap_or_default();
    let digest = Sha256::digest(canonical.as_bytes());
    format!("sha256:{}", hex::encode(digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: Uuid, status: DownloadStatus) -> DownloadTask {
        let mut task = DownloadTask::new(
            "file.zip",
            "https://example.com/file.zip",
            super::super::DownloadProtocol::Https,
            "/tmp",
        )
        .unwrap();
        task.id = id;
        task.status = status;
        task
    }

    #[test]
    fn priorities_have_stable_order() {
        assert!(Priority::Highest.rank() > Priority::High.rank());
        assert!(Priority::Lowest.rank() < Priority::Normal.rank());
        assert_eq!(Priority::parse("high").unwrap(), Priority::High);
    }

    #[test]
    fn quiet_hours_cross_midnight_and_validate_bounds() {
        let quiet = QuietHours {
            start_minute: 22 * 60,
            end_minute: 6 * 60,
        };
        assert!(quiet.contains(23 * 60));
        assert!(quiet.contains(2 * 60));
        assert!(!quiet.contains(12 * 60));
        assert!(!quiet.contains(1_440));
    }

    #[test]
    fn category_matching_is_case_insensitive() {
        let mut category = Category::new("Archives", "/tmp/archives").unwrap();
        category.extensions = vec!["zip".to_owned(), "tar".to_owned()];
        assert!(assign_category("BACKUP.ZIP", &[category]).is_some());
        assert!(assign_category("notes.txt", &[]).is_none());
    }

    #[test]
    fn bandwidth_allocation_respects_caps_and_is_deterministic() {
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let requests = vec![
            AllocationRequest {
                task_id: first,
                queue_id: None,
                priority: Priority::High,
                queue_limit_bps: 0,
                per_download_limit_bps: 100,
            },
            AllocationRequest {
                task_id: second,
                queue_id: None,
                priority: Priority::Normal,
                queue_limit_bps: 0,
                per_download_limit_bps: 0,
            },
        ];
        let allocations = allocate_bandwidth(150, &requests);
        assert_eq!(
            allocations
                .iter()
                .map(|allocation| allocation.rate_bps)
                .sum::<u64>(),
            150
        );
        assert!(allocations[0].rate_bps <= 100);
        assert!(allocations.iter().all(|allocation| allocation.rate_bps > 0));
        assert_eq!(allocations, allocate_bandwidth(150, &requests));
    }

    #[test]
    fn queue_planner_respects_global_and_queue_limits() {
        let queue = Queue::new("Work").unwrap();
        let mut queue = queue;
        queue.max_concurrent = Some(1);
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let items = vec![
            QueueItem::new(first, queue.id, 0),
            QueueItem::new(second, queue.id, 1),
        ];
        let tasks = vec![
            task(first, DownloadStatus::Queued),
            task(second, DownloadStatus::Queued),
        ];
        assert_eq!(
            plan_queue_starts(&[queue.clone()], &items, &tasks, 2),
            vec![first]
        );
        let mut active_tasks = tasks;
        active_tasks[0].status = DownloadStatus::Downloading;
        assert!(plan_queue_starts(&[queue], &items, &active_tasks, 2).is_empty());
    }

    #[test]
    fn queue_resume_planner_respects_limits() {
        let mut queue = Queue::new("Work").unwrap();
        queue.max_concurrent = Some(1);
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let items = vec![
            QueueItem::new(first, queue.id, 0),
            QueueItem::new(second, queue.id, 1),
        ];
        let tasks = vec![
            task(first, DownloadStatus::Paused),
            task(second, DownloadStatus::Paused),
        ];
        assert_eq!(
            plan_queue_resumes(&[queue.clone()], &items, &tasks, 2),
            vec![first]
        );
        let mut active_tasks = tasks;
        active_tasks[0].status = DownloadStatus::Downloading;
        assert!(plan_queue_resumes(&[queue], &items, &active_tasks, 2).is_empty());
    }

    #[test]
    fn explicit_retry_planner_respects_limits_without_auto_retrying() {
        let mut queue = Queue::new("Work").unwrap();
        queue.max_concurrent = Some(1);
        let failed = Uuid::new_v4();
        let other = Uuid::new_v4();
        let items = vec![
            QueueItem::new(failed, queue.id, 0),
            QueueItem::new(other, queue.id, 1),
        ];
        let tasks = vec![
            task(failed, DownloadStatus::Failed),
            task(other, DownloadStatus::Failed),
        ];
        assert_eq!(
            plan_queue_retries_for_queue(&[queue.clone()], &items, &tasks, 2, queue.id,),
            vec![failed]
        );
        assert!(plan_queue_starts(&[queue.clone()], &items, &tasks, 2).is_empty());

        let mut with_active = tasks;
        with_active[1].status = DownloadStatus::Downloading;
        assert!(
            plan_queue_retries_for_queue(&[queue.clone()], &items, &with_active, 2, queue.id,)
                .is_empty()
        );
    }

    #[test]
    fn queue_planner_counts_unqueued_active_work() {
        let queue = Queue::new("Work").unwrap();
        let queued = Uuid::new_v4();
        let unqueued = Uuid::new_v4();
        let items = vec![QueueItem::new(queued, queue.id, 0)];
        let tasks = vec![
            task(queued, DownloadStatus::Queued),
            task(unqueued, DownloadStatus::Downloading),
        ];
        assert!(plan_queue_starts(std::slice::from_ref(&queue), &items, &tasks, 1).is_empty());
        assert_eq!(plan_queue_starts(&[queue], &items, &tasks, 2), vec![queued]);
    }

    #[test]
    fn single_queue_planner_still_accounts_for_other_queues() {
        let first_queue = Queue::new("First").unwrap();
        let second_queue = Queue::new("Second").unwrap();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let items = vec![
            QueueItem::new(first, first_queue.id, 0),
            QueueItem::new(second, second_queue.id, 0),
        ];
        let tasks = vec![
            task(first, DownloadStatus::Queued),
            task(second, DownloadStatus::Queued),
        ];
        assert_eq!(
            plan_queue_starts_for_queue(
                &[first_queue, second_queue],
                &items,
                &tasks,
                1,
                items[1].queue_id,
            ),
            vec![second]
        );
    }

    #[test]
    fn browser_requests_reject_unsafe_filenames_and_tags() {
        let request = BrowserDownloadRequest {
            url: "https://example.com/file.zip".to_owned(),
            filename: Some("../secret".to_owned()),
            queue_id: None,
            category_id: None,
            tags: Vec::new(),
            duplicate_key: None,
        };
        assert!(request.validate().is_err());
    }

    #[test]
    fn notification_categories_can_be_disabled_independently() {
        let preferences = NotificationPreferences {
            download_failed: false,
            ..NotificationPreferences::default()
        };
        assert!(!preferences.allows(NotificationCategory::DownloadFailed));
        assert!(preferences.allows(NotificationCategory::DownloadCompleted));
    }
}
