//! Integration tests for the HTTP engine against a local mock server.
//! No external network is used; every URL points at 127.0.0.1.

mod mock_server;

use mock_server::{byte_at, start_server};
use nexus_core::{
    DownloadEngine, DownloadProtocol, DownloadStatus, DownloadTask, DownloadsConfig,
    EngineEventKind, EventBus, bounded_event_channel,
};
use nexus_http::HttpEngine;
use nexus_platform::temp_path_for;
use nexus_storage::{Database, DownloadRepository};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::sleep;
use uuid::Uuid;

fn test_config() -> DownloadsConfig {
    DownloadsConfig {
        max_concurrent_downloads: 3,
        max_segments_per_download: 4,
        min_segment_size_bytes: 1_048_576,
        connect_timeout_secs: 5,
        request_timeout_secs: 30,
        max_redirects: 5,
        max_retries: 3,
        retry_base_delay_ms: 50,
        ..DownloadsConfig::default()
    }
}

async fn engine_with_repo(
    config: DownloadsConfig,
) -> (
    Arc<HttpEngine>,
    Arc<DownloadRepository>,
    tempfile::TempDir,
    EventBus,
) {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::connect(":memory:").await.unwrap();
    let repository = Arc::new(DownloadRepository::new(database));
    let (bus, _receiver) = bounded_event_channel(256);
    let engine = HttpEngine::with_defaults(config, Some(repository.clone()), bus.clone()).unwrap();
    (engine, repository, directory, bus)
}

async fn wait_for(
    engine: &HttpEngine,
    id: Uuid,
    timeout: Duration,
    predicate: impl Fn(DownloadStatus) -> bool,
) -> DownloadStatus {
    let deadline = Instant::now() + timeout;
    loop {
        let task = engine.inspect(id).await.unwrap();
        if predicate(task.status) || Instant::now() > deadline {
            return task.status;
        }
        sleep(Duration::from_millis(50)).await;
    }
}

fn expected_bytes(size: usize) -> Vec<u8> {
    (0..size).map(byte_at).collect()
}

fn read_final(dir: &Path, filename: &str) -> Vec<u8> {
    std::fs::read(dir.join(filename)).unwrap()
}

#[tokio::test]
async fn strict_task_creation_rejects_loopback_before_persistence() {
    let (engine, repository, _dir, _bus) = engine_with_repo(test_config()).await;
    let mut task = DownloadTask::new(
        "local.bin",
        "http://127.0.0.1:9/local.bin",
        DownloadProtocol::Http,
        "/tmp",
    )
    .unwrap();
    task.status = DownloadStatus::Paused;
    task.resume.strict_network = true;

    assert!(engine.create_task(task.clone()).await.is_err());
    assert!(repository.list_tasks().await.unwrap().is_empty());

    task.source_uri = "https://example.com/public.bin".to_owned();
    task.protocol = DownloadProtocol::Https;
    engine.create_task(task.clone()).await.unwrap();
    let stored = repository.get_task(task.id).await.unwrap().unwrap();
    assert!(stored.resume.strict_network);
}

#[tokio::test]
async fn normal_single_stream_download() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo({
        let mut config = test_config();
        config.max_segments_per_download = 1;
        config
    })
    .await;
    let task = engine
        .start_url(&format!("{}/file", server.base_url), dir.path(), None)
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    let task = engine.inspect(task.id).await.unwrap();
    assert_eq!(task.total_size, 256 * 1024);
    assert_eq!(task.downloaded_bytes, 256 * 1024);
    assert_eq!(read_final(dir.path(), "file"), expected_bytes(256 * 1024));
}

#[tokio::test]
async fn segmented_large_download() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(&format!("{}/large", server.base_url), dir.path(), None)
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(20), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    let task = engine.inspect(task.id).await.unwrap();
    assert_eq!(task.total_size, 8 * 1024 * 1024);
    assert!(
        !task.resume.segments.is_empty(),
        "expected segments to be used"
    );
    assert_eq!(
        read_final(dir.path(), "large"),
        expected_bytes(8 * 1024 * 1024)
    );
}

#[tokio::test]
async fn redirect_is_followed() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(
            &format!("{}/redirect", server.base_url),
            dir.path(),
            Some("redirected.bin"),
        )
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(
        read_final(dir.path(), "redirected.bin"),
        expected_bytes(256 * 1024)
    );
}

#[tokio::test]
async fn redirect_loop_fails() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo({
        let mut config = test_config();
        config.max_redirects = 2;
        config
    })
    .await;
    let task = engine
        .start_url(
            &format!("{}/redirect-loop", server.base_url),
            dir.path(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Failed
    );
}

#[tokio::test]
async fn chunked_and_no_length_downloads() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    for (route, name) in [("/chunked", "chunked.bin"), ("/no-length", "nolength.bin")] {
        let task = engine
            .start_url(
                &format!("{server}{route}", server = server.base_url),
                dir.path(),
                Some(name),
            )
            .await
            .unwrap();
        assert_eq!(
            wait_for(&engine, task.id, Duration::from_secs(15), |status| {
                status.is_terminal()
            })
            .await,
            DownloadStatus::Completed,
            "{route} should complete"
        );
        assert_eq!(read_final(dir.path(), name), expected_bytes(128 * 1024));
    }
}

#[tokio::test]
async fn range_rejection_falls_back_to_single_stream() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(&format!("{}/no-range", server.base_url), dir.path(), None)
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(
        read_final(dir.path(), "no-range"),
        expected_bytes(128 * 1024)
    );
}

#[tokio::test]
async fn invalid_content_range_fails() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(&format!("{}/bad-range", server.base_url), dir.path(), None)
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Failed
    );
    let task = engine.inspect(task.id).await.unwrap();
    assert_eq!(task.error.as_ref().unwrap().code, "invalid_content_range");
}

#[tokio::test]
async fn http_errors_fail_without_retry_for_404() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(&format!("{}/error404", server.base_url), dir.path(), None)
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Failed
    );
}

#[tokio::test]
async fn flaky_server_is_retried_then_succeeds() {
    let server = start_server().await;
    {
        let mut guard = server.state.lock().unwrap();
        guard.flaky_failures_left = 2;
    }
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(&format!("{}/flaky", server.base_url), dir.path(), None)
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(read_final(dir.path(), "flaky"), expected_bytes(128 * 1024));
}

#[tokio::test]
async fn disconnect_mid_body_is_recovered_by_resume() {
    let server = start_server().await;
    {
        let mut guard = server.state.lock().unwrap();
        guard.drop_once = true;
    }
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(&format!("{}/drop-once", server.base_url), dir.path(), None)
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(20), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(
        read_final(dir.path(), "drop-once"),
        expected_bytes(128 * 1024)
    );
}

#[tokio::test]
async fn queued_create_waits_for_scheduler_resume() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let source = format!("{}/file", server.base_url);
    let mut task = DownloadTask::new("file", source, DownloadProtocol::Http, dir.path()).unwrap();
    task.status = DownloadStatus::Queued;
    engine.create_task(task.clone()).await.unwrap();
    engine
        .set_task_rate_limit(task.id, 64 * 1_024)
        .await
        .unwrap();
    assert_eq!(engine.task_rate_limit(task.id).await.unwrap(), 64 * 1_024);

    assert_eq!(
        engine.inspect(task.id).await.unwrap().status,
        DownloadStatus::Queued
    );
    sleep(Duration::from_millis(100)).await;
    assert_eq!(
        engine.inspect(task.id).await.unwrap().status,
        DownloadStatus::Queued
    );

    let started = Instant::now();
    engine.resume(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "queue limit was not enforced during the transfer: {:?}",
        started.elapsed()
    );
    assert_eq!(read_final(dir.path(), "file"), expected_bytes(256 * 1024));
}

#[tokio::test]
async fn segmented_per_download_limit_is_shared_across_segments() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo({
        let mut config = test_config();
        config.max_segments_per_download = 4;
        config.min_segment_size_bytes = 32 * 1_024;
        config.per_download_speed_limit_bps = 32 * 1_024;
        config
    })
    .await;
    let mut task = DownloadTask::new(
        "file",
        format!("{}/file", server.base_url),
        DownloadProtocol::Http,
        dir.path(),
    )
    .unwrap();
    task.status = DownloadStatus::Queued;
    engine.create_task(task.clone()).await.unwrap();

    let started = Instant::now();
    engine.resume(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(20), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert!(
        engine.inspect(task.id).await.unwrap().resume.segments.len() > 1,
        "the fixture must exercise the segmented path"
    );
    assert!(
        started.elapsed() >= Duration::from_secs(5),
        "per-download limit was multiplied across segments: {:?}",
        started.elapsed()
    );
    assert_eq!(read_final(dir.path(), "file"), expected_bytes(256 * 1024));
}

#[tokio::test]
async fn pause_interrupts_a_tiny_queue_rate_wait_without_losing_bytes() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo({
        let mut config = test_config();
        config.max_segments_per_download = 1;
        config
    })
    .await;
    let mut task = DownloadTask::new(
        "slow",
        format!("{}/slow", server.base_url),
        DownloadProtocol::Http,
        dir.path(),
    )
    .unwrap();
    task.status = DownloadStatus::Queued;
    engine.create_task(task.clone()).await.unwrap();
    engine.resume(task.id).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while engine.inspect(task.id).await.unwrap().downloaded_bytes == 0 {
        assert!(
            Instant::now() < deadline,
            "download made no initial progress"
        );
        sleep(Duration::from_millis(25)).await;
    }
    // Start with real on-disk progress, then throttle the next chunk to one
    // byte per second. Pausing must interrupt that wait without losing bytes.
    engine.set_task_rate_limit(task.id, 1).await.unwrap();
    sleep(Duration::from_millis(100)).await;

    engine.pause(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(3), |status| {
            status == DownloadStatus::Paused
        })
        .await,
        DownloadStatus::Paused,
        "pause remained stuck behind the tiny-rate limiter"
    );
    assert!(engine.inspect(task.id).await.unwrap().downloaded_bytes > 0);

    engine.set_task_rate_limit(task.id, 0).await.unwrap();
    engine.resume(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(read_final(dir.path(), "slow"), expected_bytes(512 * 1024));
}

#[tokio::test]
async fn pause_and_resume_single_stream() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo({
        let mut config = test_config();
        config.max_segments_per_download = 1;
        config
    })
    .await;
    let task = engine
        .start_url(&format!("{}/slow", server.base_url), dir.path(), None)
        .await
        .unwrap();
    sleep(Duration::from_millis(300)).await;
    engine.pause(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(10), |status| {
            status == DownloadStatus::Paused
        })
        .await,
        DownloadStatus::Paused
    );
    let paused = engine.inspect(task.id).await.unwrap();
    assert!(paused.downloaded_bytes > 0 && paused.downloaded_bytes < 512 * 1024);
    engine.resume(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(read_final(dir.path(), "slow"), expected_bytes(512 * 1024));
}

#[tokio::test]
async fn active_resume_is_idempotent_without_rewriting_checkpoint() {
    let server = start_server().await;
    server.state.lock().unwrap().stall_once = true;
    let (engine, repository, dir, _bus) = engine_with_repo({
        let mut config = test_config();
        config.max_segments_per_download = 1;
        config
    })
    .await;
    let task = engine
        .start_url(&format!("{}/stall", server.base_url), dir.path(), None)
        .await
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let current = engine.inspect(task.id).await.unwrap();
        if current.downloaded_bytes >= 64 * 1024 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "stalled response made no progress"
        );
        sleep(Duration::from_millis(25)).await;
    }
    let before = engine.inspect(task.id).await.unwrap();
    let persisted_before = repository.get_task(task.id).await.unwrap().unwrap();
    assert!(
        persisted_before.downloaded_bytes < before.downloaded_bytes,
        "the fixture must expose an in-memory checkpoint not yet persisted"
    );

    sleep(Duration::from_millis(25)).await;
    engine.resume(task.id).await.unwrap();

    let after = engine.inspect(task.id).await.unwrap();
    let persisted_after = repository.get_task(task.id).await.unwrap().unwrap();
    assert_eq!(after.updated_at, before.updated_at);
    assert_eq!(persisted_after.updated_at, persisted_before.updated_at);
    assert_eq!(
        persisted_after.downloaded_bytes, persisted_before.downloaded_bytes,
        "an active resume must not overwrite newer progress with a stale snapshot"
    );

    engine.pause(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(10), |status| {
            status == DownloadStatus::Paused
        })
        .await,
        DownloadStatus::Paused
    );
}

#[tokio::test]
async fn etag_change_on_resume_restarts_the_download() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(&format!("{}/large-slow", server.base_url), dir.path(), None)
        .await
        .unwrap();
    sleep(Duration::from_millis(400)).await;
    engine.pause(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(10), |status| {
            status == DownloadStatus::Paused
        })
        .await,
        DownloadStatus::Paused
    );
    // Change the remote resource identity while paused.
    let client = reqwest::Client::new();
    client
        .get(format!("{}/__control?etag=v2", server.base_url))
        .send()
        .await
        .unwrap();
    engine.resume(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(20), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(
        read_final(dir.path(), "large-slow"),
        expected_bytes(8 * 1024 * 1024)
    );
}

#[tokio::test]
async fn cancel_removes_the_temp_file() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(&format!("{}/slow", server.base_url), dir.path(), None)
        .await
        .unwrap();
    sleep(Duration::from_millis(200)).await;
    engine.cancel(task.id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(10), |status| {
            status == DownloadStatus::Cancelled
        })
        .await,
        DownloadStatus::Cancelled
    );
    assert!(!dir.path().join("slow").exists());
    let temp_files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(
        temp_files.is_empty(),
        "temp file should be removed on cancel"
    );
}

#[tokio::test]
async fn concurrent_downloads_complete() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let mut ids = Vec::new();
    for name in ["one.bin", "two.bin", "three.bin"] {
        let task = engine
            .start_url(&format!("{}/file", server.base_url), dir.path(), Some(name))
            .await
            .unwrap();
        ids.push(task.id);
    }
    for id in ids {
        assert_eq!(
            wait_for(&engine, id, Duration::from_secs(15), |status| {
                status.is_terminal()
            })
            .await,
            DownloadStatus::Completed
        );
    }
}

#[tokio::test]
async fn recovery_discards_an_oversized_partial_file() {
    let (engine, repository, directory, _bus) = engine_with_repo(test_config()).await;
    let mut task = DownloadTask::new(
        "stale.bin",
        "http://example.com/stale.bin",
        DownloadProtocol::Http,
        directory.path(),
    )
    .unwrap();
    task.total_size = 100;
    task.downloaded_bytes = 50;
    task.status = DownloadStatus::Downloading;
    repository.insert_task(&task).await.unwrap();
    let temp = temp_path_for(directory.path(), "stale.bin", &task.id.to_string());
    tokio::fs::write(&temp, vec![0_u8; 101]).await.unwrap();

    let recovered = engine.recover(vec![task]).await.unwrap();
    assert_eq!(recovered[0].status, DownloadStatus::Paused);
    assert_eq!(recovered[0].downloaded_bytes, 0);
    assert!(recovered[0].resume.segments.is_empty());
    assert!(!temp.exists());
    let saved = repository.get_task(recovered[0].id).await.unwrap().unwrap();
    assert_eq!(saved.downloaded_bytes, 0);
    assert_eq!(saved.status, DownloadStatus::Paused);
}

#[tokio::test]
async fn legacy_segmented_partial_file_resumes_through_adaptive_engine() {
    use nexus_core::{ResumeMetadata, segment_boundaries};

    let server = start_server().await;
    let (engine, repository, directory, _bus) = engine_with_repo(test_config()).await;
    let total = 8 * 1024 * 1024_usize;
    let expected = expected_bytes(total);
    let task_id = Uuid::new_v4();
    let temp = temp_path_for(directory.path(), "large.bin", &task_id.to_string());
    let mut segments = segment_boundaries(total as u64, 4, 1_048_576);
    assert_eq!(segments.len(), 4);
    let saved_prefix = 1024 * 1024_u64;
    segments[0].downloaded_bytes = saved_prefix;
    let mut partial = vec![0_u8; total];
    partial[..saved_prefix as usize].copy_from_slice(&expected[..saved_prefix as usize]);
    tokio::fs::write(&temp, partial).await.unwrap();

    let mut task = DownloadTask::new_with_id(
        task_id,
        "large.bin",
        format!("{}/large", server.base_url),
        DownloadProtocol::Http,
        directory.path(),
    )
    .unwrap();
    task.total_size = total as u64;
    task.downloaded_bytes = saved_prefix;
    task.status = DownloadStatus::Paused;
    task.resume = ResumeMetadata {
        etag: Some("\"large-v1\"".to_owned()),
        last_modified: Some("Wed, 01 Jan 2025 00:00:00 GMT".to_owned()),
        accept_ranges: true,
        temp_path: Some(temp.to_string_lossy().into_owned()),
        segments,
        ..ResumeMetadata::default()
    };
    repository.insert_task(&task).await.unwrap();

    let recovered = engine.recover(vec![task]).await.unwrap();
    assert_eq!(recovered[0].downloaded_bytes, saved_prefix);
    assert_eq!(recovered[0].resume.segments.len(), 4);
    engine.resume(task_id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task_id, Duration::from_secs(20), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(read_final(directory.path(), "large.bin"), expected);
    assert!(!temp.exists());
}

#[tokio::test]
async fn complete_paused_file_is_finalized_without_another_request() {
    let server = start_server().await;
    server.state.lock().unwrap().drop_once = true;
    let (engine, repository, directory, _bus) = engine_with_repo({
        let mut config = test_config();
        config.max_segments_per_download = 1;
        config
    })
    .await;
    let total = 128 * 1024_u64;
    let task_id = Uuid::new_v4();
    let final_path = directory.path().join("drop-once");
    tokio::fs::write(&final_path, expected_bytes(total as usize))
        .await
        .unwrap();
    let mut task = DownloadTask::new_with_id(
        task_id,
        "drop-once",
        format!("{}/drop-once", server.base_url),
        DownloadProtocol::Http,
        directory.path(),
    )
    .unwrap();
    task.total_size = total;
    task.downloaded_bytes = total;
    task.status = DownloadStatus::Paused;
    task.resume.final_path = Some(final_path.to_string_lossy().into_owned());
    task.resume.etag = Some("\"v1\"".to_owned());
    task.resume.last_modified = Some("Wed, 01 Jan 2025 00:00:00 GMT".to_owned());
    task.resume.accept_ranges = true;
    repository.insert_task(&task).await.unwrap();

    let recovered = engine.recover(vec![task]).await.unwrap();
    assert_eq!(recovered[0].downloaded_bytes, total);
    engine.resume(task_id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task_id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert!(
        server.state.lock().unwrap().drop_once,
        "a complete paused file must not trigger a GET request"
    );
    assert_eq!(
        read_final(directory.path(), "drop-once"),
        expected_bytes(total as usize)
    );
}

#[tokio::test]
async fn shutdown_checkpoints_active_partial_file_for_restart() {
    let server = start_server().await;
    server.state.lock().unwrap().stall_once = true;
    let directory = tempfile::tempdir().unwrap();
    let db_path = directory.path().join("nexus.db");
    let mut config = test_config();
    config.max_segments_per_download = 1;
    let (task_id, final_path, partial_len) = {
        let database = Database::connect(&db_path).await.unwrap();
        let repository = Arc::new(DownloadRepository::new(database));
        let (bus, _receiver) = bounded_event_channel(256);
        let engine =
            HttpEngine::with_defaults(config.clone(), Some(repository.clone()), bus).unwrap();
        let task = engine
            .start_url(
                &format!("{}/stall", server.base_url),
                directory.path(),
                Some("stall.bin"),
            )
            .await
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let final_path = loop {
            let inspected = engine.inspect(task.id).await.unwrap();
            if let Some(path) = inspected.resume.temp_path.clone() {
                let path = PathBuf::from(path);
                let len = tokio::fs::metadata(&path)
                    .await
                    .map(|metadata| metadata.len())
                    .unwrap_or(0);
                if len > 0 {
                    break path;
                }
            }
            assert!(Instant::now() < deadline, "partial file was not created");
            sleep(Duration::from_millis(50)).await;
        };
        let partial_len = tokio::fs::metadata(&final_path).await.unwrap().len();
        // Do not pause explicitly: shutdown must checkpoint the stalled
        // direct-to-disk response and leave a resumable final-path file.
        engine.shutdown().await.unwrap();
        let saved = repository.get_task(task.id).await.unwrap().unwrap();
        assert_eq!(saved.status, DownloadStatus::Paused);
        assert_eq!(saved.downloaded_bytes, partial_len);
        assert!(partial_len < 512 * 1024);
        (task.id, final_path, partial_len)
    };

    let database = Database::connect(&db_path).await.unwrap();
    let repository = Arc::new(DownloadRepository::new(database));
    let incomplete = repository.incomplete_tasks().await.unwrap();
    assert_eq!(incomplete.len(), 1);
    let (bus, _receiver) = bounded_event_channel(256);
    let engine = HttpEngine::with_defaults(config, Some(repository.clone()), bus).unwrap();
    let recovered = engine.recover(incomplete).await.unwrap();
    assert_eq!(recovered[0].status, DownloadStatus::Paused);
    assert_eq!(recovered[0].downloaded_bytes, partial_len);
    assert_eq!(
        tokio::fs::metadata(&final_path).await.unwrap().len(),
        partial_len
    );
    engine.resume(task_id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task_id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(
        read_final(directory.path(), "stall.bin"),
        expected_bytes(512 * 1024)
    );
}

#[tokio::test]
async fn recovery_after_restart_resumes_a_paused_download() {
    let server = start_server().await;
    let directory = tempfile::tempdir().unwrap();
    let db_path = directory.path().join("nexus.db");
    let config = test_config();
    let task_id;
    {
        let database = Database::connect(&db_path).await.unwrap();
        let repository = Arc::new(DownloadRepository::new(database));
        let (bus, _receiver) = bounded_event_channel(256);
        let engine =
            HttpEngine::with_defaults(config.clone(), Some(repository.clone()), bus).unwrap();
        let task = engine
            .start_url(&format!("{}/slow", server.base_url), directory.path(), None)
            .await
            .unwrap();
        task_id = task.id;
        sleep(Duration::from_millis(300)).await;
        engine.pause(task_id).await.unwrap();
        assert_eq!(
            wait_for(&engine, task_id, Duration::from_secs(10), |status| {
                status == DownloadStatus::Paused
            })
            .await,
            DownloadStatus::Paused
        );
        // Confirm the paused state reached the database before simulating
        // the restart, so the test does not race the final persist.
        let db_task = repository.get_task(task_id).await.unwrap().unwrap();
        assert!(db_task.downloaded_bytes > 0);
        engine.shutdown().await.unwrap();
    }
    // Simulate a restart: new engine, same database and directory.
    let database = Database::connect(&db_path).await.unwrap();
    let repository = Arc::new(DownloadRepository::new(database));
    let incomplete = repository.incomplete_tasks().await.unwrap();
    assert_eq!(incomplete.len(), 1);
    let (bus, _receiver) = bounded_event_channel(256);
    let engine = HttpEngine::with_defaults(config, Some(repository.clone()), bus).unwrap();
    let recovered = engine.recover(incomplete).await.unwrap();
    assert_eq!(recovered[0].status, DownloadStatus::Paused);
    assert!(recovered[0].downloaded_bytes > 0);
    engine.resume(task_id).await.unwrap();
    assert_eq!(
        wait_for(&engine, task_id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    assert_eq!(
        read_final(directory.path(), "slow"),
        expected_bytes(512 * 1024)
    );
}

#[tokio::test]
async fn content_disposition_unicode_filename() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let task = engine
        .start_url(
            &format!("{}/file-disposition", server.base_url),
            dir.path(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Completed
    );
    let task = engine.inspect(task.id).await.unwrap();
    assert_eq!(task.filename, "café.pdf");
    assert_eq!(
        read_final(dir.path(), "café.pdf"),
        expected_bytes(128 * 1024)
    );
}

#[tokio::test]
async fn progress_events_report_speed() {
    let server = start_server().await;
    let (_engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    let (bus, mut receiver) = bounded_event_channel(256);
    // Rebuild the engine with a bus we can observe.
    let database = Database::connect(":memory:").await.unwrap();
    let repository = Arc::new(DownloadRepository::new(database));
    let engine = HttpEngine::with_defaults(test_config(), Some(repository), bus).unwrap();
    let task = engine
        .start_url(&format!("{}/large", server.base_url), dir.path(), None)
        .await
        .unwrap();
    let mut saw_progress = false;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Ok(Some(event)) =
            tokio::time::timeout(Duration::from_millis(200), receiver.recv()).await
            && event.task_id == task.id
            && matches!(event.kind, EngineEventKind::Progress { .. })
        {
            saw_progress = true;
            break;
        }
        if engine.inspect(task.id).await.unwrap().status.is_terminal() {
            break;
        }
    }
    assert!(saw_progress, "expected at least one progress event");
    let _ = engine;
}

#[tokio::test]
async fn disk_write_failure_fails_the_download() {
    let server = start_server().await;
    let (engine, _repo, dir, _bus) = engine_with_repo(test_config()).await;
    // Destination is an existing file, not a directory: temp-file creation fails.
    let file_path = dir.path().join("not-a-directory");
    std::fs::write(&file_path, b"x").unwrap();
    let task = engine
        .start_url(&format!("{}/file", server.base_url), &file_path, None)
        .await
        .unwrap();
    assert_eq!(
        wait_for(&engine, task.id, Duration::from_secs(15), |status| {
            status.is_terminal()
        })
        .await,
        DownloadStatus::Failed
    );
}
