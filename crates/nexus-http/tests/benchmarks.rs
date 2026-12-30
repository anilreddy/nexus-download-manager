//! Repeatable throughput benchmarks against the local mock server.
//! These measure real transfers on localhost (loopback, no external
//! network) and print the results; they assert only sanity bounds so a
//! slow CI runner does not fail on an absolute number. Recorded numbers
//! for this machine are in `docs/performance.md`.

mod mock_server;

use mock_server::start_server;
use nexus_core::{DownloadEngine, DownloadStatus, DownloadsConfig, bounded_event_channel};
use nexus_http::HttpEngine;
use nexus_storage::{Database, DownloadRepository};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::sleep;

async fn run_once(config: DownloadsConfig, url: &str, dir: &tempfile::TempDir) -> (Duration, u64) {
    let database = Database::connect(":memory:").await.unwrap();
    let repository = Arc::new(DownloadRepository::new(database));
    let (bus, _receiver) = bounded_event_channel(256);
    let engine = HttpEngine::with_defaults(config, Some(repository), bus).unwrap();
    let started = Instant::now();
    let task = engine.start_url(url, dir.path(), None).await.unwrap();
    loop {
        let task = engine.inspect(task.id).await.unwrap();
        if task.status.is_terminal() {
            assert_eq!(
                task.status,
                DownloadStatus::Completed,
                "download ended {:?} ({} bytes of {}): {:?}",
                task.status,
                task.downloaded_bytes,
                task.total_size,
                task.error
            );
            let elapsed = started.elapsed();
            let size = task.total_size;
            return (elapsed, size);
        }
        if started.elapsed() > Duration::from_secs(60) {
            panic!("benchmark download did not finish");
        }
        sleep(Duration::from_millis(25)).await;
    }
}

fn mib_per_second(bytes: u64, elapsed: Duration) -> f64 {
    bytes as f64 / 1_048_576.0 / elapsed.as_secs_f64()
}

#[tokio::test]
async fn benchmark_single_stream_and_segmented_throughput() {
    let server = start_server().await;
    let dir = tempfile::tempdir().unwrap();
    let single_config = DownloadsConfig {
        max_segments_per_download: 1,
        ..DownloadsConfig::default()
    };
    let (elapsed, size) =
        run_once(single_config, &format!("{}/large", server.base_url), &dir).await;
    let single_mib = mib_per_second(size, elapsed);
    eprintln!("single-stream: {size} bytes in {elapsed:?} ({single_mib:.1} MiB/s)");

    let segmented_config = DownloadsConfig {
        max_segments_per_download: 4,
        ..DownloadsConfig::default()
    };
    let (elapsed, size) = run_once(
        segmented_config,
        &format!("{}/large", server.base_url),
        &dir,
    )
    .await;
    let segmented_mib = mib_per_second(size, elapsed);
    eprintln!("segmented (4): {size} bytes in {elapsed:?} ({segmented_mib:.1} MiB/s)");

    // Sanity bounds on loopback: both modes must clear 1 MiB/s locally.
    assert!(
        single_mib > 1.0,
        "single-stream throughput too low: {single_mib}"
    );
    assert!(
        segmented_mib > 1.0,
        "segmented throughput too low: {segmented_mib}"
    );
}

#[tokio::test]
async fn benchmark_pause_resume_overhead_and_startup_recovery() {
    let server = start_server().await;
    let dir = tempfile::tempdir().unwrap();
    let database = Database::connect(":memory:").await.unwrap();
    let repository = Arc::new(DownloadRepository::new(database));
    let (bus, _receiver) = bounded_event_channel(256);
    let engine = HttpEngine::with_defaults(
        DownloadsConfig {
            max_segments_per_download: 4,
            ..DownloadsConfig::default()
        },
        Some(repository.clone()),
        bus,
    )
    .unwrap();
    let task = engine
        .start_url(&format!("{}/large-slow", server.base_url), dir.path(), None)
        .await
        .unwrap();
    let active_deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let current = engine.inspect(task.id).await.unwrap();
        if !current.resume.segments.is_empty() && current.downloaded_bytes > 0 {
            break;
        }
        assert!(
            Instant::now() < active_deadline,
            "adaptive benchmark made no segmented progress"
        );
        sleep(Duration::from_millis(25)).await;
    }
    let pause_started = Instant::now();
    engine.pause(task.id).await.unwrap();
    loop {
        let task = engine.inspect(task.id).await.unwrap();
        if task.status == DownloadStatus::Paused {
            break;
        }
        assert!(pause_started.elapsed() < Duration::from_secs(10));
        sleep(Duration::from_millis(25)).await;
    }
    let paused = engine.inspect(task.id).await.unwrap();
    assert!(
        !paused.resume.segments.is_empty(),
        "pause benchmark must exercise the adaptive segmented path"
    );
    eprintln!("pause overhead: {:?}", pause_started.elapsed());

    let recovery_started = Instant::now();
    let incomplete = repository.incomplete_tasks().await.unwrap();
    let recovered = engine.recover(incomplete).await.unwrap();
    eprintln!(
        "startup recovery for {} task(s): {:?}",
        recovered.len(),
        recovery_started.elapsed()
    );
    assert!(recovery_started.elapsed() < Duration::from_secs(2));
    assert_eq!(recovered.len(), 1);
}
