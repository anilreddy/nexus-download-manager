use crate::{
    components::{empty_state, format_speed},
    state::NexusView,
    theme::NexusPalette,
};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{Context, Hsla, IntoElement, ParentElement as _, Styled as _, div, px};
use nexus_core::calculate_statistics_from;

impl NexusView {
    pub(crate) fn render_download_screen(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let title = self.destination.label();
        let tasks = self.visible_tasks();
        let statistics = calculate_statistics_from(tasks.iter().map(|(task, _)| *task));
        let mut page = v_flex().size_full().p_3().gap_2();
        page = page.child(
            h_flex()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .child(div().text_sm().font_bold().child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child("Live downloads, queued work and saved records."),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(format!("{} records", tasks.len())),
                ),
        );
        page = page.child(
            h_flex()
                .gap_2()
                .child(summary_metric(
                    "Records",
                    statistics.total_tasks.to_string(),
                    "in this view",
                    palette.accent,
                    palette,
                ))
                .child(summary_metric(
                    "Active",
                    statistics.active_tasks.to_string(),
                    "initializing + downloading",
                    palette.success,
                    palette,
                ))
                .child(summary_metric(
                    "Completed",
                    statistics.completed_tasks.to_string(),
                    "finished metadata",
                    palette.success,
                    palette,
                ))
                .child(summary_metric(
                    "Engine down",
                    format_speed(self.total_speed_bps),
                    "live snapshot",
                    palette.accent,
                    palette,
                )),
        );
        page = page.child(
            div()
                .text_xs()
                .text_color(palette.text_muted)
                .child("DEMO rows are representative samples. SAVED rows are real downloads."),
        );
        if tasks.is_empty() {
            page = page.child(empty_state(
                "Nothing matches this view",
                "Try another filter or clear the search field above.",
                palette,
            ));
        } else {
            page = page.child(download_table_header(palette));
            for (task, origin) in tasks {
                page = page.child(self.render_download_row(task, origin, cx));
            }
        }
        page
    }
}

fn summary_metric(
    label: &'static str,
    value: String,
    detail: &'static str,
    accent: Hsla,
    palette: NexusPalette,
) -> impl IntoElement + use<> {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .p_2()
        .rounded(px(4.))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(div().text_xs().text_color(palette.text_muted).child(label))
        .child(div().text_sm().font_bold().text_color(accent).child(value))
        .child(
            div()
                .text_xs()
                .text_color(palette.text_muted)
                .truncate()
                .child(detail),
        )
}

fn download_table_header(palette: NexusPalette) -> impl IntoElement + use<> {
    h_flex()
        .w_full()
        .p_2()
        .items_center()
        .gap_2()
        .rounded(px(4.))
        .border_1()
        .border_color(palette.border)
        .bg(crate::theme::material_panel(palette.sidebar))
        .child(div().size_6())
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(palette.text_muted)
                .child("Name"),
        )
        .child(
            div()
                .w(px(64.))
                .text_xs()
                .text_color(palette.text_muted)
                .child("Protocol"),
        )
        .child(
            div()
                .w(px(88.))
                .text_xs()
                .text_color(palette.text_muted)
                .child("Status"),
        )
        .child(
            div()
                .w(px(96.))
                .text_xs()
                .text_color(palette.text_muted)
                .child("Size"),
        )
        .child(
            div()
                .w(px(150.))
                .text_xs()
                .text_color(palette.text_muted)
                .child("Progress / speed"),
        )
        .child(
            div()
                .w(px(120.))
                .text_xs()
                .text_color(palette.text_muted)
                .child("Actions"),
        )
}
