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
        let row_id = format!("download-{id}");
        div()
            .id(row_id)
            .w_full()
            .p_3()
            .rounded(px(6.))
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
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size_8()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .bg(palette.surface_muted)
                            .text_color(palette.accent)
                            .child(protocol_icon),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().font_bold().truncate().child(filename.clone()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child(origin.label()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .truncate()
                                    .child(format!("{protocol} · {file_type} · {destination}")),
                            )
                            .child(
                                h_flex()
                                    .gap_3()
                                    .child(div().text_xs().child(format!("{downloaded} / {size}")))
                                    .child(div().text_xs().text_color(status_color).child(status)),
                            ),
                    )
                    .child(
                        v_flex()
                            .w(px(180.))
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
                                    .child(format!("{progress_percent}%")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child(self.speed_line(task)),
                            )
                            .child(self.task_actions(task, origin, cx)),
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
        let mut row = h_flex().gap_1();
        if origin == TaskOrigin::Persisted {
            if matches!(
                status,
                DownloadStatus::Downloading | DownloadStatus::Initializing
            ) {
                row = row.child(
                    Button::new(format!("pause-{id}"))
                        .small()
                        .label("Pause")
                        .on_click(cx.listener(move |this, _, _, cx| this.pause_task(id, cx))),
                );
            }
            if matches!(status, DownloadStatus::Paused) {
                row = row.child(
                    Button::new(format!("resume-{id}"))
                        .small()
                        .label("Resume")
                        .on_click(cx.listener(move |this, _, _, cx| this.resume_task(id, cx))),
                );
            }
            if matches!(status, DownloadStatus::Failed) {
                row = row.child(
                    Button::new(format!("retry-{id}"))
                        .small()
                        .label("Retry")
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
