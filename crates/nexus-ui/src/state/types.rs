use gpui_kit::component::IconName;
use nexus_core::{DownloadTask, ThemePreference, UserSettings};
use uuid::Uuid;

gpui_kit::actions!(nexus_ui, [RemoveDownload]);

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
    SaveSettings {
        settings: UserSettings,
        /// Correlates a directory save with its worker acknowledgement. Other
        /// settings changes do not need to block on a snapshot.
        request_id: Option<Uuid>,
    },
    CreateTask(DownloadTask),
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

/// A complete, serializable-at-the-boundary snapshot for the desktop view.
#[derive(Clone, Debug)]
pub struct UiSnapshot {
    pub settings: UserSettings,
    pub tasks: Vec<DownloadTask>,
    pub demo_tasks: Vec<DownloadTask>,
    pub storage_ready: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub settings_save: Option<SettingsSaveResult>,
}

impl UiSnapshot {
    pub fn demo() -> Self {
        Self {
            settings: UserSettings::default(),
            tasks: Vec::new(),
            demo_tasks: super::demo::demo_tasks(),
            storage_ready: false,
            error: None,
            notice: None,
            settings_save: None,
        }
    }

    pub fn loaded(settings: UserSettings, tasks: Vec<DownloadTask>) -> Self {
        Self {
            settings,
            tasks,
            demo_tasks: super::demo::demo_tasks(),
            storage_ready: true,
            error: None,
            notice: None,
            settings_save: None,
        }
    }

    pub fn failure(settings: UserSettings, message: impl Into<String>) -> Self {
        Self {
            settings,
            tasks: Vec::new(),
            demo_tasks: super::demo::demo_tasks(),
            storage_ready: false,
            error: Some(message.into()),
            notice: None,
            settings_save: None,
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
