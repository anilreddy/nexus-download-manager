//! Operating-system functionality behind small, testable interfaces.

#![forbid(unsafe_code)]

mod filesystem;
mod notifications;
mod paths;
mod safe_paths;

pub use filesystem::{FileSystem, LocalFileSystem, PlatformError};
pub use notifications::{NativeNotificationSink, NotificationSink, TracingNotificationSink};
pub use paths::LocalApplicationPaths;
pub use safe_paths::{
    atomic_finalize, atomic_replace, resolve_destination_within, safe_join, sanitize_filename,
    temp_path_for,
    unique_final_path, validate_destination,
};
