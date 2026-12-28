use crate::{state::NexusView, theme::NexusPalette};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::Input,
    radio::RadioGroup,
    v_flex,
};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, px};
use nexus_core::{LogLevel, ThemePreference};

impl NexusView {
    pub(crate) fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = crate::theme::NexusTokens::for_mode(cx.theme().is_dark()).palette;
        let mut page = v_flex().w_full().p_3().gap_3();
        page = page.child(
            v_flex().child(div().font_bold().child("Settings")).child(
                div()
                    .text_sm()
                    .text_color(palette.text_muted)
                    .child("Preferences are saved locally; no account or cloud sync is required."),
            ),
        );

        let appearance = h_flex()
            .gap_2()
            .child(self.theme_button("theme-system", "System", ThemePreference::System, cx))
            .child(self.theme_button("theme-light", "Light", ThemePreference::Light, cx))
            .child(self.theme_button("theme-dark", "Dark", ThemePreference::Dark, cx));
        page = page.child(Self::settings_section(
            "Appearance",
            "Changes apply immediately and survive restart.",
            palette,
            appearance.into_any_element(),
        ));

        let downloads = v_flex()
            .gap_3()
            .child(div().text_sm().child("Maximum segments per download"))
            .child(
                RadioGroup::new("max-segments")
                    .children(["1 (single-stream)", "2", "4", "8"])
                    .selected_index(self.segments_index())
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.max_segments_per_download = [1, 2, 4, 8][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Maximum retries"))
            .child(
                RadioGroup::new("max-retries")
                    .children(["0", "1", "3", "5"])
                    .selected_index(self.retries_index())
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.max_retries = [0, 1, 3, 5][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("resume-on-startup")
                    .label("Restore interrupted downloads as paused at startup")
                    .checked(self.settings.resume_on_startup)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.resume_on_startup = *value;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("delete-temp-on-cancel")
                    .label("Remove the temporary file when a download is cancelled")
                    .checked(self.settings.delete_temp_on_cancel)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.delete_temp_on_cancel = *value;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(format!(
                        "Concurrent downloads: {} (applies after restart). Speed limits are set in config.toml.",
                        self.settings.max_concurrent_downloads
                    )),
            );
        page = page.child(Self::settings_section(
            "Downloads",
            "Segment count, retries and recovery apply to downloads started afterwards.",
            palette,
            downloads.into_any_element(),
        ));

        let directory = v_flex()
            .gap_2()
            .child(div().text_sm().child("Default download directory"))
            .child(Input::new(&self.directory_input).w_full())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("save-directory")
                            .primary()
                            .label("Save directory")
                            .on_click(cx.listener(|this, _, _, cx| this.save_directory(cx))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child("An empty value uses the platform default."),
                    ),
            );
        page = page.child(Self::settings_section(
            "Destination",
            "Destination metadata is validated before it is saved.",
            palette,
            directory.into_any_element(),
        ));

        let startup = v_flex()
            .gap_2()
            .child(
                Checkbox::new("start-minimized")
                    .label("Start minimized (preference)")
                    .checked(self.settings.start_minimized)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.start_minimized = *value;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("launch-at-login")
                    .label("Launch at login (preference)")
                    .checked(self.settings.launch_at_login)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.launch_at_login = *value;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("Both values are saved preferences only. Native window and login integration are not included."),
            );
        page = page.child(Self::settings_section(
            "Startup",
            "Startup preferences persist; native window and login behavior is a follow-up.",
            palette,
            startup.into_any_element(),
        ));

        let interface = v_flex()
            .gap_3()
            .child(
                Checkbox::new("reduce-motion")
                    .label("Reduce motion")
                    .checked(self.settings.reduce_motion)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.reduce_motion = *value;
                        cx.set_reduce_motion(*value);
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("UI update interval"))
            .child(
                RadioGroup::new("ui-update-interval")
                    .children(["100 ms", "250 ms", "500 ms", "1 s"])
                    .selected_index(self.interval_index())
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.ui_update_interval_ms = [100, 250, 500, 1_000][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            );
        page = page.child(Self::settings_section(
            "Interface",
            "The shell uses event-driven updates and restrained motion.",
            palette,
            interface.into_any_element(),
        ));

        let logging = RadioGroup::new("log-level")
            .children(["Error", "Warning", "Info", "Debug", "Trace"])
            .selected_index(self.log_level_index())
            .on_change(cx.listener(|this, value, _, cx| {
                this.settings.log_level = [
                    LogLevel::Error,
                    LogLevel::Warn,
                    LogLevel::Info,
                    LogLevel::Debug,
                    LogLevel::Trace,
                ][*value];
                this.persist_settings();
                cx.notify();
            }));
        page = page.child(Self::settings_section(
            "Logging",
            "Default log level; applied at startup. RUST_LOG overrides it.",
            palette,
            logging.into_any_element(),
        ));

        let information =
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .child(format!("NEXUS {}", env!("CARGO_PKG_VERSION"))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("Phase 3 · HTTP/HTTPS and BitTorrent engines"),
                )
                .child(div().text_xs().text_color(palette.text_muted).child(
                    if self.storage_ready {
                        "SQLite: connected · migrations applied"
                    } else {
                        "SQLite: loading or unavailable · demo data remains visible"
                    },
                ))
                .child(
                    div().text_xs().text_color(palette.text_muted).child(
                        "HTTP/HTTPS and BitTorrent engine support; startup status is logged.",
                    ),
                );
        page = page.child(Self::settings_section(
            "Application information",
            "Phase boundaries are explicit.",
            palette,
            information.into_any_element(),
        ));
        page
    }

    fn theme_button(
        &self,
        id: &'static str,
        label: &'static str,
        preference: ThemePreference,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .label(label)
            .outline()
            .small()
            .selected(self.settings.theme == preference)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_theme(preference, window, cx);
            }))
    }

    fn segments_index(&self) -> Option<usize> {
        [1, 2, 4, 8]
            .into_iter()
            .position(|segments| segments == self.settings.max_segments_per_download)
    }

    fn retries_index(&self) -> Option<usize> {
        [0, 1, 3, 5]
            .into_iter()
            .position(|retries| retries == self.settings.max_retries)
    }

    fn interval_index(&self) -> Option<usize> {
        [100, 250, 500, 1_000]
            .into_iter()
            .position(|interval| interval == self.settings.ui_update_interval_ms)
    }

    fn log_level_index(&self) -> Option<usize> {
        [
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
            LogLevel::Trace,
        ]
        .into_iter()
        .position(|level| level == self.settings.log_level)
    }

    fn settings_section(
        title: &'static str,
        description: &'static str,
        palette: NexusPalette,
        content: AnyElement,
    ) -> impl IntoElement + use<> {
        v_flex()
            .gap_2()
            .p_3()
            .rounded(px(4.))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(div().font_bold().child(title))
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(description),
            )
            .child(content)
    }
}
