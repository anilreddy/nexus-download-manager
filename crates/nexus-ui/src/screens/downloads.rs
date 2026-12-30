use crate::{
    components::{empty_state, format_bytes, format_speed},
    state::NexusView,
    theme::NexusPalette,
};
use gpui_kit::component::{
    ActiveTheme as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{Context, IntoElement, ParentElement as _, Styled as _, div, px};

impl NexusView {
    pub(crate) fn render_download_screen(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let title = self.destination.label();
        let tasks = self.visible_tasks();
        let mut page = v_flex().w_full().p_3().gap_2();

        page = page.child(
            h_flex()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .gap_0()
                        .child(div().text_sm().font_bold().child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child(format!("{} downloads in this view", tasks.len())),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.accent)
                        .child(format!("↓ {}", format_speed(self.total_speed_bps))),
                ),
        );

        if tasks.is_empty() {
            page = page.child(
                v_flex()
                    .flex_1()
                    .min_h(px(220.))
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(empty_state(
                        "Your download list is clear",
                        "Add an HTTP/HTTPS URL or a BitTorrent magnet link to get started.",
                        palette,
                    ))
                    .child(
                        Button::new("empty-add-download")
                            .primary()
                            .icon(gpui_kit::component::IconName::Plus)
                            .label("Add download")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_add_dialog(window, cx);
                            })),
                    ),
            );
        } else {
            page = page.child(download_table_header(palette));
            for (task, origin) in tasks {
                page = page.child(self.render_download_row(task, origin, cx));
            }
        }

        page.child(self.render_details_panel(palette))
    }

    fn render_details_panel(&self, palette: NexusPalette) -> impl IntoElement + use<> {
        let selected = self.selected_task.and_then(|id| {
            self.tasks
                .iter()
                .find(|task| task.id == id)
                .or_else(|| self.demo_tasks.iter().find(|task| task.id == id))
        });

        let mut panel = v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded(px(6.))
            .border_1()
            .border_color(palette.border)
            .bg(crate::theme::material_panel(palette.surface));

        panel = panel.child(
            h_flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .font_bold()
                        .text_sm()
                        .child("Download details"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("GENERAL"),
                ),
        );

        if let Some(task) = selected {
            panel = panel.child(detail_line("File", task.filename.clone(), palette));
            panel = panel.child(detail_line("Source", task.source_uri.clone(), palette));
            panel = panel.child(detail_line(
                "Destination",
                task.destination.to_string_lossy().into_owned(),
                palette,
            ));
            panel = panel.child(
                h_flex()
                    .gap_3()
                    .child(detail_value(
                        "Status",
                        task.status.label().to_string(),
                        palette,
                    ))
                    .child(detail_value(
                        "Progress",
                        format!(
                            "{}% · {} / {}",
                            task.progress_percent(),
                            format_bytes(task.downloaded_bytes),
                            format_bytes(task.total_size)
                        ),
                        palette,
                    ))
                    .child(detail_value(
                        "Protocol",
                        task.protocol.label().to_string(),
                        palette,
                    )),
            );
            if let Some(final_url) = task.resume.final_url.as_ref() {
                panel = panel.child(detail_line("Final URL", final_url.clone(), palette));
            }
            if !task.resume.segments.is_empty() {
                let active = task
                    .resume
                    .segments
                    .iter()
                    .filter(|segment| segment.worker_id.is_some() && !segment.is_complete())
                    .count();
                let server_limit = task
                    .resume
                    .server_connection_limit
                    .map(|limit| format!("server limit {limit}"))
                    .unwrap_or_else(|| "server limit auto".to_owned());
                panel = panel.child(
                    h_flex()
                        .gap_3()
                        .child(detail_value(
                            "Connections",
                            format!("{active} active · {server_limit}"),
                            palette,
                        ))
                        .child(detail_value(
                            "Segments",
                            format!("{} range(s)", task.resume.segments.len()),
                            palette,
                        )),
                );
                let mut map = h_flex().gap_1().h(px(12.));
                for segment in &task.resume.segments {
                    let color = if segment.is_complete() {
                        palette.success
                    } else if segment.worker_id.is_some() {
                        palette.accent
                    } else if segment.retry_count > 0 {
                        palette.warning
                    } else {
                        palette.border
                    };
                    map = map.child(div().flex_1().h_full().rounded(px(2.)).bg(color));
                }
                panel = panel.child(map);
                for segment in &task.resume.segments {
                    let state = if segment.is_complete() {
                        "completed"
                    } else if segment.worker_id.is_some() {
                        "active"
                    } else if segment.retry_count > 0 {
                        "retry pending"
                    } else {
                        "pending"
                    };
                    let worker = segment
                        .worker_id
                        .map(|id| format!("worker {id}"))
                        .unwrap_or_else(|| "unassigned".to_owned());
                    panel = panel.child(detail_line(
                        "Range",
                        format!(
                            "{}–{} · {}/{} · {state} · {worker} · {} · retries {}",
                            segment.start,
                            segment.end,
                            segment.downloaded_bytes,
                            segment.len(),
                            format_speed(segment.speed_bps),
                            segment.retry_count
                        ),
                        palette,
                    ));
                }
            }
        } else {
            panel = panel.child(div().text_xs().text_color(palette.text_muted).child(
                "Select a download to inspect its source, destination, status and progress.",
            ));
        }
        panel
    }
}

fn detail_line(
    label: &'static str,
    value: String,
    palette: NexusPalette,
) -> impl IntoElement + use<> {
    h_flex()
        .gap_2()
        .items_start()
        .child(
            div()
                .w(px(84.))
                .text_xs()
                .text_color(palette.text_muted)
                .child(label),
        )
        .child(div().flex_1().min_w_0().text_xs().truncate().child(value))
}

fn detail_value(
    label: &'static str,
    value: String,
    palette: NexusPalette,
) -> impl IntoElement + use<> {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(div().text_xs().text_color(palette.text_muted).child(label))
        .child(div().text_xs().truncate().child(value))
}

fn download_table_header(palette: NexusPalette) -> impl IntoElement + use<> {
    v_flex()
        .w_full()
        .p_2()
        .gap_2()
        .rounded(px(4.))
        .border_1()
        .border_color(palette.border)
        .bg(crate::theme::material_panel(palette.sidebar))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .child(div().size_6())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("Name"),
                )
                .child(
                    div()
                        .w(px(56.))
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("Protocol"),
                )
                .child(
                    div()
                        .w(px(80.))
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("Status"),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(88.))
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("Size"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(100.))
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("Progress / speed"),
                )
                .child(
                    h_flex().flex_1().min_w_0().justify_end().child(
                        div()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child("Actions"),
                    ),
                ),
        )
}
