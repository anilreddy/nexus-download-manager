use crate::theme::NexusPalette;
use gpui_kit::component::{IconName, StyledExt as _, v_flex};
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div, px};

/// Shared quiet empty state for filters and an empty saved workspace.
pub fn empty_state(
    title: &'static str,
    message: &'static str,
    palette: NexusPalette,
) -> impl IntoElement + use<> {
    v_flex()
        .size_full()
        .min_h(px(220.))
        .items_center()
        .justify_center()
        .gap_2()
        .p_6()
        .child(div().text_color(palette.accent).child(IconName::Inbox))
        .child(div().font_bold().text_lg().child(title))
        .child(
            div()
                .text_sm()
                .text_color(palette.text_muted)
                .child(message),
        )
}

/// Format a byte count for display without changing the integer domain value.
/// Tenths are calculated with integer arithmetic, including for large files.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1_024 {
        return format!("{bytes} B");
    }
    let mut factor = 1_024_u128;
    let mut unit = 1;
    while unit + 1 < UNITS.len() && u128::from(bytes) >= factor * 1_024 {
        factor *= 1_024;
        unit += 1;
    }
    let tenths = (u128::from(bytes) * 10) / factor;
    format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit])
}

pub fn format_speed(bytes_per_second: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_second))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_without_losing_integer_precision() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1_024), "1.0 KB");
        assert_eq!(format_bytes(1_536), "1.5 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(format_bytes(6 * 1024 * 1024 * 1024), "6.0 GB");
        assert_eq!(format_bytes(1024_u64.pow(4)), "1.0 TB");
        assert_eq!(format_speed(2_048), "2.0 KB/s");
    }
}
