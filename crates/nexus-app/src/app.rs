#[cfg(feature = "blood-engine")]
use crate::blood_runtime::{BloodEngineEvent, BloodRuntime};
use crate::{
    browser::{BrowserRuntime, DesktopBrowserHandler},
    engines::WorkerEngines,
    notifications::NotificationService,
    remote::{DesktopRemoteHandler, RemoteRuntime},
    scheduling::{resume_task, run_due_schedules, run_queue_scheduler},
};
use anyhow::Context as _;
use gpui_kit::{
    AppContext as _, KeyBinding, TaskExt as _, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, px, size,
};
use nexus_core::{
    AppConfig, DownloadTask, DownloadsConfig, EngineEvent, EngineEventKind, LogLevel,
    NotificationCategory, Phase4Settings, Schedule, Timestamp, UpdateChannel, UpdateStatus,
    UpdateStatusKind, UserSettings, bounded_event_channel,
};
use nexus_http::HttpEngine;
use nexus_maintenance::{
    DiagnosticCategory, DiagnosticLog, UpdateConsent, UpdateService, UpdateTrustAnchor,
    backup_database, current_platform, recover_interrupted_update, restore_database,
};
use nexus_platform::{
    FileSystem as _, LocalApplicationPaths, LocalFileSystem, NativeNotificationSink,
};
use nexus_remote::{EventHub, ManagementEvent};
use nexus_storage::{
    Database, DownloadRepository, Phase4Repository, RuleAuditRepository, SettingsRepository,
};
use nexus_torrent::TorrentEngine;
use nexus_ui::{
    NexusView, RemoteConnectionState, RemoteConnectionStatus, SettingsSaveResult, UiCommand,
    UiCommandSink, UiSnapshot,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use url::Url;
use uuid::Uuid;

gpui_kit::actions!(nexus_app, [Quit]);

/// Decode the bundled icon once when the native window is created.
/// GPUI uses this image for X11 window icons. The same SVG/PNG masters can be
/// used by the Windows installer and macOS application bundle.
fn load_app_icon() -> Option<Arc<image::RgbaImage>> {
    let bytes = include_bytes!("../../../assets/icons/nexus-app-icon-256.png");
    let icon = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    Some(Arc::new(icon))
}

#[derive(Clone)]
struct CommandBridge {
    sender: mpsc::Sender<UiCommand>,
    shutdown: watch::Sender<bool>,
}

impl UiCommandSink for CommandBridge {
    fn send(&self, command: UiCommand) -> bool {
        // Shutdown must not be stuck behind a full command queue. The watch
        // signal is independent of command capacity and never blocks the UI.
        if matches!(&command, UiCommand::Shutdown) {
            self.shutdown.send_replace(true);
        }
        self.sender.try_send(command).is_ok()
    }
}

/// Start the native application and its single worker thread. The worker
/// owns the SQLite pool and the HTTP engine; commands use bounded MPSC;
/// snapshots use a single-slot watch channel so rendering always receives
/// the latest state without backpressure.
pub fn run() -> anyhow::Result<()> {
    let paths = LocalApplicationPaths::discover();
    let (command_sender, command_receiver) = mpsc::channel(32);
    let (snapshot_sender, snapshot_receiver) = watch::channel(UiSnapshot::demo());
    let (shutdown_sender, shutdown_receiver) = watch::channel(false);
    let browser_command_sender = command_sender.clone();
    let bridge = Arc::new(CommandBridge {
        sender: command_sender,
        shutdown: shutdown_sender,
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("could not create the NEXUS worker runtime")?;
    let worker = std::thread::Builder::new()
        .name("nexus-worker".to_owned())
        .spawn(move || {
            runtime.block_on(worker_main(
                paths,
                command_receiver,
                snapshot_sender,
                shutdown_receiver,
                browser_command_sender,
            ));
        })
        .context("could not start the NEXUS worker")?;

    let app_bridge = bridge.clone();
    let view_bridge = bridge.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            nexus_ui::init_keyboard(cx);
            cx.bind_keys([
                #[cfg(target_os = "macos")]
                KeyBinding::new("cmd-q", Quit, None),
                #[cfg(not(target_os = "macos"))]
                KeyBinding::new("alt-f4", Quit, None),
            ]);
            let quit_bridge = app_bridge.clone();
            cx.on_action(move |_: &Quit, cx| {
                quit_bridge.send(UiCommand::Shutdown);
                cx.quit();
            });

            // Use the native materials exposed by the pinned GPUI Kit version.
            // macOS falls back to its system blur; Windows 11 uses Mica. The
            // UI adds translucent panel colors so those materials remain visible.
            let window_background = if cfg!(target_os = "macos") {
                WindowBackgroundAppearance::Blurred
            } else if cfg!(target_os = "windows") {
                WindowBackgroundAppearance::MicaBackdrop
            } else {
                WindowBackgroundAppearance::Opaque
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1180.), px(760.)), cx)),
                window_min_size: Some(size(px(960.), px(600.))),
                window_background,
                icon: load_app_icon(),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("NEXUS");
                let bridge = view_bridge.clone();
                let initial_snapshot = snapshot_receiver.borrow().clone();
                cx.new(move |cx| {
                    NexusView::new(
                        window,
                        cx,
                        initial_snapshot,
                        bridge,
                        Some(snapshot_receiver),
                    )
                })
            })
            .detach_and_log_err(cx);
        });

    // The native event loop has ended. Signal shutdown independently of the
    // command queue, then wait for the worker to exit.
    bridge.shutdown.send_replace(true);
    bridge.send(UiCommand::Shutdown);
    let _ = worker.join();
    Ok(())
}

struct WorkerState {
    settings: UserSettings,
    tasks: Vec<DownloadTask>,
    schedules: Vec<Schedule>,
    phase4_settings: Phase4Settings,
    update: UpdateStatus,
    pending_update: Option<nexus_maintenance::VerifiedUpdate>,
    update_service: Option<UpdateService>,
    update_configuration_error: Option<String>,
    speeds: HashMap<Uuid, u64>,
    total_speed_bps: u64,
    notice: Option<String>,
    error: Option<String>,
    settings_save: Option<SettingsSaveResult>,
    remote: RemoteConnectionStatus,
}

impl WorkerState {
    fn snapshot(&self) -> UiSnapshot {
        let mut snapshot = UiSnapshot::loaded(self.settings.clone(), self.tasks.clone())
            .with_phase4(self.schedules.clone(), self.phase4_settings.clone());
        snapshot.speeds = self.speeds.clone();
        snapshot.total_speed_bps = self.total_speed_bps;
        snapshot.update = self.update.clone();
        snapshot.notice = self.notice.clone();
        snapshot.error = self.error.clone();
        snapshot.settings_save = self.settings_save.clone();
        snapshot.remote = self.remote.clone();
        snapshot
    }
}

fn remote_status(runtime: &RemoteRuntime) -> RemoteConnectionStatus {
    let connection = runtime.connection();
    RemoteConnectionStatus {
        state: runtime.status(),
        listen_address: connection
            .as_ref()
            .map(|connection| connection.address.to_string()),
        dashboard_url: connection
            .as_ref()
            .map(|connection| connection.dashboard_url.clone()),
    }
}

enum WorkerSessionExit {
    Shutdown,
    Restore(PathBuf),
}

/// Own the worker channels across restore sessions. A restore never leaves a
/// pool or engine alive while the database files are replaced.
async fn worker_main(
    paths: LocalApplicationPaths,
    mut commands: mpsc::Receiver<UiCommand>,
    snapshots: watch::Sender<UiSnapshot>,
    mut shutdown: watch::Receiver<bool>,
    browser_commands: mpsc::Sender<UiCommand>,
) {
    let mut startup_warning = None;
    let diagnostics = match DiagnosticLog::new(paths.root().join("diagnostics"), 4 * 1024 * 1024) {
        Ok(log) => log,
        Err(error) => {
            startup_warning = Some("Diagnostic file logging is unavailable; exports remain available for in-memory events.".to_owned());
            tracing::warn!(error = %error, "could not initialize diagnostic log");
            DiagnosticLog::in_memory()
        }
    };
    loop {
        let journal = paths.root().join("updates").join("update-journal.json");
        if let Err(error) = recover_interrupted_update(&journal).await {
            startup_warning = Some(format!("An interrupted update needs attention: {error}"));
        }
        let outcome = worker_session(
            &paths,
            &mut commands,
            &snapshots,
            &mut shutdown,
            browser_commands.clone(),
            &diagnostics,
            startup_warning.take(),
        )
        .await;
        match outcome {
            WorkerSessionExit::Shutdown => break,
            WorkerSessionExit::Restore(path) => {
                match restore_database(&paths.database_file(), &path).await {
                    Ok(()) => startup_warning = None,
                    Err(error) => {
                        startup_warning = Some(format!("Database restore failed: {error}"));
                    }
                }
            }
        }
    }
}

async fn worker_session(
    paths: &LocalApplicationPaths,
    commands: &mut mpsc::Receiver<UiCommand>,
    snapshots: &watch::Sender<UiSnapshot>,
    shutdown: &mut watch::Receiver<bool>,
    browser_commands: mpsc::Sender<UiCommand>,
    diagnostics: &DiagnosticLog,
    startup_warning: Option<String>,
) -> WorkerSessionExit {
    let (mut settings, mut warning) = load_configuration(paths);
    if let Some(startup) = startup_warning {
        warning = Some(match warning {
            Some(existing) => format!("{existing} {startup}"),
            None => startup,
        });
    }
    diagnostics.set_max_bytes(settings.diagnostics_retention_bytes);
    init_logging(settings.log_level, diagnostics.clone());
    install_crash_diagnostics(diagnostics.clone());
    let database = match Database::connect(paths.database_file()).await {
        Ok(database) => database,
        Err(error) => {
            tracing::error!(error = %error, "SQLite initialization failed");
            let message = warning.take().unwrap_or_else(|| {
                "SQLite could not be initialized; demo data is available.".to_owned()
            });
            publish_failure(snapshots, settings.clone(), message);
            while let Some(command) = next_command(commands, shutdown).await {
                if matches!(&command, UiCommand::Shutdown) {
                    break;
                }
                publish_failure(
                    snapshots,
                    settings.clone(),
                    "The storage service is unavailable.",
                );
            }
            return WorkerSessionExit::Shutdown;
        }
    };
    let settings_repository = SettingsRepository::new(database.clone());
    let download_repository = Arc::new(DownloadRepository::new(database.clone()));
    let phase4_repository = Phase4Repository::new(database.clone());
    let rule_audit = RuleAuditRepository::new(database.clone());

    match settings_repository.get_settings().await {
        Ok(Some(saved)) => settings = saved,
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(error = %error, "Saved settings could not be read");
            warning =
                Some("Saved settings could not be read; file defaults are in use.".to_owned());
        }
    }
    let phase4_settings = match phase4_repository.get_settings().await {
        Ok(Some(saved)) => saved,
        Ok(None) => Phase4Settings::default(),
        Err(error) => {
            tracing::warn!(error = %error, "Phase 4 settings could not be loaded");
            warning.get_or_insert_with(|| {
                "Phase 4 preferences could not be loaded; defaults are in use.".to_owned()
            });
            Phase4Settings::default()
        }
    };
    diagnostics.set_max_bytes(settings.diagnostics_retention_bytes);
    let notifications = Arc::new(NotificationService::new(
        Arc::new(NativeNotificationSink),
        phase4_settings.notifications.clone(),
    ));
    ensure_default_directory(&mut settings);
    let downloads_config = DownloadsConfig::from_settings(&settings);
    let (event_bus, mut event_receiver) = bounded_event_channel(256);
    let torrent_engine = match TorrentEngine::new(
        settings.torrent.clone(),
        settings.default_directory.clone(),
        Some(paths.root().join("torrent-session")),
        Some(download_repository.clone()),
        event_bus.clone(),
    )
    .await
    {
        Ok(engine) => Some(engine),
        Err(error) => {
            tracing::warn!(error = %error, "BitTorrent engine could not start");
            warning = Some(
                "BitTorrent support is unavailable; HTTP downloads remain available.".to_owned(),
            );
            None
        }
    };
    let http_engine = match HttpEngine::with_defaults(
        downloads_config.clone(),
        Some(download_repository.clone()),
        event_bus,
    ) {
        Ok(engine) => engine,
        Err(error) => {
            tracing::error!(error = %error, "HTTP engine could not start");
            publish_failure(
                snapshots,
                settings,
                "The download engine could not start; saved downloads are shown read-only.",
            );
            database.close().await;
            return WorkerSessionExit::Shutdown;
        }
    };
    let engine = match WorkerEngines::new(http_engine, torrent_engine) {
        Ok(engine) => Arc::new(engine),
        Err(error) => {
            tracing::error!(error = %error, "download engine registry could not be initialized");
            publish_failure(
                snapshots,
                settings,
                "The download engine registry could not start; saved downloads are shown read-only.",
            );
            database.close().await;
            return WorkerSessionExit::Shutdown;
        }
    };

    let mut tasks = match download_repository.list_tasks().await {
        Ok(tasks) => tasks,
        Err(error) => {
            tracing::error!(error = %error, "Could not recover download metadata");
            publish_failure(
                snapshots,
                settings,
                "Saved downloads could not be recovered; demo data is available.",
            );
            database.close().await;
            return WorkerSessionExit::Shutdown;
        }
    };
    // Startup recovery never starts a transfer on its own. The router limits
    // HTTP recovery to nonterminal records and lets the torrent engine map
    // restored terminal handles needed by later retry/cancel operations.
    if !tasks.is_empty() {
        match engine.recover(tasks.clone()).await {
            Ok(recovered) => {
                for recovered_task in recovered {
                    if let Some(task) = tasks.iter_mut().find(|task| task.id == recovered_task.id) {
                        *task = recovered_task;
                    }
                }
                if settings.resume_on_startup && warning.is_none() {
                    warning = Some(
                        "Interrupted downloads were restored as paused; resume them when ready."
                            .to_owned(),
                    );
                }
            }
            Err(error) => {
                tracing::warn!(error = %error, "Startup recovery failed");
                warning = Some(
                    "Some interrupted downloads could not be validated; they are shown as saved."
                        .to_owned(),
                );
            }
        }
    }

    let schedules = match phase4_repository.list_schedules().await {
        Ok(schedules) => schedules,
        Err(error) => {
            tracing::warn!(error = %error, "Saved schedules could not be loaded");
            warning.get_or_insert_with(|| "Some saved schedules could not be loaded.".to_owned());
            Vec::new()
        }
    };

    let (update_service, update_configuration_error) =
        configured_update_service(paths, settings.update_channel);
    let update_commands = browser_commands.clone();
    let browser_handler = Arc::new(DesktopBrowserHandler::new(
        engine.clone(),
        download_repository.clone(),
        phase4_repository.clone(),
        database.clone(),
        settings.clone(),
        browser_commands.clone(),
    ));
    let remote_handler = Arc::new(DesktopRemoteHandler::new(
        engine.clone(),
        download_repository.clone(),
        database.clone(),
        settings.clone(),
        browser_commands,
    ));
    let mut browser_runtime = BrowserRuntime::new(
        paths.root().join("browser-token"),
        paths.root().join("browser-connection.json"),
    );
    let mut remote_runtime = RemoteRuntime::new(
        paths.root().join("remote-management-token"),
        paths.root().join("remote-management-connection.json"),
    );
    let remote_events = remote_runtime.events();

    let mut state = WorkerState {
        settings,
        tasks,
        schedules,
        phase4_settings,
        update: UpdateStatus::default(),
        pending_update: None,
        update_service,
        update_configuration_error,
        speeds: HashMap::new(),
        total_speed_bps: 0,
        notice: warning,
        error: None,
        settings_save: None,
        remote: RemoteConnectionStatus::default(),
    };
    if let Err(error) = browser_runtime
        .configure(&state.phase4_settings, browser_handler.clone())
        .await
    {
        tracing::warn!(error = %error, "Browser bridge could not start");
        state.phase4_settings.browser_integration_enabled = false;
        state.error =
            Some("Browser integration could not start; the preference was disabled.".to_owned());
        let _ = phase4_repository
            .save_settings(&state.phase4_settings)
            .await;
    }
    match remote_runtime
        .configure(&state.settings.remote_management, remote_handler.clone())
        .await
    {
        Ok(_) => state.remote = remote_status(&remote_runtime),
        Err(error) => {
            tracing::warn!(error = %error, "Remote management could not start");
            state.remote = RemoteConnectionStatus {
                state: RemoteConnectionState::Error,
                ..RemoteConnectionStatus::default()
            };
            state.error =
                Some("Remote management could not start; no listener is exposed.".to_owned());
        }
    }
    #[cfg(feature = "blood-engine")]
    let (mut blood_runtime, mut blood_event_task) =
        match BloodRuntime::start_from_environment().await {
            Ok(Some((runtime, mut events))) => {
                tracing::info!("optional Blood engine foundation initialized");
                let event_task = tokio::spawn(async move {
                    while let Some(BloodEngineEvent {
                        request_id,
                        outcome,
                        state,
                        revision,
                    }) = events.recv().await
                    {
                        tracing::debug!(
                            %request_id,
                            %outcome,
                            ?state,
                            revision,
                            "Blood engine advisory lifecycle event"
                        );
                    }
                });
                (Some(runtime), Some(event_task))
            }
            Ok(None) => {
                tracing::debug!("optional Blood engine is disabled");
                (None, None)
            }
            Err(error) => {
                tracing::warn!(error = %error, "optional Blood engine initialization failed");
                state.error = Some(
                    "The optional Blood engine could not start; Rust downloads remain available."
                        .to_owned(),
                );
                (None, None)
            }
        };
    if !publish_state(snapshots, &state) {
        #[cfg(feature = "blood-engine")]
        shutdown_optional_blood(&mut blood_runtime, &mut blood_event_task).await;
        remote_runtime.stop().await;
        let _ = engine.shutdown().await;
        database.close().await;
        return WorkerSessionExit::Shutdown;
    }

    if state.settings.automatic_update_checks {
        // This is an explicit opt-in preference. The command still performs
        // signature verification and never downloads or installs by itself.
        let _ = update_commands.try_send(UiCommand::CheckForUpdates);
    }

    let mut last_publish = Instant::now();
    let mut schedule_ticks = tokio::time::interval(Duration::from_secs(1));
    schedule_ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            command = next_command(commands, shutdown) => {
                let Some(command) = command else { break };
                if let UiCommand::RestoreBackup { path } = &command {
                    let path = path.clone();
                    browser_runtime.stop();
                    remote_runtime.stop().await;
                    #[cfg(feature = "blood-engine")]
                    shutdown_optional_blood(&mut blood_runtime, &mut blood_event_task).await;
                    let _ = engine.shutdown().await;
                    database.close().await;
                    return WorkerSessionExit::Restore(path);
                }
                let mut context = CommandContext {
                    settings_repository: &settings_repository,
                    download_repository: download_repository.as_ref(),
                    engine: engine.as_ref(),
                    phase4_repository: &phase4_repository,
                    notifications: notifications.as_ref(),
                    browser_runtime: &mut browser_runtime,
                    browser_handler: &browser_handler,
                    remote_runtime: &mut remote_runtime,
                    remote_handler: &remote_handler,
                    diagnostics,
                    database: &database,
                    paths,
                };
                if handle_command(command, &mut state, &mut context).await {
                    break;
                }
                refresh_live_tasks(&engine, &mut state.tasks).await;
                if !publish_state(snapshots, &state) {
                    break;
                }
                last_publish = Instant::now();
            }
            _ = schedule_ticks.tick() => {
                let now = Timestamp::now();
                if let Err(error) = run_queue_scheduler(
                    &engine,
                    &state.tasks,
                    download_repository.as_ref(),
                    &phase4_repository,
                    u32::from(state.settings.max_concurrent_downloads),
                )
                .await
                {
                    tracing::warn!(error = %error, "Queue scheduler failed");
                    state.notice = Some("A queued download could not be started.".to_owned());
                }
                if let Err(error) = run_due_schedules(
                    &mut state.schedules,
                    now,
                    &engine,
                    &state.tasks,
                    download_repository.as_ref(),
                    &phase4_repository,
                    u32::from(state.settings.max_concurrent_downloads),
                )
                .await
                {
                    tracing::warn!(error = %error, "Scheduled action failed");
                    state.notice = Some("A scheduled action could not be completed.".to_owned());
                }
                refresh_live_tasks(&engine, &mut state.tasks).await;
                state.remote = remote_status(&remote_runtime);
                if !publish_state(snapshots, &state) {
                    break;
                }
                last_publish = Instant::now();
            }
            event = event_receiver.recv() => {
                let Some(event) = event else { break };
                apply_event(
                    &mut state,
                    event,
                    &notifications,
                    download_repository.as_ref(),
                    &rule_audit,
                    &remote_events,
                )
                .await;
                refresh_live_tasks(&engine, &mut state.tasks).await;
                // Throttle snapshot publication to the UI update interval;
                // the view always receives the latest state, never a queue.
                let interval = Duration::from_millis(
                    state.settings.ui_update_interval_ms.max(16),
                );
                if last_publish.elapsed() >= interval {
                    state.speeds = engine.speeds().await;
                    state.total_speed_bps = state.speeds.values().sum();
                    if !publish_state(snapshots, &state) {
                        break;
                    }
                    last_publish = Instant::now();
                }
            }
        }
    }
    browser_runtime.stop();
    remote_runtime.stop().await;
    #[cfg(feature = "blood-engine")]
    shutdown_optional_blood(&mut blood_runtime, &mut blood_event_task).await;
    let _ = engine.shutdown().await;
    database.close().await;
    tracing::info!("NEXUS worker shut down");
    WorkerSessionExit::Shutdown
}

struct CommandContext<'a> {
    settings_repository: &'a SettingsRepository,
    download_repository: &'a DownloadRepository,
    engine: &'a WorkerEngines,
    phase4_repository: &'a Phase4Repository,
    notifications: &'a NotificationService,
    browser_runtime: &'a mut BrowserRuntime,
    browser_handler: &'a Arc<DesktopBrowserHandler>,
    remote_runtime: &'a mut RemoteRuntime,
    remote_handler: &'a Arc<DesktopRemoteHandler>,
    diagnostics: &'a DiagnosticLog,
    database: &'a Database,
    paths: &'a LocalApplicationPaths,
}

/// Handle one UI command. Returns true when the worker should stop.
async fn handle_command(
    command: UiCommand,
    state: &mut WorkerState,
    context: &mut CommandContext<'_>,
) -> bool {
    let settings_repository = context.settings_repository;
    let download_repository = context.download_repository;
    let engine = context.engine;
    let phase4_repository = context.phase4_repository;
    let notifications = context.notifications;
    let browser_runtime = &mut *context.browser_runtime;
    let browser_handler = context.browser_handler;
    let remote_runtime = &mut *context.remote_runtime;
    let remote_handler = context.remote_handler;
    state.settings_save = None;
    state.error = None;
    match command {
        UiCommand::CompleteOnboarding => {
            let mut next = state.settings.clone();
            next.onboarding_completed = true;
            match settings_repository.save_settings(&next).await {
                Ok(()) => {
                    state.settings = next;
                    state.notice = Some("Setup complete.".to_owned());
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Could not save onboarding state");
                    state.error = Some("Onboarding could not be saved.".to_owned());
                }
            }
        }
        UiCommand::CheckForUpdates => {
            run_update_check(state, context.diagnostics, context.paths).await;
        }
        UiCommand::DownloadVerifiedUpdate { asset_name } => {
            run_update_download(state, context.diagnostics, &asset_name).await;
        }
        UiCommand::CreateBackup { path } => {
            context.diagnostics.record(
                DiagnosticCategory::Storage,
                "consistent database backup requested",
            );
            match backup_database(context.database, &path).await {
                Ok(info) => {
                    state.notice = Some(format!(
                        "Backup created and verified ({} bytes).",
                        info.size_bytes
                    ));
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Database backup failed");
                    state.error = Some(format!("Backup failed: {error}"));
                }
            }
        }
        UiCommand::ExportDiagnostics { path } => {
            context.diagnostics.record(
                DiagnosticCategory::Storage,
                "redacted diagnostics export requested",
            );
            match context.diagnostics.export(&path).await {
                Ok(export) => {
                    state.notice = Some(format!(
                        "Redacted diagnostics exported ({} event(s)).",
                        export.events.len()
                    ));
                }
                Err(error) => {
                    state.error = Some(format!("Diagnostics export failed: {error}"));
                }
            }
        }
        UiCommand::RestoreBackup { .. } => {
            // The session loop handles this variant after stopping engines.
            state.error = Some("Restore could not be started.".to_owned());
        }
        UiCommand::SaveSettings {
            settings: next,
            request_id,
        } => match settings_repository.save_settings(next.as_ref()).await {
            Ok(()) => {
                state.settings = *next;
                context
                    .diagnostics
                    .set_max_bytes(state.settings.diagnostics_retention_bytes);
                // A changed update channel invalidates the previously reviewed
                // offer; the user must review the new signed metadata again.
                state.pending_update = None;
                state.update = UpdateStatus::default();
                ensure_default_directory(&mut state.settings);
                browser_handler.set_settings(state.settings.clone()).await;
                remote_handler.set_settings(state.settings.clone()).await;
                match remote_runtime
                    .configure(&state.settings.remote_management, remote_handler.clone())
                    .await
                {
                    Ok(_) => state.remote = remote_status(remote_runtime),
                    Err(error) => {
                        tracing::warn!(error = %error, "Could not reconfigure remote management");
                        state.remote = RemoteConnectionStatus {
                            state: RemoteConnectionState::Error,
                            ..RemoteConnectionStatus::default()
                        };
                        state.error = Some(
                            "Remote management configuration could not be applied.".to_owned(),
                        );
                    }
                }
                let downloads = DownloadsConfig::from_settings(&state.settings);
                let torrent = state.settings.torrent.clone();
                let result = engine.apply_settings(&downloads, &torrent).await;
                state.settings_save = request_id.map(|request_id| SettingsSaveResult {
                    request_id,
                    succeeded: result.is_ok(),
                });
                match result {
                    Ok(()) => state.notice = Some("Settings saved.".to_owned()),
                    Err(error) => {
                        tracing::warn!(error = %error, "Could not apply download settings");
                        state.error = Some("Settings could not be applied.".to_owned());
                    }
                }
            }
            Err(error) => {
                tracing::warn!(error = %error, "Could not save settings");
                state.settings_save = request_id.map(|request_id| SettingsSaveResult {
                    request_id,
                    succeeded: false,
                });
                state.error = Some("Settings could not be saved.".to_owned());
            }
        },
        UiCommand::SavePhase4Settings { settings } => {
            match phase4_repository.save_settings(&settings).await {
                Ok(()) => {
                    match browser_runtime
                        .configure(&settings, browser_handler.clone())
                        .await
                    {
                        Ok(_) => {
                            notifications
                                .set_preferences(settings.notifications.clone())
                                .await;
                            state.phase4_settings = settings;
                            state.notice = Some("Phase 4 preferences saved.".to_owned());
                        }
                        Err(error) => {
                            tracing::warn!(error = %error, "Could not configure browser bridge");
                            browser_runtime.stop();
                            let mut fallback = settings;
                            fallback.browser_integration_enabled = false;
                            if let Err(save_error) =
                                phase4_repository.save_settings(&fallback).await
                            {
                                tracing::warn!(error = %save_error, "Could not disable browser preference");
                            }
                            notifications
                                .set_preferences(fallback.notifications.clone())
                                .await;
                            state.phase4_settings = fallback;
                            state.error = Some(
                                "Browser bridge could not start; browser integration was disabled."
                                    .to_owned(),
                            );
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Could not save Phase 4 settings");
                    state.error = Some("Phase 4 preferences could not be saved.".to_owned());
                }
            }
        }
        UiCommand::UpdateSchedule(schedule) => {
            let mut schedule = *schedule;
            schedule.updated_at = Timestamp::now();
            match phase4_repository.update_schedule(&schedule).await {
                Ok(true) => {
                    if let Some(saved) = state
                        .schedules
                        .iter_mut()
                        .find(|saved| saved.id == schedule.id)
                    {
                        *saved = schedule;
                    }
                    state.notice = Some("Schedule updated.".to_owned());
                }
                Ok(false) => {
                    state.error = Some("The requested schedule was not found.".to_owned());
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Could not update schedule");
                    state.error = Some("The schedule could not be updated.".to_owned());
                }
            }
        }
        UiCommand::CreateTask(task) => {
            let task = *task;
            match engine.create_task(task).await {
                Ok(created) => {
                    state.tasks.push(created);
                    state.notice = Some("Download started.".to_owned());
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Could not start download");
                    state.error = Some(format!("Download could not start: {error}"));
                }
            }
        }
        UiCommand::TaskCreated(task) => {
            let task = *task;
            if !state.tasks.iter().any(|saved| saved.id == task.id) {
                state.tasks.push(task);
                state.notice = Some("Browser download added.".to_owned());
            }
        }
        UiCommand::PauseTask(id) => {
            if let Err(error) = engine.pause(id, &state.tasks, download_repository).await {
                state.error = Some(format!("Download could not pause: {error}"));
            }
        }
        UiCommand::RefreshTasks => match download_repository.list_tasks().await {
            Ok(tasks) => {
                state.tasks = tasks;
                state.notice = Some("Remote download state updated.".to_owned());
            }
            Err(error) => {
                tracing::warn!(error = %error, "Could not refresh remote task state");
                state.error = Some("Remote download state could not be refreshed.".to_owned());
            }
        },
        UiCommand::ResumeTask(id) | UiCommand::RetryTask(id) => {
            if let Err(error) = resume_task(
                engine,
                id,
                &state.tasks,
                download_repository,
                phase4_repository,
                u32::from(state.settings.max_concurrent_downloads),
            )
            .await
            {
                state.error = Some(format!("Download could not resume: {error}"));
            } else {
                state.notice = Some("Download resumed.".to_owned());
            }
        }
        UiCommand::CancelTask(id) => {
            if let Err(error) = engine.cancel(id, &state.tasks, download_repository).await {
                state.error = Some(format!("Download could not cancel: {error}"));
            }
        }
        UiCommand::DeleteTask(id) => {
            if let Err(error) = engine.cancel(id, &state.tasks, download_repository).await {
                state.error = Some(format!(
                    "Download could not be removed because cancellation failed: {error}"
                ));
                return false;
            }
            match download_repository.delete_task(id).await {
                Ok(_) => {
                    state.tasks.retain(|task| task.id != id);
                    state.notice =
                        Some("Saved metadata removed; files were not changed.".to_owned());
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Could not remove download metadata");
                    state.error = Some("Download metadata could not be removed.".to_owned());
                }
            }
        }
        UiCommand::Shutdown => return true,
    }
    false
}

fn configured_update_service(
    paths: &LocalApplicationPaths,
    channel: UpdateChannel,
) -> (Option<UpdateService>, Option<String>) {
    let Some(public_key) = option_env!("NEXUS_UPDATE_PUBLIC_KEY").filter(|key| !key.is_empty())
    else {
        return (
            None,
            Some("Updates are disabled because the release public key was not configured at build time.".to_owned()),
        );
    };
    let Some(metadata_url) = option_env!("NEXUS_UPDATE_METADATA_URL").filter(|url| !url.is_empty())
    else {
        return (
            None,
            Some("Updates are disabled because the signed release metadata URL was not configured at build time.".to_owned()),
        );
    };
    let key_id = option_env!("NEXUS_UPDATE_KEY_ID")
        .filter(|key_id| !key_id.is_empty())
        .unwrap_or("nexus-release-v1");
    let result = (|| {
        let anchor =
            UpdateTrustAnchor::new(key_id, public_key).map_err(|error| error.to_string())?;
        let url = Url::parse(metadata_url).map_err(|error| error.to_string())?;
        UpdateService::new(
            url,
            env!("CARGO_PKG_VERSION"),
            channel,
            anchor,
            paths.root().join("updates").join("staging"),
            paths.root().join("updates").join("update-journal.json"),
        )
        .map_err(|error| error.to_string())
    })();
    match result {
        Ok(service) => (Some(service), None),
        Err(error) => (None, Some(format!("Updates are not configured: {error}"))),
    }
}

async fn run_update_check(
    state: &mut WorkerState,
    diagnostics: &DiagnosticLog,
    paths: &LocalApplicationPaths,
) {
    state.pending_update = None;
    state.update = UpdateStatus {
        kind: UpdateStatusKind::Checking,
        message: "Checking signed release metadata…".to_owned(),
        offer: None,
    };
    let (service, configuration_error) =
        configured_update_service(paths, state.settings.update_channel);
    state.update_service = service;
    state.update_configuration_error = configuration_error;
    let Some(service) = state.update_service.clone() else {
        let message = state
            .update_configuration_error
            .clone()
            .unwrap_or_else(|| "The update service is unavailable.".to_owned());
        state.update.kind = UpdateStatusKind::Failed;
        state.update.message = message.clone();
        state.error = Some(message);
        return;
    };
    match service.check().await {
        Ok(update) => {
            let message = update.status_message();
            let offer = update.summary();
            state.pending_update = Some(update);
            state.update = UpdateStatus {
                kind: UpdateStatusKind::OfferReady,
                message,
                offer: Some(offer),
            };
            state.notice = Some(
                "Signed update metadata verified. Review the assets before downloading.".to_owned(),
            );
            diagnostics.record(
                DiagnosticCategory::Network,
                "signed update metadata verified",
            );
        }
        Err(error) => {
            tracing::warn!(error = %error, "Update metadata check failed");
            diagnostics.record(
                DiagnosticCategory::Network,
                format!("update metadata check failed: {error}"),
            );
            state.update.kind = UpdateStatusKind::Failed;
            state.update.message = error.to_string();
            state.error = Some(error.to_string());
        }
    }
}

async fn run_update_download(
    state: &mut WorkerState,
    diagnostics: &DiagnosticLog,
    asset_name: &str,
) {
    let Some(update) = state.pending_update.clone() else {
        state.error = Some("Check and review a signed update first.".to_owned());
        return;
    };
    let Some(service) = state.update_service.clone() else {
        state.error = Some("The update service is unavailable.".to_owned());
        return;
    };
    state.update.kind = UpdateStatusKind::Downloading;
    state.update.message = "Downloading and verifying the selected package…".to_owned();
    let consent = UpdateConsent::confirmed(update.fingerprint().to_owned());
    match service
        .download(&update, current_platform(), asset_name, consent)
        .await
    {
        Ok(staged) => {
            let message = format!(
                "Package verified at {}. Install it manually; NEXUS has not replaced the running app.",
                staged.path.display()
            );
            state.pending_update = None;
            state.update = UpdateStatus {
                kind: UpdateStatusKind::Verified,
                message: message.clone(),
                offer: None,
            };
            state.notice = Some(message);
            diagnostics.record(
                DiagnosticCategory::Network,
                "update asset verified and staged",
            );
        }
        Err(error) => {
            tracing::warn!(error = %error, "Update asset download failed");
            diagnostics.record(
                DiagnosticCategory::Network,
                format!("update asset verification failed: {error}"),
            );
            state.update.kind = UpdateStatusKind::Failed;
            state.update.message = error.to_string();
            state.error = Some(error.to_string());
        }
    }
}

async fn apply_event(
    state: &mut WorkerState,
    event: EngineEvent,
    notifications: &NotificationService,
    download_repository: &DownloadRepository,
    rule_audit: &RuleAuditRepository,
    remote_events: &EventHub,
) {
    let (kind, status, speed) = match &event.kind {
        EngineEventKind::Progress { speed_bps, .. } => ("progress", None, *speed_bps),
        EngineEventKind::StatusChanged { status } => ("status_changed", Some(*status), 0),
        EngineEventKind::Error { .. } => ("error", Some(nexus_core::DownloadStatus::Failed), 0),
        EngineEventKind::Completed => ("completed", Some(nexus_core::DownloadStatus::Completed), 0),
    };
    let mut remote_event = ManagementEvent::new(Some(event.task_id), kind, status, speed, 0);
    remote_event.occurred_at = event.occurred_at;
    remote_events.publish(remote_event);

    // Browser submissions are created on a transport task, so their first
    // engine event can arrive before the TaskCreated UI command. Reconcile
    // missing rows from SQLite rather than dropping those events.
    if !state.tasks.iter().any(|task| task.id == event.task_id) {
        match download_repository.get_task(event.task_id).await {
            Ok(Some(task)) => state.tasks.push(task),
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(error = %error, "Could not recover task for engine event");
                return;
            }
        }
    }
    let category = match &event.kind {
        EngineEventKind::Completed => Some(NotificationCategory::DownloadCompleted),
        EngineEventKind::Error { .. } => Some(NotificationCategory::DownloadFailed),
        EngineEventKind::StatusChanged {
            status: nexus_core::DownloadStatus::Completed,
        } => Some(NotificationCategory::DownloadCompleted),
        EngineEventKind::StatusChanged {
            status: nexus_core::DownloadStatus::Failed,
        } => Some(NotificationCategory::DownloadFailed),
        _ => None,
    };
    let (category, filename) = {
        let Some(task) = state.tasks.iter_mut().find(|task| task.id == event.task_id) else {
            return;
        };
        match event.kind {
            EngineEventKind::Progress {
                downloaded_bytes,
                total_size,
                ..
            } => {
                task.downloaded_bytes = downloaded_bytes;
                task.total_size = total_size;
                task.updated_at = Timestamp::now();
            }
            EngineEventKind::StatusChanged { status } => {
                task.status = status;
                task.updated_at = Timestamp::now();
            }
            EngineEventKind::Error { error } => {
                task.status = nexus_core::DownloadStatus::Failed;
                task.error = Some(error);
                task.updated_at = Timestamp::now();
            }
            EngineEventKind::Completed => {
                task.status = nexus_core::DownloadStatus::Completed;
                task.downloaded_bytes = task.total_size;
                task.updated_at = Timestamp::now();
            }
        }
        (category, task.filename.clone())
    };
    let Some(category) = category else {
        return;
    };
    let (title, message) = match category {
        NotificationCategory::DownloadCompleted => (
            "Download completed".to_owned(),
            format!("{filename} completed"),
        ),
        NotificationCategory::DownloadFailed => (
            "Download failed".to_owned(),
            format!("{filename} could not be downloaded"),
        ),
        _ => return,
    };
    let override_enabled = match rule_audit
        .task_notification_enabled(event.task_id, category)
        .await
    {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(error = %error, "could not read task notification rule");
            None
        }
    };
    if let Some(enabled) = override_enabled {
        notifications
            .show_with_override(category, &title, &message, Some(enabled))
            .await;
    } else {
        notifications.show(category, &title, &message).await;
    }
}

fn init_logging(level: LogLevel, diagnostics: DiagnosticLog) {
    // An explicit RUST_LOG remains the operator override. Otherwise the saved
    // preference is applied when the worker starts; changing it in the
    // settings screen persists it for the next launch.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(level.as_str()));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(diagnostics)
        .try_init();
}

fn install_crash_diagnostics(diagnostics: DiagnosticLog) {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|message| (*message).to_owned())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "non-string panic payload".to_owned());
            let location = info
                .location()
                .map(|location| location.to_string())
                .unwrap_or_else(|| "unknown location".to_owned());
            diagnostics.record(
                DiagnosticCategory::Crash,
                format!("panic at {location}: {message}"),
            );
            previous(info);
        }));
    });
}

#[cfg(feature = "blood-engine")]
async fn shutdown_optional_blood(
    runtime: &mut Option<BloodRuntime>,
    event_task: &mut Option<tokio::task::JoinHandle<()>>,
) {
    if let Some(runtime) = runtime.as_mut()
        && let Err(error) = runtime.shutdown().await
    {
        tracing::warn!(error = %error, "optional Blood engine did not shut down cleanly");
    }
    *runtime = None;
    if let Some(task) = event_task.take() {
        task.abort();
    }
}

async fn next_command(
    commands: &mut mpsc::Receiver<UiCommand>,
    shutdown: &mut watch::Receiver<bool>,
) -> Option<UiCommand> {
    if *shutdown.borrow() {
        return None;
    }
    tokio::select! {
        command = commands.recv() => command,
        _ = shutdown.changed() => None,
    }
}

fn publish_failure(
    snapshots: &watch::Sender<UiSnapshot>,
    settings: UserSettings,
    message: impl Into<String>,
) {
    let _ = snapshots.send(UiSnapshot::failure(settings, message));
}

fn publish_state(snapshots: &watch::Sender<UiSnapshot>, state: &WorkerState) -> bool {
    snapshots.send(state.snapshot()).is_ok()
}

async fn refresh_live_tasks(engine: &WorkerEngines, tasks: &mut [DownloadTask]) {
    for task in tasks.iter_mut() {
        let id = task.id;
        let protocol = task.protocol;
        if let Ok(live) = engine.inspect_task(id, protocol).await {
            *task = live;
        }
    }
}

fn load_configuration(paths: &LocalApplicationPaths) -> (UserSettings, Option<String>) {
    match AppConfig::load(paths.config_file()) {
        Ok(config) => (config.user_settings(), None),
        Err(error) => {
            tracing::warn!(error = %error, "Configuration could not be loaded; using defaults");
            (
                UserSettings::default(),
                Some("Configuration could not be loaded; safe defaults are in use.".to_owned()),
            )
        }
    }
}

fn ensure_default_directory(settings: &mut UserSettings) {
    if settings.default_directory.as_os_str().is_empty()
        && let Some(directory) = LocalFileSystem.default_download_directory()
    {
        settings.default_directory = directory;
    }
}
 = LocalFileSystem.default_download_directory()
    {
        settings.default_directory = directory;
    }
}
