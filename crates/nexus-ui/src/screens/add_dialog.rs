use crate::state::NexusView;
use gpui_kit::component::{
    ActiveTheme as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    v_flex,
};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div, px,
};

impl NexusView {
    pub(crate) fn render_add_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let mut dialog = v_flex()
            .w(px(520.))
            .gap_3()
            .p_4()
            .rounded(px(10.))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(
                v_flex()
                    .child(div().font_bold().child("Add Download"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(palette.text_muted)
                            .child("Queue metadata for HTTP, HTTPS, or a magnet link."),
                    ),
            )
            .child(div().text_sm().child("Source URI or magnet link"))
            .child(Input::new(&self.source_input).id("add-source").w_full())
            .child(div().text_sm().child("Destination folder"))
            .child(
                Input::new(&self.destination_input)
                    .id("add-destination")
                    .w_full(),
            )
            .child(div().text_sm().child("Filename (optional)"))
            .child(Input::new(&self.filename_input).id("add-filename").w_full())
            .child(
                div()
                    .text_xs()
                    .text_color(palette.warning)
                    .child("Phase 1 saves metadata only. No network transfer will start."),
            );
        if let Some(error) = &self.dialog_error {
            dialog = dialog.child(
                div()
                    .id("add-dialog-error")
                    .text_sm()
                    .text_color(palette.error)
                    .child(error.clone()),
            );
        }
        dialog = dialog.child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new("cancel-add")
                        .outline()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| this.close_add_dialog(cx))),
                )
                .child(
                    Button::new("confirm-add")
                        .primary()
                        .label("Queue metadata")
                        .on_click(cx.listener(|this, _, _, cx| this.confirm_add(cx))),
                ),
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .items_center()
            .justify_center()
            .bg(palette.overlay.alpha(0.72))
            .child(dialog)
    }
}
