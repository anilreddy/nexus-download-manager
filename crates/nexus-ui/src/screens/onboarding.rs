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
            .child(div().text_sm().child("Your downloads stay on your device. This quick tour shows the three ways to get started."))
            .child(div().font_bold().text_sm().child("1. Add a link or magnet"))
            .child(div().text_sm().child("Choose Add in the toolbar, paste an HTTP/HTTPS URL or a BitTorrent magnet link, select a destination, and confirm. NEXUS resolves file or torrent metadata before the transfer begins."))
            .child(div().font_bold().text_sm().child("2. Send downloads from your browser"))
            .child(div().text_sm().child("Install the Chrome, Edge or Firefox extension from the browser-extensions package. Enable Browser integration in NEXUS, connect the extension using the local connection details, and turn on download interception in the extension."))
            .child(div().font_bold().text_sm().child("3. Manage your downloads"))
            .child(div().text_sm().child("Use the sidebar to filter active, queued, completed, HTTP and torrent downloads. Select a row for details, or use its actions to pause, resume, retry or remove it."))
            .child(div().text_xs().text_color(palette.text_muted).child("NEXUS does not forward browser cookies or authorization headers. Browser interception is optional and can be disabled at any time."))
            .child(h_flex().gap_2().child(
                Button::new("onboarding-get-started")
                    .primary()
                    .label("Start using NEXUS")
                    .on_click(cx.listener(|this, _, _, _cx| this.complete_onboarding())),
            ))
            .into_any_element();
        content
    }
}
