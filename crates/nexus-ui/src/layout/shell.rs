use crate::{
    components::format_speed,
    state::{NavigationDestination, NexusView},
};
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
use nexus_core::{DownloadProtocol, DownloadStatus};

impl NexusView {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let mut sidebar = v_flex()
            .w(px(184.))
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
                        .rounded(px(7.))
                        .bg(palette.accent)
                        .text_color(palette.accent_foreground)
                        .font_bold()
                        .child("N"),
                )
                .child(
                    v_flex()
                        .gap_0()
                        .child(div().font_bold().text_lg().child("BloodFlow"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child("DOWNLOAD MANAGER"),
                        ),
                ),
        );

        sidebar = sidebar.child(sidebar_section_label("STATUS", palette.text_muted));
        for destination in [
            NavigationDestination::AllDownloads,
            NavigationDestination::Active,
            NavigationDestination::Queued,
            NavigationDestination::HttpDownloads,
            NavigationDestination::Torrents,
            NavigationDestination::Completed,
            NavigationDestination::History,
        ] {
            let selected = self.destination == destination;
            let count = self.navigation_count(destination);
            sidebar = sidebar.child(
                Button::new(format!("nav-{}", destination.label()))
                    .label(format!("{}  {}", destination.label(), count))
                    .icon(destination.icon())
                    .selected(selected)
                    .small()
                    .w_full()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(destination, cx);
                    })),
            );
        }

        sidebar = sidebar
            .child(sidebar_section_label("WORKSPACE", palette.text_muted))
            .child(
                Button::new("nav-overview")
                    .label("Overview")
                    .icon(IconName::LayoutDashboard)
                    .selected(self.destination == NavigationDestination::Overview)
                    .small()
                    .w_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate(NavigationDestination::Overview, cx);
                    })),
            )
            .child(
                Button::new("nav-settings")
                    .label("Settings")
                    .icon(IconName::Settings)
                    .selected(self.destination == NavigationDestination::Settings)
                    .small()
                    .w_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate(NavigationDestination::Settings, cx);
                    })),
            );

        sidebar.child(div().flex_1()).child(
            v_flex()
                .gap_1()
                .p_2()
                .rounded(px(5.))
                .bg(palette.surface)
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("DOWNLOAD SPEED"),
                )
                .child(
                    div()
                        .text_sm()
                        .font_bold()
                        .text_color(palette.accent)
                        .child(format!("↓ {}", format_speed(self.total_speed_bps))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(format!("{} saved downloads", self.tasks.len())),
                ),
        )
    }

    fn navigation_count(&self, destination: NavigationDestination) -> usize {
        self.tasks
            .iter()
            .filter(|task| match destination {
                NavigationDestination::Overview | NavigationDestination::AllDownloads => true,
                NavigationDestination::HttpDownloads => matches!(
                    task.protocol,
                    DownloadProtocol::Http | DownloadProtocol::Https
                ),
                NavigationDestination::Torrents => task.protocol == DownloadProtocol::BitTorrent,
                NavigationDestination::Active => task.status.is_active(),
                NavigationDestination::Queued => task.status.is_queued(),
                NavigationDestination::Completed => task.status == DownloadStatus::Completed,
                NavigationDestination::History => task.status.is_terminal(),
                NavigationDestination::Settings => false,
            })
            .count()
    }

    pub(crate) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let dark = cx.theme().is_dark();
        h_flex()
            .h(px(48.))
            .px_3()
            .items_center()
            .gap_2()
            .bg(crate::theme::material_panel(palette.surface))
            .border_1()
            .border_color(palette.border)
            .child(
                Button::new("add-download")
                    .primary()
                    .icon(IconName::Plus)
                    .label("Add")
                    .on_click(cx.listener(|this, _, window, cx| this.open_add_dialog(window, cx))),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.search_input)
                        .prefix(IconName::Search)
                        .w_full(),
                ),
            )
            .child(
                Button::new("theme-toggle")
                    .outline()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_theme(window, cx);
                    })),
            )
            .child(
                Button::new("settings-button")
                    .outline()
                    .icon(IconName::Settings)
                    .small()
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
            ("Connected · local workspace".to_owned(), false)
        } else {
            ("Loading local workspace…".to_owned(), false)
        };
        h_flex()
            .id("status-message")
            .h(px(26.))
            .w_full()
            .min_w_0()
            .px_3()
            .gap_3()
            .items_center()
            .bg(crate::theme::material_panel(palette.sidebar))
            .text_xs()
            .text_color(if is_error {
                palette.error
            } else {
                palette.text_muted
            })
            .child(div().flex_1().min_w_0().truncate().child(message))
            .child(format!("↓ {}", format_speed(self.total_speed_bps)))
            .child(if self.storage_ready {
                "SQLite · ready"
            } else {
                "SQLite · loading"
            })
    }
}

fn sidebar_section_label(label: &'static str, color: gpui_kit::Hsla) -> impl IntoElement + use<> {
    div()
        .px_2()
        .pt_3()
        .pb_1()
        .text_xs()
        .font_bold()
        .text_color(color)
        .child(label)
}
