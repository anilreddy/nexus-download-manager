use nexus_core::{
    BandwidthProfile, Category, DownloadProtocol, DownloadTask, Phase4Settings, Priority, Queue,
    QueueItem, QuietHours, Schedule, ScheduleAction, ScheduleTarget, TaskOrganisation, Timestamp,
};
use nexus_storage::{Database, DownloadRepository, Phase4Repository};
use uuid::Uuid;

fn task(filename: &str) -> DownloadTask {
    DownloadTask::new(
        filename,
        format!("https://example.com/{filename}"),
        DownloadProtocol::Https,
        "/tmp",
    )
    .unwrap()
}

#[tokio::test]
async fn phase4_records_round_trip_and_queue_deletion_preserves_tasks() {
    let database = Database::connect(":memory:").await.unwrap();
    let downloads = DownloadRepository::new(database.clone());
    let phase4 = Phase4Repository::new(database.clone());
    let first = task("first.zip");
    let second = task("second.zip");
    downloads.insert_task(&first).await.unwrap();
    downloads.insert_task(&second).await.unwrap();

    let mut queue = Queue::new("Work").unwrap();
    queue.position = 2;
    queue.max_concurrent = Some(2);
    queue.bandwidth_limit_bps = 1_000_000;
    phase4.create_queue(&queue).await.unwrap();

    let first_item = QueueItem {
        task_id: first.id,
        queue_id: queue.id,
        position: 0,
        priority: Priority::High,
        added_at: Timestamp::from_unix_millis(10),
    };
    let second_item = QueueItem {
        task_id: second.id,
        queue_id: queue.id,
        position: 1,
        priority: Priority::Low,
        added_at: Timestamp::from_unix_millis(20),
    };
    phase4.put_queue_item(&first_item).await.unwrap();
    phase4.put_queue_item(&second_item).await.unwrap();
    phase4
        .reorder_queue_items(queue.id, &[(second.id, 0), (first.id, 1)])
        .await
        .unwrap();
    let items = phase4.list_queue_items_for(queue.id).await.unwrap();
    assert_eq!(items[0].task_id, second.id);
    assert_eq!(items[0].position, 0);
    assert_eq!(items[1].task_id, first.id);

    let mut category = Category::new("Archives", "/tmp/archives").unwrap();
    category.extensions = vec!["zip".to_owned()];
    phase4.create_category(&category).await.unwrap();
    let mut organisation = TaskOrganisation::new(first.id);
    organisation.category_id = Some(category.id);
    organisation.tags = vec!["backup".to_owned()];
    phase4.upsert_organisation(&organisation).await.unwrap();
    assert_eq!(
        phase4.get_organisation(first.id).await.unwrap(),
        Some(organisation)
    );

    let mut schedule = Schedule::new(
        ScheduleTarget::Queue(queue.id),
        ScheduleAction::Start,
        Timestamp::from_unix_millis(1_700_000_000_000),
        "UTC",
    )
    .unwrap();
    schedule.quiet_hours = Some(QuietHours {
        start_minute: 22 * 60,
        end_minute: 6 * 60,
    });
    phase4.create_schedule(&schedule).await.unwrap();
    assert_eq!(phase4.list_schedules().await.unwrap(), vec![schedule]);

    let profile = BandwidthProfile::new("Night").unwrap();
    phase4.save_bandwidth_profile(&profile).await.unwrap();
    assert_eq!(
        phase4.list_bandwidth_profiles().await.unwrap(),
        vec![profile]
    );

    let settings = Phase4Settings::default();
    phase4.save_settings(&settings).await.unwrap();
    assert_eq!(phase4.get_settings().await.unwrap(), Some(settings));

    let duplicate_key = "https://example.com/first.zip";
    assert_eq!(
        phase4.get_browser_submission(duplicate_key).await.unwrap(),
        None
    );
    assert_eq!(
        phase4
            .record_browser_submission(duplicate_key, first.id)
            .await
            .unwrap(),
        first.id
    );
    assert_eq!(
        phase4
            .record_browser_submission(duplicate_key, second.id)
            .await
            .unwrap(),
        first.id
    );
    assert_eq!(
        phase4.get_browser_submission(duplicate_key).await.unwrap(),
        Some(first.id)
    );

    assert!(phase4.delete_queue(queue.id).await.unwrap());
    assert!(phase4.list_queue_items().await.unwrap().is_empty());
    assert!(downloads.get_task(first.id).await.unwrap().is_some());
    assert!(downloads.get_task(second.id).await.unwrap().is_some());
    database.close().await;
}

#[tokio::test]
async fn browser_submission_survives_database_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nexus.db");
    let database = Database::connect(&path).await.unwrap();
    let downloads = DownloadRepository::new(database.clone());
    let phase4 = Phase4Repository::new(database.clone());
    let saved = task("saved.zip");
    let other = task("other.zip");
    downloads.insert_task(&saved).await.unwrap();
    downloads.insert_task(&other).await.unwrap();
    let key = "https://example.com/saved.zip";
    assert_eq!(
        phase4
            .record_browser_submission(key, saved.id)
            .await
            .unwrap(),
        saved.id
    );
    database.close().await;

    let reopened = Database::connect(&path).await.unwrap();
    let phase4 = Phase4Repository::new(reopened.clone());
    assert_eq!(
        phase4.get_browser_submission(key).await.unwrap(),
        Some(saved.id)
    );
    assert_eq!(
        phase4
            .record_browser_submission(key, other.id)
            .await
            .unwrap(),
        saved.id
    );

    let opaque_key = "legacy-owner-key";
    assert_eq!(
        phase4
            .record_browser_submission(opaque_key, other.id)
            .await
            .unwrap(),
        other.id
    );
    reopened.close().await;

    let reopened = Database::connect(&path).await.unwrap();
    let phase4 = Phase4Repository::new(reopened.clone());
    assert_eq!(
        phase4.get_browser_submission(opaque_key).await.unwrap(),
        Some(other.id)
    );
    reopened.close().await;
}

#[tokio::test]
async fn queue_rates_and_membership_survive_database_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nexus.db");
    let (queue_id, task_id) = {
        let database = Database::connect(&path).await.unwrap();
        let downloads = DownloadRepository::new(database.clone());
        let phase4 = Phase4Repository::new(database.clone());
        let task = task("queued.zip");
        downloads.insert_task(&task).await.unwrap();
        let mut queue = Queue::new("Persistent rates").unwrap();
        queue.max_concurrent = Some(2);
        queue.bandwidth_limit_bps = 123_456;
        phase4.create_queue(&queue).await.unwrap();
        let mut item = QueueItem::new(task.id, queue.id, 0);
        item.priority = Priority::High;
        phase4.put_queue_item(&item).await.unwrap();
        database.close().await;
        (queue.id, task.id)
    };

    let reopened = Database::connect(&path).await.unwrap();
    let phase4 = Phase4Repository::new(reopened.clone());
    let queues = phase4.list_queues().await.unwrap();
    assert_eq!(queues.len(), 1);
    assert_eq!(queues[0].id, queue_id);
    assert_eq!(queues[0].max_concurrent, Some(2));
    assert_eq!(queues[0].bandwidth_limit_bps, 123_456);
    let items = phase4.list_queue_items_for(queue_id).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].task_id, task_id);
    assert_eq!(items[0].priority, Priority::High);
    reopened.close().await;
}

#[tokio::test]
async fn queue_reorder_rejects_unknown_members_without_partial_updates() {
    let database = Database::connect(":memory:").await.unwrap();
    let downloads = DownloadRepository::new(database.clone());
    let phase4 = Phase4Repository::new(database.clone());
    let first = task("first.zip");
    let second = task("second.zip");
    downloads.insert_task(&first).await.unwrap();
    downloads.insert_task(&second).await.unwrap();
    let queue = Queue::new("Work").unwrap();
    phase4.create_queue(&queue).await.unwrap();
    phase4
        .put_queue_item(&QueueItem::new(first.id, queue.id, 0))
        .await
        .unwrap();
    phase4
        .put_queue_item(&QueueItem::new(second.id, queue.id, 1))
        .await
        .unwrap();

    let unknown = Uuid::new_v4();
    assert!(
        phase4
            .reorder_queue_items(queue.id, &[(second.id, 0), (unknown, 1)])
            .await
            .is_err()
    );
    let items = phase4.list_queue_items_for(queue.id).await.unwrap();
    assert_eq!(items[0].task_id, first.id);
    assert_eq!(items[1].task_id, second.id);
    database.close().await;
}
