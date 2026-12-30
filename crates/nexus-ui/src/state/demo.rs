//! Demo records were removed from production snapshots. Keep this module as a
//! compatibility boundary for callers which still request the demo collection.

use nexus_core::DownloadTask;

/// Production builds must never seed the download list with fabricated tasks.
pub fn demo_tasks() -> Vec<DownloadTask> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_demo_collection_is_empty() {
        assert!(demo_tasks().is_empty());
    }
}
