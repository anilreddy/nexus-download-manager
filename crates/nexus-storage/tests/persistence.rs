use nexus_core::{DownloadProtocol, DownloadStatus, DownloadTask, TaskError, UserSettings};
use nexus_storage::{Database, DownloadRepository, SettingsRepository};

fn task() -> DownloadTask {
    DownloadTask::new(
        "example.iso",
        "https://example.com/example.iso",
        DownloadProtocol::Https,
        "/tmp",
    )
    .unwrap()
}

#[tokio::test]
async fn initializes_and_applies_migrations_idempotently() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nexus.db");
    let database = Database::connect(&path).await.unwrap();
    let journal_mode = sqlx::query_scalar::<_, String>("PRAGMA journal_mode")
        .fetch_one(database.pool())
        .await
        .unwrap();
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
    database.close().await;

    // Reopening runs the migrator again without duplicating schema objects.
    let database = Database::connect(&path).await.unwrap();
    database.close().await;
}

#[tokio::test]
async fn settings_survive_reopening_the_database() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nexus.db");
    let database = Database::connect(&path).await.unwrap();
    let settings = SettingsRepository::new(database.clone());
    let expected = UserSettings {
        theme: nexus_core::ThemePreference::Dark,
        ui_update_interval_ms: 100,
        ..UserSettings::default()
    };
    settings.save_settings(&expected).await.unwrap();
    assert_eq!(settings.get_settings().await.unwrap(), Some(expected));
    database.close().await;

    let database = Database::connect(&path).await.unwrap();
    let settings = SettingsRepository::new(database.clone());
    assert_eq!(
        settings.get_settings().await.unwrap().unwrap().theme,
        nexus_core::ThemePreference::Dark
    );
    database.close().await;
}

#[tokio::test]
async fn task_metadata_round_trips_and_status_is_validated() {
    let database = Database::connect(":memory:").await.unwrap();
    let repository = DownloadRepository::new(database.clone());
    let mut task = task();
    task.set_progress(25, 100).unwrap();
    repository.insert_task(&task).await.unwrap();

    let stored = repository.get_task(task.id).await.unwrap().unwrap();
    assert_eq!(stored.filename, "example.iso");
    assert_eq!(stored.downloaded_bytes, 25);
    assert_eq!(stored.progress_percent(), 25);

    assert!(
        repository
            .update_status(task.id, DownloadStatus::Queued)
            .await
            .unwrap()
    );
    let stored = repository.get_task(task.id).await.unwrap().unwrap();
    assert_eq!(stored.status, DownloadStatus::Queued);

    // Pending -> Completed is not a valid lifecycle transition.
    assert!(
        repository
            .update_status(task.id, DownloadStatus::Completed)
            .await
            .is_err()
    );

    let mut failed = stored;
    failed.fail(TaskError::new("test_error", "test failure"));
    repository.update_task(&failed).await.unwrap();
    assert_eq!(
        repository.get_task(task.id).await.unwrap().unwrap().error,
        Some(TaskError::new("test_error", "test failure"))
    );
    database.close().await;
}

#[tokio::test]
async fn strict_network_defaults_for_legacy_rows_and_survives_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nexus.db");
    let database = Database::connect(&path).await.unwrap();
    let repository = DownloadRepository::new(database.clone());
    let mut strict = task();
    strict.resume.strict_network = true;
    repository.insert_task(&strict).await.unwrap();

    // Omit the new column to exercise SQLite's legacy-row default. All other
    // required fields are those from the original download_tasks schema.
    let legacy_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO download_tasks (id, filename, source_uri, protocol, destination, total_size, downloaded_bytes, status, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(legacy_id.to_string())
    .bind("legacy.iso")
    .bind("https://example.com/legacy.iso")
    .bind("https")
    .bind("/tmp")
    .bind(0_i64)
    .bind(0_i64)
    .bind("pending")
    .bind(0_i64)
    .bind(0_i64)
    .execute(database.pool())
    .await
    .unwrap();
    database.close().await;

    let database = Database::connect(&path).await.unwrap();
    let repository = DownloadRepository::new(database.clone());
    let stored_strict = repository.get_task(strict.id).await.unwrap().unwrap();
    assert!(stored_strict.resume.strict_network);
    let stored_legacy = repository
        .get_task(legacy_id)
        .await
        .unwrap()
        .unwrap();
    assert!(!stored_legacy.resume.strict_network);
    database.close().await;
}

#[tokio::test]
async fn adaptive_resume_metadata_round_trips() {
    use nexus_core::{ResumeMetadata, Segment};

    let database = Database::connect(":memory:").await.unwrap();
    let repository = DownloadRepository::new(database.clone());
    let mut task = task();
    task.total_size = 1_000;
    task.downloaded_bytes = 250;
    task.resume = ResumeMetadata {
        strict_network: true,
        final_url: Some("https://cdn.example.com/example.iso?signature=abc".to_owned()),
        final_path: Some("/tmp/example.iso".to_owned()),
        expected_sha256: Some("ab".repeat(32)),
        server_connection_limit: Some(3),
        segments: vec![Segment {
            index: 7,
            start: 0,
            end: 999,
            downloaded_bytes: 250,
            retry_count: 2,
            ..Segment::default()
        }],
        ..ResumeMetadata::default()
    };
    repository.insert_task(&task).await.unwrap();
    repository.save_resume_metadata(&task).await.unwrap();

    let stored = repository
        .get_task_with_segments(task.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.resume.final_url.as_deref(),
        Some("https://cdn.example.com/example.iso")
    );
    assert!(
        !stored
            .resume
            .final_url
            .as_deref()
            .unwrap()
            .contains("signature")
    );
    assert_eq!(stored.resume.final_path, task.resume.final_path);
    assert_eq!(stored.resume.expected_sha256, task.resume.expected_sha256);
    assert_eq!(stored.resume.server_connection_limit, Some(3));
    assert!(stored.resume.strict_network);
    assert_eq!(stored.resume.segments.len(), 1);
    assert_eq!(stored.resume.segments[0].index, 7);
    assert_eq!(stored.resume.segments[0].retry_count, 2);
    database.close().await;
}

#[tokio::test]
async fn corrupt_database_is_reported_without_overwriting_it() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("corrupt.db");
    tokio::fs::write(&path, b"not a sqlite database")
        .await
        .unwrap();
    let result = Database::connect(&path).await;
    assert!(result.is_err());
    assert_eq!(
        tokio::fs::read(&path).await.unwrap(),
        b"not a sqlite database"
    );
}

#[tokio::test]
async fn phase2_resume_metadata_and_segments_round_trip() {
    use nexus_core::{ResumeMetadata, Segment};
    let database = Database::connect(":memory:").await.unwrap();
    let repository = DownloadRepository::new(database.clone());
    let mut task = task();
    task.total_size = 1_000_000;
    task.resume = ResumeMetadata {
        etag: Some("\"abc\"".to_owned()),
        last_modified: Some("Wed, 01 Jan 2025 00:00:00 GMT".to_owned()),
        accept_ranges: true,
        retry_count: 2,
        content_md5: None,
        temp_path: Some("/tmp/example.iso.part".to_owned()),
        segments: vec![
            Segment {
                index: 0,
                start: 0,
                end: 499_999,
                downloaded_bytes: 499_999,
                ..Segment::default()
            },
            Segment {
                index: 1,
                start: 500_000,
                end: 999_999,
                downloaded_bytes: 0,
                ..Segment::default()
            },
        ],
        ..ResumeMetadata::default()
    };
    task.downloaded_bytes = 499_999;
    repository.insert_task(&task).await.unwrap();
    repository.save_resume_metadata(&task).await.unwrap();

    let stored = repository
        .get_task_with_segments(task.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.resume.etag.as_deref(), Some("\"abc\""));
    assert!(stored.resume.accept_ranges);
    assert_eq!(stored.resume.retry_count, 2);
    assert_eq!(stored.resume.segments.len(), 2);
    assert_eq!(stored.resume.segments[0].downloaded_bytes, 499_999);
    assert_eq!(stored.resume.segments[1].start, 500_000);

    // Incomplete tasks are the recovery candidates.
    let incomplete = repository.incomplete_tasks().await.unwrap();
    assert_eq!(incomplete.len(), 1);
    assert_eq!(incomplete[0].resume.segments.len(), 2);
    database.close().await;
}
