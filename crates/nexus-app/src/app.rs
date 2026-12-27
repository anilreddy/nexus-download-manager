use anyhow::Context as _;
use gpui_kit::{AppContext as _, KeyBinding, TaskExt as _, WindowBounds, WindowOptions, px, size};
use nexus_core::{AppConfig, DownloadTask, LogLevel, UserSettings};
use nexus_platform::{FileSystem as _, LocalApplicationPaths, LocalFileSystem};
use nexus_storage::{Database, DownloadRepository, SettingsRepository};
use nexus_ui::{NexusView, SettingsSaveResult, UiCommand, UiCommandSink, UiSnapshot};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

gpui_kit::actions!(nexus_app, [Quit]);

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

/// Start the native application and its single storage worker. The worker owns
/// all database handles. Commands use bounded MPSC; snapshots use a single-slot
/// watch channel so rendering always receives the latest state without backpressure.
pub fn run() -> anyhow::Result<()> {
    let paths = LocalApplicationPaths::discover();
    let (command_sender, command_receiver) = mpsc::channel(32);
    let (snapshot_sender, snapshot_receiver) = watch::channel(UiSnapshot::demo());
    let (shutdown_sender, shutdown_receiver) = watch::channel(false);
    let bridge = Arc::new(CommandBridge {
        sender: command_sender,
        shutdown: shutdown_sender,
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("could not create the NEXUS storage runtime")?;
    let worker = std::thread::Builder::new()
        .name("nexus-storage".to_owned())
        .spawn(move || {
            runtime.block_on(storage_worker(
                paths,
                command_receiver,
                snapshot_sender,
                shutdown_receiver,
            ));
        })
        .context("could not start the NEXUS storage worker")?;

    let app_bridge = bridge.clone();
    let view_bridge = bridge.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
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

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1180.), px(760.)), cx)),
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
    // command queue, then wait for SQLite to close and the worker to exit.
    bridge.shutdown.send_replace(true);
    bridge.send(UiCommand::Shutdown);
    let _ = worker.join();
    Ok(())
}

async fn storage_worker(
    paths: LocalApplicationPaths,
    mut commands: mpsc::Receiver<UiCommand>,
    snapshots: watch::Sender<UiSnapshot>,
    mut shutdown: watch::Receiver<bool>,
) {
    let (mut settings, mut warning) = load_configuration(&paths);
    let database = match Database::connect(paths.database_file()).await {
        Ok(database) => database,
        Err(error) => {
            init_logging(UserSettings::default().log_level);
            tracing::error!(error = %error, "SQLite initialization failed");
            let message = warning.take().unwrap_or_else(|| {
                "SQLite could not be initialized; demo data is available.".to_owned()
            });
            publish_failure(&snapshots, settings.clone(), message);
            while let Some(command) = next_command(&mut commands, &mut shutdown).await {
                if matches!(&command, UiCommand::Shutdown) {
                    break;
                }
                publish_failure(
                    &snapshots,
                    settings.clone(),
                    "The storage service is unavailable.",
                );
            }
            return;
        }
    };
    let settings_repository = SettingsRepository::new(database.clone());
    let download_repository = DownloadRepository::new(database.clone());

    match settings_repository.get_settings().await {
        Ok(Some(saved)) => settings = saved,
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(error = %error, "Saved settings could not be read");
            warning =
                Some("Saved settings could not be read; file defaults are in use.".to_owned());
        }
    }
    init_logging(settings.log_level);
    ensure_default_directory(&mut settings);
    let mut tasks = match download_repository.list_tasks().await {
        Ok(tasks) => tasks,
        Err(error) => {
            tracing::error!(error = %error, "Could not recover download metadata");
            publish_failure(
                &snapshots,
                settings,
                "Saved downloads could not be recovered; demo data is available.",
            );
            database.close().await;
            return;
        }
    };
    if !publish(&snapshots, &settings, &tasks, None, warning) {
        database.close().await;
        return;
    }

    while let Some(command) = next_command(&mut commands, &mut shutdown).await {
        match command {
            UiCommand::SaveSettings {
                settings: next,
                request_id,
            } => match settings_repository.save_settings(&next).await {
                Ok(()) => {
                    settings = next;
                    ensure_default_directory(&mut settings);
                    let save_result = request_id.map(|request_id| SettingsSaveResult {
                        request_id,
                        succeeded: true,
                    });
                    if !publish_settings_save(
                        &snapshots,
                        &settings,
                        &tasks,
                        save_result,
                        Some("Settings saved."),
                        None,
                    ) {
                        break;
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Could not save settings");
                    let save_result = request_id.map(|request_id| SettingsSaveResult {
                        request_id,
                        succeeded: false,
                    });
                    if !publish_settings_save(
                        &snapshots,
                        &settings,
                        &tasks,
                        save_result,
                        None,
                        Some("Settings could not be saved.".to_owned()),
                    ) {
                        break;
                    }
                }
            },
            UiCommand::CreateTask(task) => match download_repository.insert_task(&task).await {
                Ok(()) => {
                    tasks.push(task);
                    if !publish(
                        &snapshots,
                        &settings,
                        &tasks,
                        Some("Metadata queued. No network transfer starts in Phase 1."),
                        None,
                    ) {
                        break;
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Could not save download metadata");
                    if !publish(
                        &snapshots,
                        &settings,
                        &tasks,
                        None,
                        Some("Download metadata could not be saved.".to_owned()),
                    ) {
                        break;
                    }
                }
            },
            UiCommand::DeleteTask(id) => match download_repository.delete_task(id).await {
                Ok(_) => {
                    tasks.retain(|task| task.id != id);
                    if !publish(
                        &snapshots,
                        &settings,
                        &tasks,
                        Some("Saved metadata removed; files were not changed."),
                        None,
                    ) {
                        break;
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Could not remove download metadata");
                    if !publish(
                        &snapshots,
                        &settings,
                        &tasks,
                        None,
                        Some("Download metadata could not be removed.".to_owned()),
                    ) {
                        break;
                    }
                }
            },
            UiCommand::Shutdown => break,
        }
    }
    database.close().await;
    tracing::info!("NEXUS storage worker shut down");
}

fn init_logging(level: LogLevel) {
    // An explicit RUST_LOG remains the operator override. Otherwise the saved
    // preference is applied when the storage worker starts; changing it in the
    // settings screen persists it for the next launch.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(level.as_str()));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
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
    if settings.default_directory.as_os_str().is_empty() {
        if let Some(directory) = LocalFileSystem.default_download_directory() {
            settings.default_directory = directory;
        }
    }
}

fn publish(
    snapshots: &watch::Sender<UiSnapshot>,
    settings: &UserSettings,
    tasks: &[DownloadTask],
    notice: Option<&str>,
    error: Option<String>,
) -> bool {
    publish_snapshot(snapshots, settings, tasks, None, notice, error)
}

fn publish_settings_save(
    snapshots: &watch::Sender<UiSnapshot>,
    settings: &UserSettings,
    tasks: &[DownloadTask],
    save_result: Option<SettingsSaveResult>,
    notice: Option<&str>,
    error: Option<String>,
) -> bool {
    publish_snapshot(snapshots, settings, tasks, save_result, notice, error)
}

fn publish_snapshot(
    snapshots: &watch::Sender<UiSnapshot>,
    settings: &UserSettings,
    tasks: &[DownloadTask],
    settings_save: Option<SettingsSaveResult>,
    notice: Option<&str>,
    error: Option<String>,
) -> bool {
    let mut snapshot = UiSnapshot::loaded(settings.clone(), tasks.to_vec());
    snapshot.notice = notice.map(str::to_owned);
    snapshot.error = error;
    snapshot.settings_save = settings_save;
    snapshots.send(snapshot).is_ok()
}
