use crate::{
    components::{empty_state, format_bytes, format_speed},
    state::NexusView,
    theme::NexusPalette,
};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{Context, Hsla, IntoElement, ParentElement as _, Styled as _, div, px};

impl NexusView {
    pub(crate) fn render_overview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let statistics = self.overview_statistics();
        let mut page = v_flex().w_full().p_3().gap_2();
        page = page.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    v_flex()
                        .flex_1()
                        .child(div().font_bold().child("Overview"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child("A calm view of your download workspace."),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.accent)
                        .child("DEMO + SAVED DATA"),
                ),
        );
        page = page.child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(self.stat_card(
                    "Total downloads",
                    statistics.total_tasks.to_string(),
                    "demo + saved",
                    palette.accent,
                ))
                .child(self.stat_card(
                    "Active tasks",
                    statistics.active_tasks.to_string(),
                    "initializing + downloading",
                    palette.success,
                ))
                .child(self.stat_card(
                    "Queued tasks",
                    statistics.queued_tasks.to_string(),
                    "pending + queued",
                    palette.warning,
                ))
                .child(self.stat_card(
                    "Completed",
                    statistics.completed_tasks.to_string(),
                    "finished metadata",
                    palette.success,
                ))
                .child(self.stat_card(
                    "Current speed",
                    format_speed(self.total_speed_bps),
                    "live engine throughput",
                    palette.accent,
                )),
        );
        page = page.child(self.render_activity_chart(palette));
        page = page.child(self.render_recent_downloads(cx));
        page
    }

    fn stat_card(
        &self,
        title: &'static str,
        value: String,
        detail: &'static str,
        accent: Hsla,
    ) -> impl IntoElement + use<> {
        v_flex()
            .flex_1()
            .min_w(px(140.))
            .gap_1()
            .p_2()
            .rounded(px(4.))
            .border_1()
            .border_color(accent.alpha(0.45))
            .bg(accent.alpha(0.06))
            .child(div().text_xs().truncate().child(title))
            .child(div().font_bold().truncate().child(value))
            .child(div().text_xs().truncate().child(detail))
    }

    fn render_activity_chart(&self, palette: NexusPalette) -> impl IntoElement + use<> {
        // Fixed sample values make the visualization explicitly non-live.
        let values = [18_u32, 32, 45, 38, 64, 52, 76];
        let labels = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let mut bars = h_flex().gap_2().h(px(96.)).items_end();
        for (value, label) in values.into_iter().zip(labels) {
            bars = bars.child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .justify_end()
                    .gap_1()
                    .child(
                        div()
                            .w_full()
                            .h(px(value as f32))
                            .rounded(px(2.))
                            .bg(palette.accent),
                    )
                    .child(div().text_xs().text_color(palette.text_muted).child(label)),
            );
        }
        v_flex()
            .gap_1()
            .p_2()
            .rounded(px(4.))
            .border_1()
            .border_color(palette.border)
            .child(
                h_flex()
                    .items_center()
                    .child(div().font_bold().flex_1().child("Download activity"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.warning)
                            .child("MOCK DATA · NO LIVE TRANSFERS"),
                    ),
            )
            .child(bars)
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(format!(
                        "{} transferred · download {} · upload {}",
                        format_bytes(self.overview_statistics().total_bytes),
                        format_speed(self.overview_statistics().download_speed_bps),
                        format_speed(self.overview_statistics().upload_speed_bps)
                    )),
            )
    }

    fn render_recent_downloads(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let tasks = self.visible_tasks();
        let mut section = v_flex().gap_1();
        section = section.child(
            h_flex()
                .items_center()
                .child(div().font_bold().flex_1().child("Recent downloads"))
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("DEMO = sample · SAVED = SQLite metadata"),
                ),
        );
        if tasks.is_empty() {
            section = section.child(empty_state(
                "No downloads to show",
                "Add metadata or clear the current search and filters.",
                palette,
            ));
        } else {
            for (task, origin) in tasks.into_iter().take(4) {
                section = section.child(self.render_download_row(task, origin, cx));
            }
        }
        section
    }
}
