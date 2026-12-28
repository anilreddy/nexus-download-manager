use crate::state::{NavigationDestination, NexusView};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    v_flex,
};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div, px,
};

impl NexusView {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let mut sidebar = v_flex()
            .w(px(192.))
            .h_full()
            .p_2()
            .gap_1()
            .bg(crate::theme::material_panel(palette.sidebar))
            .border_1()
            .border_color(palette.border);
        sidebar = sidebar.child(
            h_flex()
                .items_center()
                .gap_2()
                .p_2()
                .child(
                    div()
                        .size_8()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(palette.accent)
                        .text_color(palette.accent_foreground)
                        .font_bold()
                        .child("N"),
                )
                .child(
                    v_flex()
                        .child(div().font_bold().text_lg().child("NEXUS"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child("DOWNLOAD MANAGER"),
                        ),
                ),
        );
        for destination in NavigationDestination::ALL {
            let selected = self.destination == destination;
            sidebar = sidebar.child(
                Button::new(format!("nav-{}", destination.label()))
                    .label(destination.label())
                    .icon(destination.icon())
                    .selected(selected)
                    .small()
                    .w_full()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(destination, cx);
                    })),
            );
        }
        sidebar.child(div().flex_1()).child(
            div()
                .p_2()
                .text_xs()
                .text_color(palette.text_muted)
                .child("Phase 3 · HTTP + BitTorrent"),
        )
    }

    pub(crate) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let dark = cx.theme().is_dark();
        h_flex()
            .h(px(52.))
            .px_3()
            .items_center()
            .gap_2()
            .bg(crate::theme::material_panel(palette.surface))
            .border_1()
            .border_color(palette.border)
            .child(div().font_bold().child("NEXUS"))
            .child(
                h_flex().flex_1().min_w_0().items_center().child(
                    Input::new(&self.search_input)
                        .prefix(IconName::Search)
                        .w_full(),
                ),
            )
            .child(
                Button::new("add-download")
                    .primary()
                    .icon(IconName::Plus)
                    .label("Add Download")
                    .on_click(cx.listener(|this, _, window, cx| this.open_add_dialog(window, cx))),
            )
            .child(
                Button::new("theme-toggle")
                    .outline()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .label(if dark { "Light" } else { "Dark" })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_theme(window, cx);
                    })),
            )
            .child(
                Button::new("settings-button")
                    .outline()
                    .icon(IconName::Settings)
                    .label("Settings")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate(NavigationDestination::Settings, cx);
                    })),
            )
    }

    pub(crate) fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let (message, is_error) = if let Some(error) = &self.error {
            (error.clone(), true)
        } else if let Some(notice) = &self.notice {
            (notice.clone(), false)
        } else if self.storage_ready {
            ("SQLite connected · local workspace".to_owned(), false)
        } else {
            ("Loading local workspace…".to_owned(), false)
        };
        div()
            .id("status-message")
            .h(px(28.))
            .w_full()
            .min_w_0()
            .px_3()
            .items_center()
            .bg(crate::theme::material_panel(palette.sidebar))
            .text_xs()
            .truncate()
            .text_color(if is_error {
                palette.error
            } else {
                palette.text_muted
            })
            .child(message)
    }
}
