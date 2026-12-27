mod protocol;
mod status;
mod task;
mod timestamp;

pub use protocol::{DownloadProtocol, ProtocolParseError};
pub use status::{DownloadStatus, StatusTransitionError};
pub use task::{
    DownloadStatistics, DownloadTask, TaskError, TaskValidationError, calculate_statistics,
    calculate_statistics_from,
};
pub use timestamp::Timestamp;
