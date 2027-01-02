//! BloodFlow native GPUI Kit presentation layer.
//!
//! This crate depends on the platform-independent core, never on SQLite or a
//! download engine. Background services communicate through bounded snapshots
//! and commands defined in `state`.

#![forbid(unsafe_code)]

extern crate gpui_kit as gpui;

pub mod components;
pub mod layout;
pub mod screens;
pub mod state;
pub mod theme;

pub use state::{
    NexusView, PauseSelected, RemoteConnectionState, RemoteConnectionStatus, ResumeSelected,
    RetrySelected, SettingsSaveResult, UiCommand, UiCommandSink, UiSnapshot,
};

/// Register application-wide, non-destructive download commands once.
/// Element handlers still decide whether the selected task can perform them.
pub fn init_keyboard(cx: &mut gpui_kit::App) {
    use gpui_kit::KeyBinding;
    use state::{PauseSelected, ResumeSelected, RetrySelected};

    cx.bind_keys([
        KeyBinding::new("alt-p", PauseSelected, None),
        KeyBinding::new("alt-r", ResumeSelected, None),
        KeyBinding::new("alt-t", RetrySelected, None),
    ]);
}
