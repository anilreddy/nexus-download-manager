extern crate gpui_kit as gpui;

mod app;
mod browser;
mod engines;
mod notifications;
mod remote;
mod scheduling;

fn main() -> anyhow::Result<()> {
    app::run()?;
    Ok(())
}
