mod demo;
mod types;
mod view;

pub use demo::demo_tasks;
pub use types::{
    NavigationDestination, NoopCommandSink, PauseSelected, RemoteConnectionState,
    RemoteConnectionStatus, RemoveDownload, ResumeSelected, RetrySelected, SettingsSaveResult,
    TaskOrigin, UiCommand, UiCommandSink, UiSnapshot,
};
pub use view::NexusView;
