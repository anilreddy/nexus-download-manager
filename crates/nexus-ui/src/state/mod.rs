mod demo;
mod types;
mod view;

pub use demo::demo_tasks;
pub use types::{
    NavigationDestination, NoopCommandSink, RemoveDownload, SettingsSaveResult, TaskOrigin,
    UiCommand, UiCommandSink, UiSnapshot,
};
pub use view::NexusView;
