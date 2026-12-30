//! NEXUS native GPUI Kit presentation layer.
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
    NexusView, RemoteConnectionState, RemoteConnectionStatus, SettingsSaveResult, UiCommand,
    UiCommandSink, UiSnapshot,
};
