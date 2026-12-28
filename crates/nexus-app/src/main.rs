extern crate gpui_kit as gpui;

mod app;
mod engines;
mod notifications;
mod scheduling;

fn main() -> anyhow::Result<()> {
    app::run()?;
    Ok(())
}
