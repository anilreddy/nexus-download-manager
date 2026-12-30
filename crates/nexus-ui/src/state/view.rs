use super::{
    NavigationDestination, PauseSelected, RemoteConnectionStatus, RemoveDownload, ResumeSelected,
    RetrySelected, TaskOrigin, UiCommand, UiCommandSink, UiSnapshot,
};
use crate::theme::{apply_theme, system_appearance_is_dark};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _, h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};
use nexus_core::{
    DownloadProtocol, DownloadStatus, DownloadTask, Phase4Settings, Schedule, TaskValidationError,
    UpdateStatus, UpdateStatusKind, UserSettings, calculate_statistics_from,
};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::watch;
use uuid::Uuid;

pub struct NexusView {
    pub(crate) settings: UserSettings,
    pub(crate) tasks: Vec<DownloadTask>,
    pub(crate) schedules: Vec<Schedule>,
    pub(crate) phase4_settings: Phase4Settings,
    pub(crate) update: UpdateStatus,
    pub(crate) remote: RemoteConnectionStatus,
    pub(crate) show_onboarding: bool,
    pub(crate) speeds: std::collections::HashMap<Uuid, u64>,
    pub(crate) total_speed_bps: u64,
    pub(crate) demo_tasks: Vec<DownloadTask>,
    pub(crate) hidden_demo_tasks: Vec<Uuid>,
    pub(crate) storage_ready: bool,
    pub(crate) destination: NavigationDestination,
    pub(crate) selected_task: Option<Uuid>,
    pub(crate) search_query: SharedString,
    pub(crate) show_add_dialog: bool,
    pub(crate) dialog_error: Option<String>,
    pub(crate) adding_source: Option<String>,
    pub(crate) notice: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) directory_draft: SharedString,
    pub(crate) directory_dirty: bool,
    pub(crate) directory_save_pending: Option<Uuid>,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) source_input: Entity<InputState>,
    pub(crate) destination_input: Entity<InputState>,
    pub(crate) filename_input: Entity<InputState>,
    pub(crate) directory_input: Entity<InputState>,
    pub(crate) backup_input: Entity<InputState>,
    pub(crate) diagnostics_input: Entity<InputState>,
    pub(crate) remote_address_input: Entity<InputState>,
    pub(crate) remote_port_input: Entity<InputState>,
    pub(crate) restore_confirmation: Option<PathBuf>,
    pub(crate) commands: Arc<dyn UiCommandSink>,
    _subscriptions: Vec<Subscription>,
    _snapshot_task: Option<gpui_kit::Task<()>>,
}

impl NexusView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        snapshot: UiSnapshot,
        commands: Arc<dyn UiCommandSink>,
        snapshots: Option<watch::Receiver<UiSnapshot>>,
    ) -> Self {
        let UiSnapshot {
            settings,
            tasks,
            schedules,
            phase4_settings,
            update,
            remote,
            demo_tasks,
            storage_ready,
            error,
            notice,
            settings_save: _,
            speeds,
            total_speed_bps,
        } = snapshot;
        let directory = settings.default_directory.to_string_lossy().into_owned();
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search downloads"));
        let source_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://… or magnet:?xt=…"));
        let destination_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Destination folder"));
        let filename_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Optional filename"));
        let directory_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Default download directory"));
        let backup_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Backup or restore file"));
        let diagnostics_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("New diagnostics JSON export"));
        let remote_address_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("127.0.0.1 or ::1"));
        let remote_port_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("0 (automatic)"));
        // InputState::set_value deliberately does not emit InputEvent::Change.
        // Initialize the draft explicitly; only subsequent user edits mark it dirty.
        directory_input.update(cx, |state, cx| {
            state.set_value(directory.clone(), window, cx);
        });
        destination_input.update(cx, |state, cx| {
            state.set_value(directory.clone(), window, cx);
        });
        let backup_value = settings.backup_directory.to_string_lossy().into_owned();
        backup_input.update(cx, |state, cx| {
            state.set_value(backup_value, window, cx);
        });
        diagnostics_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
        remote_address_input.update(cx, |state, cx| {
            state.set_value(
                settings.remote_management.listen_address.clone(),
                window,
                cx,
            );
        });
        remote_port_input.update(cx, |state, cx| {
            state.set_value(settings.remote_management.port.to_string(), window, cx);
        });

        let search_subscription = {
            let input = search_input.clone();
            cx.subscribe_in(
                &search_input,
                window,
                move |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.search_query = input.read(cx).value();
                        cx.notify();
                    }
                },
            )
        };
        let directory_subscription = {
            let input = directory_input.clone();
            cx.subscribe_in(
                &directory_input,
                window,
                move |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.directory_draft = input.read(cx).value();
                        this.directory_dirty = true;
                        // A newer edit supersedes any save acknowledgement.
                        this.directory_save_pending = None;
                        cx.notify();
                    }
                },
            )
        };

        let show_onboarding = !settings.onboarding_completed;
        let mut view = Self {
            settings,
            tasks,
            schedules,
            phase4_settings,
            update,
            remote,
            show_onboarding,
            speeds,
            total_speed_bps,
            demo_tasks,
            hidden_demo_tasks: Vec::new(),
            storage_ready,
            destination: NavigationDestination::AllDownloads,
            selected_task: None,
            search_query: SharedString::default(),
            show_add_dialog: false,
            dialog_error: None,
            adding_source: None,
            notice,
            error,
            directory_draft: directory.into(),
            directory_dirty: false,
            directory_save_pending: None,
            search_input,
            source_input,
            destination_input,
            filename_input,
            directory_input,
            backup_input,
            diagnostics_input,
            remote_address_input,
            remote_port_input,
            restore_confirmation: None,
            commands,
            _subscriptions: vec![search_subscription, directory_subscription],
            _snapshot_task: None,
        };
        apply_theme(
            view.settings.theme,
            system_appearance_is_dark(window.appearance()),
            Some(&mut *window),
            cx,
        );
        cx.set_reduce_motion(view.settings.reduce_motion);

        if let Some(mut receiver) = snapshots {
            view._snapshot_task = Some(cx.spawn_in(window, async move |this, cx| {
                while receiver.changed().await.is_ok() {
                    let snapshot = receiver.borrow_and_update().clone();
                    let updated = this.update_in(cx, |this, window, cx| {
                        this.apply_snapshot(snapshot);
                        this.sync_directory_input(window, cx);
                        apply_theme(
                            this.settings.theme,
                            system_appearance_is_dark(window.appearance()),
                            Some(&mut *window),
                            cx,
                        );
                        cx.set_reduce_motion(this.settings.reduce_motion);
                        cx.notify();
                    });
                    if updated.is_err() {
                        break;
                    }
                }
            }));
        }
        view
    }

    pub fn apply_snapshot(&mut self, snapshot: UiSnapshot) {
        match directory_save_outcome(self.directory_save_pending, &snapshot) {
            Some(true) => {
                self.directory_save_pending = None;
                self.directory_dirty = false;
            }
            Some(false) => {
                self.directory_save_pending = None;
                // Keep the draft dirty so a failed save cannot erase it.
                self.directory_dirty = true;
                self.notice = None;
            }
            None => {}
        }

        self.settings = snapshot.settings;
        self.tasks = snapshot.tasks;
        if let Some(source) = self.adding_source.as_ref() {
            if self.tasks.iter().any(|task| task.source_uri == *source) {
                self.adding_source = None;
                self.show_add_dialog = false;
                self.dialog_error = None;
                self.notice = Some("Download accepted and initialized.".to_owned());
            } else if let Some(error) = snapshot.error.as_ref() {
                self.adding_source = None;
                self.dialog_error = Some(error.clone());
            }
        }
        self.schedules = snapshot.schedules;
        self.phase4_settings = snapshot.phase4_settings;
        self.update = snapshot.update;
        self.remote = snapshot.remote;
        if self.settings.onboarding_completed {
            self.show_onboarding = false;
        }
        self.speeds = snapshot.speeds;
        self.total_speed_bps = snapshot.total_speed_bps;
        self.demo_tasks = snapshot.demo_tasks;
        self.storage_ready = snapshot.storage_ready;
        self.error = snapshot.error;
        if snapshot.notice.is_some() {
            self.notice = snapshot.notice;
        }
        if !self.directory_dirty {
            self.directory_draft = self
                .settings
                .default_directory
                .to_string_lossy()
                .into_owned()
                .into();
        }
        if self.selected_task.is_some_and(|id| {
            !self.tasks.iter().any(|task| task.id == id)
                && !self.demo_tasks.iter().any(|task| task.id == id)
        }) {
            self.selected_task = None;
        }
    }

    fn sync_directory_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.directory_dirty {
            return;
        }
        let directory = self
            .settings
            .default_directory
            .to_string_lossy()
            .into_owned();
        let input = self.directory_input.clone();
        input.update(cx, |state, cx| {
            state.set_value(directory, window, cx);
        });
    }

    pub fn visible_tasks(&self) -> Vec<(&DownloadTask, TaskOrigin)> {
        let query = self.search_query.to_string().to_lowercase();
        let mut tasks: Vec<_> = self
            .demo_tasks
            .iter()
            .filter(|task| !self.hidden_demo_tasks.contains(&task.id))
            .map(|task| (task, TaskOrigin::Demo))
            .chain(self.tasks.iter().map(|task| (task, TaskOrigin::Persisted)))
            .filter(|(task, _)| self.matches_destination(task))
            .filter(|(task, _)| {
                query.is_empty()
                    || task.filename.to_lowercase().contains(&query)
                    || task.source_uri.to_lowercase().contains(&query)
                    || task
                        .destination
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&query)
            })
            .collect();
        tasks.sort_by_key(|(task, _)| std::cmp::Reverse(task.updated_at));
        tasks
    }

    fn matches_destination(&self, task: &DownloadTask) -> bool {
        match self.destination {
            NavigationDestination::Overview | NavigationDestination::AllDownloads => true,
            NavigationDestination::HttpDownloads => matches!(
                task.protocol,
                DownloadProtocol::Http | DownloadProtocol::Https
            ),
            NavigationDestination::Torrents => task.protocol == DownloadProtocol::BitTorrent,
            NavigationDestination::Active => task.status.is_active(),
            NavigationDestination::Queued => task.status.is_queued(),
            NavigationDestination::Completed => {
                task.status == nexus_core::DownloadStatus::Completed
            }
            NavigationDestination::History => task.status.is_terminal(),
            NavigationDestination::Settings => false,
        }
    }

    pub(crate) fn overview_statistics(&self) -> nexus_core::DownloadStatistics {
        calculate_statistics_from(
            self.demo_tasks
                .iter()
                .filter(|task| !self.hidden_demo_tasks.contains(&task.id))
                .chain(self.tasks.iter()),
        )
    }

    pub(crate) fn persist_settings(&mut self) {
        let _ = self.try_persist_settings();
    }

    pub(crate) fn save_phase4_settings(&mut self) {
        let settings = self.phase4_settings.clone();
        if !self
            .commands
            .send(UiCommand::SavePhase4Settings { settings })
        {
            self.error = Some("The Phase 4 settings service is unavailable.".to_owned());
        }
    }

    pub(crate) fn complete_onboarding(&mut self) {
        if self.commands.send(UiCommand::CompleteOnboarding) {
            self.show_onboarding = false;
            self.notice =
                Some("Setup complete. You can change these choices in Settings.".to_owned());
        } else {
            self.error = Some("The settings service is unavailable.".to_owned());
        }
    }

    pub(crate) fn check_for_updates(&mut self) {
        self.update.kind = UpdateStatusKind::Checking;
        self.update.message = "Checking signed release metadata…".to_owned();
        self.update.offer = None;
        if !self.commands.send(UiCommand::CheckForUpdates) {
            self.update.kind = UpdateStatusKind::Failed;
            self.update.message = "The update service is unavailable.".to_owned();
            self.error = Some(self.update.message.clone());
        }
    }

    pub(crate) fn download_verified_update(&mut self, asset_name: String) {
        if self.update.offer.is_none() {
            self.error = Some("Check and review a signed update first.".to_owned());
            return;
        }
        self.update.kind = UpdateStatusKind::Downloading;
        self.update.message = "Downloading and verifying the selected package…".to_owned();
        if !self
            .commands
            .send(UiCommand::DownloadVerifiedUpdate { asset_name })
        {
            self.update.kind = UpdateStatusKind::Failed;
            self.update.message = "The update service is unavailable.".to_owned();
            self.error = Some(self.update.message.clone());
        }
    }

    pub(crate) fn create_backup(&mut self, path: PathBuf) {
        if self.commands.send(UiCommand::CreateBackup { path }) {
            self.notice = Some("Creating a consistent SQLite backup…".to_owned());
        } else {
            self.error = Some("The storage service is unavailable.".to_owned());
        }
    }

    pub(crate) fn restore_backup(&mut self, path: PathBuf) {
        if self.restore_confirmation.as_ref() != Some(&path) {
            self.restore_confirmation = Some(path);
            self.notice = Some(
                "Restore replaces local SQLite data. Click Restore again to confirm.".to_owned(),
            );
            return;
        }
        self.restore_confirmation = None;
        if self.commands.send(UiCommand::RestoreBackup { path }) {
            self.notice =
                Some("Restore requested. Active transfers will be paused first.".to_owned());
        } else {
            self.error = Some("The storage service is unavailable.".to_owned());
        }
    }

    pub(crate) fn export_diagnostics(&mut self, path: PathBuf) {
        if self.commands.send(UiCommand::ExportDiagnostics { path }) {
            self.notice = Some("Exporting redacted diagnostics…".to_owned());
        } else {
            self.error = Some("The diagnostics service is unavailable.".to_owned());
        }
    }

    pub(crate) fn set_schedule_enabled(&mut self, id: Uuid, enabled: bool) {
        let Some(index) = self.schedules.iter().position(|schedule| schedule.id == id) else {
            return;
        };
        let mut updated = self.schedules[index].clone();
        updated.enabled = enabled;
        if self
            .commands
            .send(UiCommand::UpdateSchedule(Box::new(updated.clone())))
        {
            self.schedules[index] = updated;
        } else {
            self.error = Some("The schedule service is unavailable.".to_owned());
        }
    }

    fn try_persist_settings(&mut self) -> bool {
        let settings = self.settings.clone();
        self.try_persist_settings_value(settings, None)
    }

    fn try_persist_settings_value(
        &mut self,
        settings: UserSettings,
        request_id: Option<Uuid>,
    ) -> bool {
        if self.commands.send(UiCommand::SaveSettings {
            settings: Box::new(settings),
            request_id,
        }) {
            true
        } else {
            self.error = Some("The settings service is unavailable.".to_owned());
            false
        }
    }

    pub(crate) fn navigate(&mut self, destination: NavigationDestination, cx: &mut Context<Self>) {
        self.destination = destination;
        self.selected_task = None;
        cx.notify();
    }

    pub(crate) fn open_add_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let destination = self
            .settings
            .default_directory
            .to_string_lossy()
            .into_owned();
        self.destination_input.update(cx, |state, cx| {
            state.set_value(destination, window, cx);
        });
        self.show_add_dialog = true;
        self.dialog_error = None;
        self.notice = None;
        cx.notify();
    }

    pub(crate) fn close_add_dialog(&mut self, cx: &mut Context<Self>) {
        if self.adding_source.is_some() {
            return;
        }
        self.show_add_dialog = false;
        self.dialog_error = None;
        cx.notify();
    }

    pub(crate) fn confirm_add(&mut self, cx: &mut Context<Self>) {
        let source = self.source_input.read(cx).value().to_string();
        let source = source.trim();
        let Some(protocol) = DownloadProtocol::from_source_uri(source) else {
            self.dialog_error = Some("Enter a valid HTTP, HTTPS, or magnet source.".to_owned());
            cx.notify();
            return;
        };
        let entered_destination = self.destination_input.read(cx).value().to_string();
        let destination = if entered_destination.trim().is_empty() {
            self.settings.default_directory.clone()
        } else {
            PathBuf::from(entered_destination.trim())
        };
        if destination.as_os_str().is_empty() {
            self.dialog_error = Some("Choose a destination folder.".to_owned());
            cx.notify();
            return;
        }
        let entered_filename = self.filename_input.read(cx).value().to_string();
        let filename = if entered_filename.trim().is_empty() {
            if matches!(protocol, DownloadProtocol::Http | DownloadProtocol::Https) {
                // The engine names the file from Content-Disposition, then
                // the URL, during probing.
                "download".to_owned()
            } else {
                fallback_filename(source)
            }
        } else {
            entered_filename.trim().to_owned()
        };
        let task = match DownloadTask::new(filename, source, protocol, destination) {
            Ok(task) => task,
            Err(error) => {
                self.dialog_error = Some(validation_message(error));
                cx.notify();
                return;
            }
        };
        if !self.commands.send(UiCommand::CreateTask(Box::new(task))) {
            self.dialog_error = Some("The storage service is unavailable.".to_owned());
            cx.notify();
            return;
        }
        self.adding_source = Some(source.to_owned());
        self.dialog_error = None;
        self.notice = Some("Resolving source metadata and preparing the download…".to_owned());
        cx.notify();
    }

    pub(crate) fn pause_task(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.commands.send(UiCommand::PauseTask(id)) {
            self.notice = Some("Pausing download…".to_owned());
        } else {
            self.error = Some("The download service is unavailable.".to_owned());
        }
        cx.notify();
    }

    pub(crate) fn resume_task(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.commands.send(UiCommand::ResumeTask(id)) {
            self.notice = Some("Resuming download…".to_owned());
        } else {
            self.error = Some("The download service is unavailable.".to_owned());
        }
        cx.notify();
    }

    pub(crate) fn cancel_task(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.commands.send(UiCommand::CancelTask(id)) {
            self.notice = Some("Cancelling download…".to_owned());
        } else {
            self.error = Some("The download service is unavailable.".to_owned());
        }
        cx.notify();
    }

    pub(crate) fn retry_task(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.commands.send(UiCommand::RetryTask(id)) {
            self.notice = Some("Retrying download…".to_owned());
        } else {
            self.error = Some("The download service is unavailable.".to_owned());
        }
        cx.notify();
    }

    pub(crate) fn remove_selected(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_task else {
            return;
        };
        let is_demo = self.demo_tasks.iter().any(|task| task.id == id);
        if is_demo {
            if !self.hidden_demo_tasks.contains(&id) {
                self.hidden_demo_tasks.push(id);
            }
            self.notice = Some("Demo record hidden from this view.".to_owned());
        } else if self.commands.send(UiCommand::DeleteTask(id)) {
            self.tasks.retain(|task| task.id != id);
            self.notice = Some("Saved metadata removed; files were not changed.".to_owned());
        } else {
            self.error = Some("The storage service is unavailable.".to_owned());
        }
        self.selected_task = None;
        cx.notify();
    }

    pub(crate) fn set_theme(
        &mut self,
        preference: nexus_core::ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.theme = preference;
        apply_theme(
            preference,
            system_appearance_is_dark(window.appearance()),
            Some(&mut *window),
            cx,
        );
        self.persist_settings();
        cx.notify();
    }

    pub(crate) fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preference = if cx.theme().is_dark() {
            nexus_core::ThemePreference::Light
        } else {
            nexus_core::ThemePreference::Dark
        };
        self.set_theme(preference, window, cx);
    }

    pub(crate) fn save_remote_settings(&mut self, cx: &mut Context<Self>) {
        let address = self.remote_address_input.read(cx).value().trim().to_owned();
        let port_text = self.remote_port_input.read(cx).value();
        let port = match port_text.trim().parse::<u16>() {
            Ok(port) => port,
            Err(_) => {
                self.error =
                    Some("Remote management port must be a number from 0 to 65535.".to_owned());
                cx.notify();
                return;
            }
        };
        let mut next = self.settings.clone();
        next.remote_management.listen_address = address;
        next.remote_management.port = port;
        next.remote_management.allow_non_loopback = false;
        if let Err(error) = next.validate() {
            self.error = Some(error.to_string());
            cx.notify();
            return;
        }
        if self.try_persist_settings_value(next, None) {
            self.notice = Some("Remote management settings saved.".to_owned());
        }
        cx.notify();
    }

    pub(crate) fn save_directory(&mut self, cx: &mut Context<Self>) {
        let previous_settings = self.settings.clone();
        let next_settings = UserSettings {
            default_directory: PathBuf::from(self.directory_draft.to_string()),
            ..previous_settings.clone()
        };
        if let Err(error) = next_settings.validate() {
            self.directory_dirty = true;
            self.directory_save_pending = None;
            self.error = Some(error.to_string());
            self.notice = None;
        } else {
            // Keep subsequent preference saves from replacing this queued
            // directory value. The dirty draft still waits for the worker's
            // correlated result before the input is synchronized.
            self.settings = next_settings.clone();
            let request_id = Uuid::new_v4();
            self.directory_save_pending = Some(request_id);
            self.directory_dirty = true;
            self.notice = Some("Saving settings…".to_owned());
            if !self.try_persist_settings_value(next_settings, Some(request_id)) {
                self.settings = previous_settings;
                self.directory_save_pending = None;
                self.directory_dirty = true;
                self.notice = None;
            }
        }
        cx.notify();
    }

    fn selected_saved_task(&self) -> Option<DownloadTask> {
        let id = self.selected_task?;
        self.tasks.iter().find(|task| task.id == id).cloned()
    }

    pub(crate) fn pause_selected_action(
        &mut self,
        _: &PauseSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_focused_input(cx) {
            cx.propagate();
            return;
        }
        if let Some(task) = self.selected_saved_task()
            && matches!(
                task.status,
                DownloadStatus::Pending
                    | DownloadStatus::Queued
                    | DownloadStatus::Initializing
                    | DownloadStatus::Downloading
            )
        {
            self.pause_task(task.id, cx);
        }
    }

    pub(crate) fn resume_selected_action(
        &mut self,
        _: &ResumeSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_focused_input(cx) {
            cx.propagate();
            return;
        }
        if let Some(task) = self.selected_saved_task()
            && matches!(task.status, DownloadStatus::Paused | DownloadStatus::Failed)
        {
            self.resume_task(task.id, cx);
        }
    }

    pub(crate) fn retry_selected_action(
        &mut self,
        _: &RetrySelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_focused_input(cx) {
            cx.propagate();
            return;
        }
        if let Some(task) = self.selected_saved_task()
            && task.status == DownloadStatus::Failed
        {
            self.retry_task(task.id, cx);
        }
    }

    pub(crate) fn remove_download_action(
        &mut self,
        _: &RemoveDownload,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remove_selected(cx);
    }
}

/// Return `Some(true)` only for the worker result belonging to the pending
/// write. A stale snapshot must never make a newer draft look saved.
fn directory_save_outcome(pending_request: Option<Uuid>, snapshot: &UiSnapshot) -> Option<bool> {
    let request_id = pending_request?;
    let result = snapshot.settings_save.as_ref()?;
    (result.request_id == request_id).then_some(result.succeeded && snapshot.error.is_none())
}

fn fallback_filename(source: &str) -> String {
    let without_query = source.split(['?', '#']).next().unwrap_or(source);
    without_query
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && !name.contains("magnet:"))
        .unwrap_or("Untitled download")
        .to_owned()
}

fn validation_message(error: TaskValidationError) -> String {
    match error {
        TaskValidationError::EmptyFilename => "Enter a filename.".to_owned(),
        TaskValidationError::EmptySource => "Enter a source URI.".to_owned(),
        TaskValidationError::EmptyDestination => "Choose a destination folder.".to_owned(),
        TaskValidationError::ProtocolMismatch => "The source and protocol do not match.".to_owned(),
        TaskValidationError::InvalidProgress => "Invalid download progress.".to_owned(),
    }
}

impl Render for NexusView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyElement = match self.destination {
            NavigationDestination::Overview => self.render_overview(cx).into_any_element(),
            NavigationDestination::Settings => self.render_settings(cx).into_any_element(),
            _ => self.render_download_screen(cx).into_any_element(),
        };
        let sidebar = self.render_sidebar(cx).into_any_element();
        let toolbar = self.render_toolbar(cx).into_any_element();
        let status = self.render_status(cx).into_any_element();
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let mut root = h_flex()
            .size_full()
            .bg(crate::theme::material_panel(palette.background))
            .text_color(palette.text)
            .child(sidebar)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(toolbar)
                    .child(
                        div()
                            .id("main-content")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(content),
                    )
                    .child(status),
            )
            .on_action(cx.listener(Self::pause_selected_action))
            .on_action(cx.listener(Self::resume_selected_action))
            .on_action(cx.listener(Self::retry_selected_action))
            .on_action(cx.listener(Self::remove_download_action));
        if self.show_add_dialog {
            let dialog = self.render_add_dialog(cx).into_any_element();
            root = root.child(dialog);
        }
        if self.show_onboarding {
            let dialog = self.render_onboarding(cx).into_any_element();
            root = root.child(dialog);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{directory_save_outcome, fallback_filename, validation_message};
    use crate::state::{SettingsSaveResult, UiSnapshot};
    use nexus_core::TaskValidationError;
    use uuid::Uuid;

    fn snapshot_with_result(request_id: Uuid, succeeded: bool) -> UiSnapshot {
        let mut snapshot = UiSnapshot::demo();
        snapshot.settings_save = Some(SettingsSaveResult {
            request_id,
            succeeded,
        });
        snapshot
    }

    #[test]
    fn stale_save_result_does_not_acknowledge_pending_draft() {
        let pending = Uuid::new_v4();
        let snapshot = snapshot_with_result(Uuid::new_v4(), true);
        assert_eq!(directory_save_outcome(Some(pending), &snapshot), None);
    }

    #[test]
    fn matching_save_result_distinguishes_success_and_failure() {
        let request_id = Uuid::new_v4();
        let mut success = snapshot_with_result(request_id, true);
        assert_eq!(
            directory_save_outcome(Some(request_id), &success),
            Some(true)
        );
        success.error = Some("write failed".to_owned());
        assert_eq!(
            directory_save_outcome(Some(request_id), &success),
            Some(false)
        );
        let failure = snapshot_with_result(request_id, false);
        assert_eq!(
            directory_save_outcome(Some(request_id), &failure),
            Some(false)
        );
        assert_eq!(directory_save_outcome(None, &failure), None);
    }

    #[test]
    fn fallback_filenames_are_stable_and_nonempty() {
        assert_eq!(
            fallback_filename("https://example.com/archive.zip?download=1"),
            "archive.zip"
        );
        assert_eq!(
            fallback_filename("https://example.com/"),
            "Untitled download"
        );
        assert_eq!(
            fallback_filename("magnet:?xt=urn:btih:abcdef"),
            "Untitled download"
        );
    }

    #[test]
    fn validation_messages_are_user_facing() {
        assert_eq!(
            validation_message(TaskValidationError::EmptyFilename),
            "Enter a filename."
        );
    }
}
