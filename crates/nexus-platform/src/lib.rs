//! Operating-system functionality behind small, testable interfaces.

#![forbid(unsafe_code)]

mod filesystem;
mod notifications;
mod paths;

pub use filesystem::{FileSystem, LocalFileSystem, PlatformError};
pub use notifications::{NotificationSink, TracingNotificationSink};
pub use paths::LocalApplicationPaths;
