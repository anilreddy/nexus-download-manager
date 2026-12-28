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
pub mod queue;
pub mod scheduler;
pub mod services;
pub mod transfer;

pub use config::{
    AppConfig, ApplicationConfig, ConfigError, ConfigValidationError, DownloadsConfig, LogLevel,
    LoggingConfig, PerformanceConfig, ThemePreference, UserSettings,
};
pub use engine::{DownloadEngine, EngineError, EngineRegistry, EngineRegistryError};
pub use events::{
    EngineEvent, EngineEventError, EngineEventKind, EventBus, EventBusReceiver,
    bounded_event_channel,
};
pub use models::{
    DownloadProtocol, DownloadStatistics, DownloadStatus, DownloadTask, ResumeMetadata, Segment,
    TaskError, TaskValidationError, Timestamp, calculate_statistics, calculate_statistics_from,
    segment_boundaries,
};
pub use queue::DownloadQueue;
pub use scheduler::{Scheduler, SchedulerError};
pub use transfer::{RetryPolicy, SpeedTracker};
