extern crate gpui_kit as gpui;

mod app;
mod engines;

fn main() -> anyhow::Result<()> {
    app::run()?;
    Ok(())
}
