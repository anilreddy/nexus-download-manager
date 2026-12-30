use super::{format_bytes, format_speed};
use crate::state::{RemoveDownload, TaskOrigin};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _, button::Button, h_flex,
    menu::ContextMenuExt as _, progress::Progress, v_flex,
};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use nexus_core::{DownloadProtocol, DownloadStatus, DownloadTask};

impl crate::state::NexusView {
    pub(crate) fn render_download_row(
        &self,
        task: &DownloadTask,
        origin: TaskOrigin,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let id = task.id;
        let selected = self.selected_task == Some(id);
        let filename = task.filename.clone();
        let destination = task.destination.to_string_lossy().into_owned();
        let protocol = task.protocol.label();
        let status = task.status.label();
        let status_color = status_color(
            task.status,
            palette.success,
            palette.warning,
            palette.error,
            palette.accent,
            palette.text_muted,
        );
        let size = format_bytes(task.total_size);
        let downloaded = format_bytes(task.downloaded_bytes);
        let progress_percent = task.progress_percent();
        let progress_value = f32::from(progress_percent);
        let file_type = task
            .filename
            .rsplit('.')
            .next()
            .filter(|extension| *extension != task.filename.as_str())
            .unwrap_or("FILE")
            .to_ascii_uppercase();
        let protocol_icon = match task.protocol {
            DownloadProtocol::BitTorrent => IconName::Network,
            DownloadProtocol::Http | DownloadProtocol::Https => IconName::Globe,
        };
        let speed_line = self.speed_line(task);
        let progress_detail = if speed_line.is_empty() {
            format!("{progress_percent}%")
        } else {
            format!("{progress_percent}% · {speed_line}")
        };
        let row_id = format!("download-{id}");
        div()
            .id(row_id)
            .w_full()
            .p_2()
            .rounded(px(4.))
            .border_1()
            .border_color(if selected {
                palette.accent
            } else {
                palette.border
            })
            .bg(if selected {
                palette.surface_muted
            } else {
                palette.surface
            })
            .on_mouse_down(
                gpui_kit::MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    this.selected_task = Some(id);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected_task = Some(id);
                cx.notify();
            }))
            .context_menu(|menu, _, _| menu.menu("Remove metadata", Box::new(RemoveDownload)))
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .size_6()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(3.))
                                    .bg(palette.accent.alpha(0.14))
                                    .text_color(palette.accent)
                                    .child(protocol_icon),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_bold()
                                            .truncate()
                                            .child(filename.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .truncate()
                                            .child(format!(
                                                "{} · {file_type} · {destination}",
                                                origin.label()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(56.))
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .truncate()
                                    .child(protocol),
                            )
                            .child(
                                div()
                                    .w(px(80.))
                                    .text_xs()
                                    .text_color(status_color)
                                    .truncate()
                                    .child(status),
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
                                    .truncate()
                                    .child(format!("{downloaded} / {size}")),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(100.))
                                    .gap_1()
                                    .child(
                                        Progress::new(format!("progress-{id}"))
                                            .value(progress_value)
                                            .accessibility_label(format!("{filename} progress")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .truncate()
                                            .child(progress_detail),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .flex_wrap()
                                    .justify_end()
                                    .child(self.task_actions(task, origin, cx)),
                            ),
                    ),
            )
    }
}

impl crate::state::NexusView {
    fn speed_line(&self, task: &DownloadTask) -> String {
        let Some(speed) = self
            .speeds
            .get(&task.id)
            .copied()
            .filter(|speed| *speed > 0)
        else {
            return task
                .error
                .as_ref()
                .map(|error| error.message.clone())
                .unwrap_or_default();
        };
        let eta = if task.total_size > task.downloaded_bytes {
            let remaining = task.total_size - task.downloaded_bytes;
            let seconds = remaining / speed;
            if seconds < 60 {
                format!(" · {seconds}s left")
            } else {
                format!(" · {}m {}s left", seconds / 60, seconds % 60)
            }
        } else {
            String::new()
        };
        format!("{}{eta}", format_speed(speed))
    }

    fn task_actions(
        &self,
        task: &DownloadTask,
        origin: TaskOrigin,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = task.id;
        let status = task.status;
        let mut row = h_flex().gap_1().flex_wrap().justify_end();
        row = row.child(
            Button::new(format!("select-{id}"))
                .small()
                .label("Select")
                .accessibility_label(format!("Select {}", task.filename))
                .tooltip("Select this download")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected_task = Some(id);
                    cx.notify();
                })),
        );
        if origin == TaskOrigin::Persisted {
            if matches!(
                status,
                DownloadStatus::Pending
                    | DownloadStatus::Queued
                    | DownloadStatus::Downloading
                    | DownloadStatus::Initializing
            ) {
                row = row.child(
                    Button::new(format!("pause-{id}"))
                        .small()
                        .label("Pause")
                        .tooltip("Pause selected download · Alt+P")
                        .on_click(cx.listener(move |this, _, _, cx| this.pause_task(id, cx))),
                );
            }
            if matches!(status, DownloadStatus::Paused) {
                row = row.child(
                    Button::new(format!("resume-{id}"))
                        .small()
                        .label("Resume")
                        .tooltip("Resume selected download · Alt+R")
                        .on_click(cx.listener(move |this, _, _, cx| this.resume_task(id, cx))),
                );
            }
            if matches!(status, DownloadStatus::Failed) {
                row = row.child(
                    Button::new(format!("retry-{id}"))
                        .small()
                        .label("Retry")
                        .tooltip("Retry selected download · Alt+T")
                        .on_click(cx.listener(move |this, _, _, cx| this.retry_task(id, cx))),
                );
            }
            if matches!(
                status,
                DownloadStatus::Downloading
                    | DownloadStatus::Initializing
                    | DownloadStatus::Paused
                    | DownloadStatus::Queued
                    | DownloadStatus::Pending
            ) {
                row = row.child(
                    Button::new(format!("cancel-{id}"))
                        .small()
                        .label("Cancel")
                        .on_click(cx.listener(move |this, _, _, cx| this.cancel_task(id, cx))),
                );
            }
        }
        row
    }
}

fn status_color(
    status: DownloadStatus,
    success: gpui_kit::Hsla,
    warning: gpui_kit::Hsla,
    error: gpui_kit::Hsla,
    accent: gpui_kit::Hsla,
    muted: gpui_kit::Hsla,
) -> gpui_kit::Hsla {
    match status {
        DownloadStatus::Completed => success,
        DownloadStatus::Failed => error,
        DownloadStatus::Paused | DownloadStatus::Queued | DownloadStatus::Pending => warning,
        DownloadStatus::Initializing | DownloadStatus::Downloading => accent,
        DownloadStatus::Cancelled => muted,
    }
}
