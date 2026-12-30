use gpui_kit::component::IconName;
use nexus_core::{
    DownloadTask, Phase4Settings, Schedule, ThemePreference, UpdateStatus, UserSettings,
};
use std::path::PathBuf;
use uuid::Uuid;

gpui_kit::actions!(
    nexus_ui,
    [RemoveDownload, PauseSelected, ResumeSelected, RetrySelected]
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavigationDestination {
    Overview,
    AllDownloads,
    HttpDownloads,
    Torrents,
    Active,
    Queued,
    Completed,
    History,
    Settings,
}

impl NavigationDestination {
    pub const ALL: [Self; 9] = [
        Self::Overview,
        Self::AllDownloads,
        Self::HttpDownloads,
        Self::Torrents,
        Self::Active,
        Self::Queued,
        Self::Completed,
        Self::History,
        Self::Settings,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::AllDownloads => "All Downloads",
            Self::HttpDownloads => "HTTP Downloads",
            Self::Torrents => "Torrents",
            Self::Active => "Active",
            Self::Queued => "Queued",
            Self::Completed => "Completed",
            Self::History => "History",
            Self::Settings => "Settings",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Overview => IconName::LayoutDashboard,
            Self::AllDownloads => IconName::Folder,
            Self::HttpDownloads => IconName::Globe,
            Self::Torrents => IconName::Network,
            Self::Active => IconName::Play,
            Self::Queued => IconName::Inbox,
            Self::Completed => IconName::Check,
            Self::History => IconName::FileText,
            Self::Settings => IconName::Settings,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskOrigin {
    Demo,
    Persisted,
}

impl TaskOrigin {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Demo => "DEMO",
            Self::Persisted => "SAVED",
        }
    }
}

/// Commands cross the UI/background boundary through a bounded channel. The
/// UI never waits for SQLite while rendering or handling a click.
#[derive(Clone, Debug)]
pub enum UiCommand {
    CompleteOnboarding,
    CheckForUpdates,
    DownloadVerifiedUpdate {
        asset_name: String,
    },
    CreateBackup {
        path: PathBuf,
    },
    RestoreBackup {
        path: PathBuf,
    },
    ExportDiagnostics {
        path: PathBuf,
    },
    SaveSettings {
        settings: Box<UserSettings>,
        /// Correlates a directory save with its worker acknowledgement. Other
        /// settings changes do not need to block on a snapshot.
        request_id: Option<Uuid>,
    },
    SavePhase4Settings {
        settings: Phase4Settings,
    },
    UpdateSchedule(Box<Schedule>),
    /// Boxed: a task is ~300 bytes and every other variant is small;
    /// an unboxed variant would make the whole enum that large.
    CreateTask(Box<DownloadTask>),
    TaskCreated(Box<DownloadTask>),
    PauseTask(Uuid),
    ResumeTask(Uuid),
    CancelTask(Uuid),
    /// Reload repository state after an operation submitted by a remote client.
    RefreshTasks,
    RetryTask(Uuid),
    DeleteTask(Uuid),
    Shutdown,
}

pub trait UiCommandSink: Send + Sync {
    /// Return false when the bounded queue is full or the worker has stopped.
    fn send(&self, command: UiCommand) -> bool;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoopCommandSink;

impl UiCommandSink for NoopCommandSink {
    fn send(&self, _command: UiCommand) -> bool {
        true
    }
}

/// The result of one explicitly correlated settings write.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsSaveResult {
    pub request_id: Uuid,
    pub succeeded: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RemoteConnectionState {
    #[default]
    Disabled,
    Starting,
    Running,
    Stopped,
    Error,
}

impl RemoteConnectionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::Starting => "Starting",
            Self::Running => "Running",
            Self::Stopped => "Stopped",
            Self::Error => "Error",
        }
    }
}

/// Non-secret listener status shown by the desktop settings screen. Credentials
/// and connection files are deliberately excluded from UI snapshots.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemoteConnectionStatus {
    pub state: RemoteConnectionState,
    pub listen_address: Option<String>,
    pub dashboard_url: Option<String>,
}

/// A complete, serializable-at-the-boundary snapshot for the desktop view.
#[derive(Clone, Debug)]
pub struct UiSnapshot {
    pub settings: UserSettings,
    pub tasks: Vec<DownloadTask>,
    pub schedules: Vec<Schedule>,
    pub phase4_settings: Phase4Settings,
    pub update: UpdateStatus,
    pub demo_tasks: Vec<DownloadTask>,
    pub storage_ready: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub settings_save: Option<SettingsSaveResult>,
    pub remote: RemoteConnectionStatus,
    /// Live throughput per task, bytes/second (engine-reported).
    pub speeds: std::collections::HashMap<Uuid, u64>,
    /// Sum of live throughput across active tasks.
    pub total_speed_bps: u64,
}

impl UiSnapshot {
    pub fn demo() -> Self {
        Self {
            settings: UserSettings::default(),
            tasks: Vec::new(),
            schedules: Vec::new(),
            phase4_settings: Phase4Settings::default(),
            update: UpdateStatus::default(),
            demo_tasks: super::demo::demo_tasks(),
            storage_ready: false,
            error: None,
            notice: None,
            settings_save: None,
            remote: RemoteConnectionStatus::default(),
            speeds: std::collections::HashMap::new(),
            total_speed_bps: 0,
        }
    }

    pub fn loaded(settings: UserSettings, tasks: Vec<DownloadTask>) -> Self {
        Self {
            settings,
            tasks,
            schedules: Vec::new(),
            phase4_settings: Phase4Settings::default(),
            update: UpdateStatus::default(),
            demo_tasks: super::demo::demo_tasks(),
            storage_ready: true,
            error: None,
            notice: None,
            settings_save: None,
            remote: RemoteConnectionStatus::default(),
            speeds: std::collections::HashMap::new(),
            total_speed_bps: 0,
        }
    }

    pub fn with_phase4(
        mut self,
        schedules: Vec<Schedule>,
        phase4_settings: Phase4Settings,
    ) -> Self {
        self.schedules = schedules;
        self.phase4_settings = phase4_settings;
        self
    }

    pub fn failure(settings: UserSettings, message: impl Into<String>) -> Self {
        Self {
            settings,
            tasks: Vec::new(),
            schedules: Vec::new(),
            phase4_settings: Phase4Settings::default(),
            update: UpdateStatus::default(),
            demo_tasks: super::demo::demo_tasks(),
            storage_ready: false,
            error: Some(message.into()),
            notice: None,
            settings_save: None,
            remote: RemoteConnectionStatus::default(),
            speeds: std::collections::HashMap::new(),
            total_speed_bps: 0,
        }
    }

    pub fn with_notice(mut self, notice: impl Into<String>) -> Self {
        self.notice = Some(notice.into());
        self
    }

    pub fn theme_preference(&self) -> ThemePreference {
        self.settings.theme
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_contains_every_requested_destination() {
        assert_eq!(NavigationDestination::ALL.len(), 9);
        assert_eq!(NavigationDestination::Settings.label(), "Settings");
    }

    #[test]
    fn snapshot_separates_demo_and_saved_records() {
        let snapshot = UiSnapshot::demo();
        assert!(!snapshot.storage_ready);
        assert!(snapshot.tasks.is_empty());
        assert!(!snapshot.demo_tasks.is_empty());
        assert!(
            snapshot
                .demo_tasks
                .iter()
                .all(|task| task.progress_percent() <= 100)
        );
    }
}
