use nexus_core::{DownloadProtocol, DownloadStatus, DownloadTask, Timestamp};

fn sample(
    filename: &str,
    source: &str,
    protocol: DownloadProtocol,
    total_size: u64,
    downloaded_bytes: u64,
    status: DownloadStatus,
    age_ms: i64,
) -> DownloadTask {
    let mut task = DownloadTask::new(
        filename,
        source,
        protocol,
        std::env::temp_dir().join("nexus-demo"),
    )
    .expect("built-in demo metadata is valid");
    task.total_size = total_size;
    task.downloaded_bytes = downloaded_bytes;
    task.status = status;
    let now = Timestamp::now().as_unix_millis();
    task.created_at = Timestamp::from_unix_millis(now.saturating_sub(age_ms));
    task.updated_at = task.created_at;
    task
}

/// Representative records for the Phase 1 dashboard. These values never cause
/// network activity and are visually labelled as demo data in every list.
pub fn demo_tasks() -> Vec<DownloadTask> {
    vec![
        sample(
            "Nexus wallpapers.zip",
            "https://example.com/nexus-wallpapers.zip",
            DownloadProtocol::Https,
            48 * 1024 * 1024,
            31 * 1024 * 1024,
            DownloadStatus::Downloading,
            2 * 60 * 1000,
        ),
        sample(
            "Ubuntu 26.04 ISO",
            "https://example.com/ubuntu-26.04.iso",
            DownloadProtocol::Https,
            6 * 1024 * 1024 * 1024,
            6 * 1024 * 1024 * 1024,
            DownloadStatus::Completed,
            3 * 60 * 60 * 1000,
        ),
        sample(
            "Documentation bundle",
            "magnet:?xt=urn:btih:nexus-demo-documentation",
            DownloadProtocol::BitTorrent,
            1_200 * 1024 * 1024,
            450 * 1024 * 1024,
            DownloadStatus::Paused,
            26 * 60 * 60 * 1000,
        ),
        sample(
            "Design assets.fig",
            "https://example.com/design-assets.fig",
            DownloadProtocol::Https,
            24 * 1024 * 1024,
            0,
            DownloadStatus::Queued,
            4 * 60 * 1000,
        ),
        sample(
            "Legacy archive.zip",
            "http://example.com/legacy-archive.zip",
            DownloadProtocol::Http,
            128 * 1024 * 1024,
            128 * 1024 * 1024,
            DownloadStatus::Completed,
            7 * 24 * 60 * 60 * 1000,
        ),
        sample(
            "Linux kernel source",
            "magnet:?xt=urn:btih:nexus-demo-kernel",
            DownloadProtocol::BitTorrent,
            0,
            0,
            DownloadStatus::Pending,
            9 * 24 * 60 * 60 * 1000,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_records_have_valid_protocols_and_integer_progress() {
        let tasks = demo_tasks();
        assert_eq!(tasks.len(), 6);
        assert!(tasks.iter().all(|task| task.progress_percent() <= 100));
        assert!(
            tasks
                .iter()
                .any(|task| task.protocol == DownloadProtocol::BitTorrent)
        );
    }
}
