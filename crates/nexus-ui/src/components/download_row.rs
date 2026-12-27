use super::format_bytes;
use crate::state::{RemoveDownload, TaskOrigin};
use gpui_kit::component::{
    ActiveTheme as _, IconName, StyledExt as _, h_flex, menu::ContextMenuExt as _,
    progress::Progress, v_flex,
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
                            ),
                    ),
            )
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
