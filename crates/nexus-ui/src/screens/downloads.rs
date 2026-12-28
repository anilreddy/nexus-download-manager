use crate::{components::empty_state, state::NexusView};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement as _, Styled as _, div};

impl NexusView {
    pub(crate) fn render_download_screen(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let title = self.destination.label();
        let tasks = self.visible_tasks();
        let mut page = v_flex().size_full().p_4().gap_3();
        page = page.child(
            h_flex()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .child(div().font_bold().child(title))
                        .child(
                            div()
                                .text_sm()
                                .text_color(palette.text_muted)
                                .child("Live downloads, queued work and saved records."),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(palette.text_muted)
                        .child(format!("{} records", tasks.len())),
                ),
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
            for (task, origin) in tasks {
                page = page.child(self.render_download_row(task, origin, cx));
            }
        }
        page
    }
}
