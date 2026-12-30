extern crate gpui_kit as gpui;

mod app;
#[cfg(feature = "blood-engine")]
mod blood_runtime;
mod browser;
mod engines;
mod notifications;
mod remote;
mod rule_application;
mod scheduling;

fn main() -> anyhow::Result<()> {
    app::run()?;
    Ok(())
}
