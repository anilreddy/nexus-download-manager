mod protocol;
mod resume;
mod status;
mod task;
mod timestamp;
mod torrent;

pub use protocol::{DownloadProtocol, ProtocolParseError};
pub use resume::{ResumeMetadata, Segment, segment_boundaries};
pub use status::{DownloadStatus, StatusTransitionError};
pub use task::{
    DownloadStatistics, DownloadTask, TaskError, TaskValidationError, calculate_statistics,
    calculate_statistics_from,
};
pub use timestamp::Timestamp;
pub use torrent::{
    FilePriority, InfoHash, InfoHashError, PeerStats, PieceHash, SeedingStats, TorrentEvent,
    TorrentEventKind, TorrentFile, TorrentMetadata, TorrentMetadataError, TorrentStatistics,
    TorrentStatus, TorrentStatusTransitionError, TorrentVersion, TrackerInfo, TrackerState,
    TrackerStatus,
};
