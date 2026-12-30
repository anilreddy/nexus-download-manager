use crate::state::NexusView;
use gpui_kit::component::{
    ActiveTheme as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, px,
};

impl NexusView {
    pub(crate) fn render_onboarding(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let content: AnyElement = v_flex()
            .gap_3()
            .p_4()
            .rounded(px(6.))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(div().id("onboarding-dialog"))
            .child(div().font_bold().text_lg().child("Welcome to NEXUS"))
            .child(
                div()
                    .text_sm()
                    .child("Download over HTTP(S) or BitTorrent, with files kept on your device."),
            )
            .child(
                div()
                    .text_sm()
                    .child("Add a link or magnet, then pause or resume at any time. Interrupted downloads return paused after restart."),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("Diagnostics are redacted and exported only when you choose. Updates always require your approval."),
            )
            .child(
                h_flex().gap_2().child(
                    Button::new("onboarding-get-started")
                        .primary()
                        .label("Get started")
                        .on_click(cx.listener(|this, _, _, _cx| this.complete_onboarding())),
                ),
            )
            .into_any_element();
        content
    }
}
