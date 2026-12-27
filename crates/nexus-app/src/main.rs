extern crate gpui_kit as gpui;

mod app;

fn main() -> anyhow::Result<()> {
    app::run()?;
    Ok(())
}
