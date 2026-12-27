use crate::models::{DownloadStatistics, DownloadTask, calculate_statistics};

/// Pure statistics projection used by both the UI and future engine adapters.
#[derive(Clone, Copy, Debug, Default)]
pub struct StatisticsService;

impl StatisticsService {
    pub fn snapshot(tasks: &[DownloadTask]) -> DownloadStatistics {
        calculate_statistics(tasks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_snapshot_is_zeroed() {
        assert_eq!(
            StatisticsService::snapshot(&[]),
            DownloadStatistics::default()
        );
    }
}
