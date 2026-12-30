//! Platform-independent domain and application contracts for NEXUS.
//!
//! This crate deliberately has no GPUI dependency. UI crates adapt these
//! types; storage and future download engines depend on them in the opposite
//! direction.

#![forbid(unsafe_code)]

pub mod config;
pub mod engine;
pub mod events;
pub mod models;
pub mod network;
pub mod phase4;
pub mod phase4_schedule;
pub mod phase5;
pub mod phase6;
pub mod provider;
pub mod queue;
pub mod scheduler;
pub mod services;
pub mod transfer;

pub use config::{
    AppConfig, ApplicationConfig, ConfigError, ConfigValidationError, DownloadsConfig, LogLevel,
    LoggingConfig, PerformanceConfig, RemoteManagementSettings, ThemePreference, TorrentConfig,
    UpdateChannel, UserSettings,
};
pub use engine::{DownloadEngine, EngineError, EngineRegistry, EngineRegistryError};
pub use events::{
    EngineEvent, EngineEventError, EngineEventKind, EventBus, EventBusReceiver,
    bounded_event_channel,
};
pub use models::{
    DownloadProtocol, DownloadStatistics, DownloadStatus, DownloadTask, FilePriority, InfoHash,
    InfoHashError, PeerStats, PieceHash, ResumeMetadata, SeedingStats, Segment, TaskError,
    TaskValidationError, Timestamp, TorrentEvent, TorrentEventKind, TorrentFile, TorrentMetadata,
    TorrentMetadataError, TorrentStatistics, TorrentStatus, TorrentStatusTransitionError,
    TorrentVersion, TrackerInfo, TrackerState, TrackerStatus, calculate_statistics,
    calculate_statistics_from, segment_boundaries,
};
pub use network::{is_local_hostname, is_public_address, is_public_http_url};
pub use phase4::{
    Allocation, AllocationRequest, BandwidthProfile, BrowserDownloadRequest, Category,
    IntegrityAlgorithm, IntegrityState, IntegrityStatus, NotificationCategory,
    NotificationPreferences, Phase4Error, Phase4Settings, Priority, Queue, QueueItem, QueueState,
    QuietHours, Recurrence, Schedule, ScheduleAction, ScheduleTarget, TaskOrganisation, Weekday,
    allocate_bandwidth, assign_category, duplicate_key, plan_queue_resumes,
    plan_queue_resumes_for_queue, plan_queue_retries_for_queue, plan_queue_starts,
    plan_queue_starts_for_queue,
};
pub use phase4_schedule::{
    ScheduledOccurrence, due_occurrence, is_quiet, next_occurrence_after, upcoming_occurrences,
};
pub use phase5::{
    UpdateAssetInfo, UpdateOfferInfo, UpdateStatus, UpdateStatusKind, current_platform,
};
pub use phase6::{
    EXTENSION_MANIFEST_VERSION, ExtensionCapability, ExtensionManifest, ExtensionNetworkAccess,
    ExtensionTrustBoundary, MAX_REMOTE_BACKUP_BYTES, MAX_REMOTE_BACKUP_DOWNLOADS, MAX_REMOTE_RULES,
    MAX_RULE_ACTIONS, Phase6Error, REMOTE_BACKUP_VERSION, RemoteBackup, RemoteBackupDownload,
    RemoteBackupPreview, RemoteRule, RemoteRuleAction, RemoteRuleAuditEntry, RemoteRuleEvaluation,
    RemoteRuleMatcher, RemoteRuleNotification, builtin_extension_manifests, evaluate_remote_rules,
};
pub use provider::{
    CoexistingDownloadEngine, EngineProviderState, ProviderCommandOutcome, ProviderError,
    ProviderShutdownReport, ProviderTaskSnapshot, ProviderTaskStatistics,
    RustEngineProviderAdapter,
};
pub use queue::DownloadQueue;
pub use scheduler::{Scheduler, SchedulerError};
pub use transfer::{RetryPolicy, SpeedTracker};
