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
use nexus_core::{
    LogLevel, NotificationCategory, ThemePreference, UpdateChannel, current_platform,
};
use std::path::PathBuf;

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
            .child(div().text_sm().child("Maximum connections per download"))
            .child(
                RadioGroup::new("max-segments")
                    .children(["1 (single-stream)", "2", "4", "8", "16", "32"])
                    .selected_index(self.segments_index())
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.max_segments_per_download = [1, 2, 4, 8, 16, 32][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("adaptive-connections")
                    .label("Adaptive connections (ramp up only when throughput improves)")
                    .checked(self.settings.adaptive_connections)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.adaptive_connections = *value;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Global active-connection ceiling"))
            .child(
                RadioGroup::new("max-global-connections")
                    .children(["16", "32", "64", "128", "256"])
                    .selected_index(self.global_connections_index())
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.max_global_connections = [16, 32, 64, 128, 256][*value];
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
                    .label("Remove the partial file when a download is cancelled")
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
            "Connection limits, retries and recovery apply to downloads started afterwards.",
            palette,
            downloads.into_any_element(),
        ));

        let transfer_limits = v_flex()
            .gap_3()
            .child(div().text_sm().child("Concurrent downloads"))
            .child(
                RadioGroup::new("max-concurrent")
                    .children(["1", "2", "5", "10", "64"])
                    .selected_index(
                        [1, 2, 5, 10, 64]
                            .into_iter()
                            .position(|value| value == self.settings.max_concurrent_downloads),
                    )
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.max_concurrent_downloads = [1, 2, 5, 10, 64][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .child("Global speed limit (bytes/second; 0 is unlimited)"),
            )
            .child(
                RadioGroup::new("global-speed-limit")
                    .children(["0", "1 MiB/s", "5 MiB/s", "10 MiB/s"])
                    .selected_index(
                        [0, 1_048_576, 5 * 1_048_576, 10 * 1_048_576]
                            .into_iter()
                            .position(|value| value == self.settings.global_speed_limit_bps),
                    )
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.global_speed_limit_bps =
                            [0, 1_048_576, 5 * 1_048_576, 10 * 1_048_576][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Per-download speed limit"))
            .child(
                RadioGroup::new("download-speed-limit")
                    .children(["0", "1 MiB/s", "5 MiB/s", "10 MiB/s"])
                    .selected_index(
                        [0, 1_048_576, 5 * 1_048_576, 10 * 1_048_576]
                            .into_iter()
                            .position(|value| value == self.settings.per_download_speed_limit_bps),
                    )
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.per_download_speed_limit_bps =
                            [0, 1_048_576, 5 * 1_048_576, 10 * 1_048_576][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Connect timeout (seconds)"))
            .child(
                RadioGroup::new("connect-timeout")
                    .children(["5", "10", "30", "60", "300"])
                    .selected_index(
                        [5, 10, 30, 60, 300]
                            .into_iter()
                            .position(|value| value == self.settings.connect_timeout_secs),
                    )
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.connect_timeout_secs = [5, 10, 30, 60, 300][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Request timeout (seconds)"))
            .child(
                RadioGroup::new("request-timeout")
                    .children(["60", "300", "900", "3600"])
                    .selected_index(
                        [60, 300, 900, 3600]
                            .into_iter()
                            .position(|value| value == self.settings.request_timeout_secs),
                    )
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.request_timeout_secs = [60, 300, 900, 3600][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Maximum redirects"))
            .child(
                RadioGroup::new("max-redirects")
                    .children(["0", "5", "10", "20"])
                    .selected_index(
                        [0, 5, 10, 20]
                            .into_iter()
                            .position(|value| value == self.settings.max_redirects),
                    )
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.max_redirects = [0, 5, 10, 20][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Retry base delay (milliseconds)"))
            .child(
                RadioGroup::new("retry-delay")
                    .children(["100", "500", "1000", "5000"])
                    .selected_index(
                        [100, 500, 1000, 5000]
                            .into_iter()
                            .position(|value| value == self.settings.retry_base_delay_ms),
                    )
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.retry_base_delay_ms = [100, 500, 1000, 5000][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            );
        page = page.child(Self::settings_section(
            "Transfer limits",
            "Limits are validated and persisted locally; concurrency changes apply to new runs.",
            palette,
            transfer_limits.into_any_element(),
        ));

        let torrent =
            v_flex()
                .gap_3()
                .child(
                    Checkbox::new("torrent-dht")
                        .label("Enable BitTorrent DHT")
                        .checked(self.settings.torrent.enable_dht)
                        .on_change(cx.listener(|this, value, _, cx| {
                            this.settings.torrent.enable_dht = *value;
                            this.persist_settings();
                            cx.notify();
                        })),
                )
                .child(
                    Checkbox::new("torrent-trackers")
                        .label("Enable BitTorrent trackers")
                        .checked(self.settings.torrent.enable_trackers)
                        .on_change(cx.listener(|this, value, _, cx| {
                            this.settings.torrent.enable_trackers = *value;
                            this.persist_settings();
                            cx.notify();
                        })),
                )
                .child(div().text_sm().child("Maximum peer connections"))
                .child(
                    RadioGroup::new("torrent-peers")
                        .children(["128", "512", "1024", "4096"])
                        .selected_index(
                            [128, 512, 1024, 4096].into_iter().position(|value| {
                                value == self.settings.torrent.max_peer_connections
                            }),
                        )
                        .on_change(cx.listener(|this, value, _, cx| {
                            this.settings.torrent.max_peer_connections =
                                [128, 512, 1024, 4096][*value];
                            this.persist_settings();
                            cx.notify();
                        })),
                )
                .child(div().text_sm().child("Connections per torrent"))
                .child(
                    RadioGroup::new("torrent-connections")
                        .children(["16", "64", "128", "256"])
                        .selected_index([16, 64, 128, 256].into_iter().position(|value| {
                            value == self.settings.torrent.max_connections_per_torrent
                        }))
                        .on_change(cx.listener(|this, value, _, cx| {
                            this.settings.torrent.max_connections_per_torrent =
                                [16, 64, 128, 256][*value];
                            this.persist_settings();
                            cx.notify();
                        })),
                )
                .child(div().text_sm().child("Concurrent torrents"))
                .child(
                    RadioGroup::new("torrent-concurrent")
                        .children(["1", "4", "16", "64"])
                        .selected_index([1, 4, 16, 64].into_iter().position(|value| {
                            value == self.settings.torrent.max_concurrent_torrents
                        }))
                        .on_change(cx.listener(|this, value, _, cx| {
                            this.settings.torrent.max_concurrent_torrents = [1, 4, 16, 64][*value];
                            this.persist_settings();
                            cx.notify();
                        })),
                )
                .child(div().text_sm().child("Disk I/O concurrency"))
                .child(
                    RadioGroup::new("torrent-disk-io")
                        .children(["1", "4", "16", "32"])
                        .selected_index(
                            [1, 4, 16, 32].into_iter().position(|value| {
                                value == self.settings.torrent.disk_io_concurrency
                            }),
                        )
                        .on_change(cx.listener(|this, value, _, cx| {
                            this.settings.torrent.disk_io_concurrency = [1, 4, 16, 32][*value];
                            this.persist_settings();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_sm()
                        .child("Seeding ratio (thousandths; 0 is unlimited)"),
                )
                .child(
                    RadioGroup::new("torrent-seeding-ratio")
                        .children(["0", "1000", "2000", "5000"])
                        .selected_index([0, 1000, 2000, 5000].into_iter().position(|value| {
                            value == self.settings.torrent.seeding_ratio_per_mille
                        }))
                        .on_change(cx.listener(|this, value, _, cx| {
                            this.settings.torrent.seeding_ratio_per_mille =
                                [0, 1000, 2000, 5000][*value];
                            this.persist_settings();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_sm()
                        .child("Seeding duration (seconds; 0 is unlimited)"),
                )
                .child(
                    RadioGroup::new("torrent-seeding-duration")
                        .children(["0", "3600", "86400", "604800"])
                        .selected_index(
                            [0, 3600, 86400, 604800].into_iter().position(|value| {
                                value == self.settings.torrent.seeding_duration_secs
                            }),
                        )
                        .on_change(cx.listener(|this, value, _, cx| {
                            this.settings.torrent.seeding_duration_secs =
                                [0, 3600, 86400, 604800][*value];
                            this.persist_settings();
                            cx.notify();
                        })),
                );
        page = page.child(Self::settings_section(
            "BitTorrent",
            "Peer, tracker, DHT, disk and seeding preferences are saved locally.",
            palette,
            torrent.into_any_element(),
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

        let backup = v_flex()
            .gap_2()
            .child(Input::new(&self.backup_input).w_full())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("create-backup")
                            .label("Create backup")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let path = this.backup_input.read(cx).value().to_string();
                                this.create_backup(PathBuf::from(path));
                            })),
                    )
                    .child(
                        Button::new("restore-backup")
                            .label("Restore backup")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let path = this.backup_input.read(cx).value().to_string();
                                this.restore_backup(PathBuf::from(path));
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("Backups never overwrite a file. Restore requires a second confirmation and pauses transfers first."),
            );
        page = page.child(Self::settings_section(
            "Backup and restore",
            "Choose a new SQLite backup file or an existing validated backup.",
            palette,
            backup.into_any_element(),
        ));

        let diagnostics = v_flex()
            .gap_3()
            .child(div().text_sm().child("Diagnostic log retention"))
            .child(
                RadioGroup::new("diagnostics-retention")
                    .children(["1 MiB", "4 MiB", "16 MiB", "64 MiB"])
                    .selected_index(
                        [1_048_576, 4 * 1_048_576, 16 * 1_048_576, 64 * 1_048_576]
                            .into_iter()
                            .position(|value| value == self.settings.diagnostics_retention_bytes),
                    )
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.diagnostics_retention_bytes =
                            [1_048_576, 4 * 1_048_576, 16 * 1_048_576, 64 * 1_048_576][*value];
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(Input::new(&self.diagnostics_input).w_full())
            .child(
                Button::new("export-diagnostics")
                    .label("Export redacted diagnostics")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let path = this.diagnostics_input.read(cx).value().to_string();
                        this.export_diagnostics(PathBuf::from(path));
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("Exports contain redacted logs and crash/network/storage events, never database rows or downloaded files."),
            );
        page = page.child(Self::settings_section(
            "Diagnostics",
            "Local rotating logs are redacted; export is always user-initiated.",
            palette,
            diagnostics.into_any_element(),
        ));

        let mut updates = v_flex()
            .gap_3()
            .child(
                Checkbox::new("automatic-update-checks")
                    .label("Check signed update metadata automatically (never installs)")
                    .checked(self.settings.automatic_update_checks)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.automatic_update_checks = *value;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Update channel"))
            .child(
                RadioGroup::new("update-channel")
                    .children(["Stable", "Beta"])
                    .selected_index(match self.settings.update_channel {
                        UpdateChannel::Stable => Some(0),
                        UpdateChannel::Beta => Some(1),
                    })
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.update_channel = if *value == 0 {
                            UpdateChannel::Stable
                        } else {
                            UpdateChannel::Beta
                        };
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child(self.update.message.clone()))
            .child(
                h_flex().gap_2().child(
                    Button::new("check-for-updates")
                        .label("Check for updates")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.check_for_updates();
                            cx.notify();
                        })),
                ),
            );
        if let Some(offer) = &self.update.offer {
            let platform = current_platform();
            let mut assets = v_flex().gap_2();
            let mut asset_count = 0;
            for asset in offer
                .assets
                .iter()
                .filter(|asset| asset.platform.as_str() == platform)
            {
                asset_count += 1;
                let button_id = format!("download-update-{}", asset.name);
                let asset_name = asset.name.clone();
                assets = assets.child(
                    h_flex()
                        .gap_2()
                        .child(div().text_xs().child(format!(
                            "{} · {} · {} bytes · sha256 {}",
                            asset.name,
                            asset.platform,
                            asset.size_bytes,
                            asset.sha256.get(..12).unwrap_or(asset.sha256.as_str())
                        )))
                        .child(
                            Button::new(button_id)
                                .label("Download")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.download_verified_update(asset_name.clone());
                                    cx.notify();
                                })),
                        ),
                );
            }
            if asset_count == 0 {
                updates = updates.child(
                    div()
                        .text_xs()
                        .child(format!("No signed package is available for {platform}.")),
                );
            } else {
                updates = updates.child(assets);
            }
        }
        page = page.child(Self::settings_section(
            "Updates",
            "Metadata signatures, asset hashes and version policy are verified before download. Installation is never silent.",
            palette,
            updates.into_any_element(),
        ));

        let mut remote = v_flex()
            .gap_2()
            .child(
                Checkbox::new("remote-management-enabled")
                    .label("Enable remote management (disabled by default)")
                    .checked(self.settings.remote_management.enabled)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.remote_management.enabled = *value;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Listening IP address"))
            .child(Input::new(&self.remote_address_input).w_full())
            .child(
                div()
                    .text_sm()
                    .child("Listening port (0 selects an available port)"),
            )
            .child(Input::new(&self.remote_port_input).w_full())
            .child(
                Checkbox::new("remote-management-allow-non-loopback")
                    .label("I explicitly approve a non-loopback listener")
                    .checked(self.settings.remote_management.allow_non_loopback)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.settings.remote_management.allow_non_loopback = *value;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("save-remote-management")
                    .label("Save remote management settings")
                    .on_click(cx.listener(|this, _, _, cx| this.save_remote_settings(cx))),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(format!(
                        "Service: {} · {}",
                        self.remote.state.as_str(),
                        self.remote
                            .listen_address
                            .as_deref()
                            .unwrap_or("not listening")
                    )),
            );
        if let Some(dashboard_url) = &self.remote.dashboard_url {
            remote = remote.child(
                div()
                    .text_xs()
                    .text_color(palette.accent)
                    .child(format!("Dashboard: {dashboard_url}")),
            );
        }
        remote = remote.child(
            div()
                .text_xs()
                .text_color(palette.text_muted)
                .child("Authentication is required. The token is stored separately with owner-only permissions and is never exported."),
        );
        page = page.child(Self::settings_section(
            "Remote management",
            "Optional local API and lightweight browser dashboard. Non-loopback access requires explicit approval.",
            palette,
            remote.into_any_element(),
        ));

        let browser = v_flex()
            .gap_2()
            .child(
                Checkbox::new("browser-integration")
                    .label("Enable browser integration")
                    .checked(self.phase4_settings.browser_integration_enabled)
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.phase4_settings.browser_integration_enabled = *value;
                        this.save_phase4_settings();
                        cx.notify();
                    })),
            )
            .child(div().text_sm().child("Loopback bridge port"))
            .child(
                RadioGroup::new("browser-bridge-port")
                    .children(["Automatic", "8765", "8766", "8767"])
                    .selected_index(self.browser_port_index())
                    .on_change(cx.listener(|this, value, _, cx| {
                        this.phase4_settings.browser_bridge_port = [0, 8765, 8766, 8767][*value];
                        this.save_phase4_settings();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("The bridge token is entered once in the extension and is not stored in these settings."),
            );
        page = page.child(Self::settings_section(
            "Browser",
            "Authenticated loopback transport preferences.",
            palette,
            browser.into_any_element(),
        ));

        let notification_preferences = v_flex()
            .gap_2()
            .child(self.notification_checkbox(
                "notify-download-completed",
                "Download completed",
                NotificationCategory::DownloadCompleted,
                cx,
            ))
            .child(self.notification_checkbox(
                "notify-download-failed",
                "Download failed",
                NotificationCategory::DownloadFailed,
                cx,
            ))
            .child(self.notification_checkbox(
                "notify-queue-completed",
                "Queue completed",
                NotificationCategory::QueueCompleted,
                cx,
            ))
            .child(self.notification_checkbox(
                "notify-scheduled-started",
                "Scheduled download started",
                NotificationCategory::ScheduledDownloadStarted,
                cx,
            ))
            .child(self.notification_checkbox(
                "notify-integrity-failed",
                "Integrity verification failed",
                NotificationCategory::IntegrityVerificationFailed,
                cx,
            ));
        page = page.child(Self::settings_section(
            "Notifications",
            "Categories use the platform notification port and cooldown preferences.",
            palette,
            notification_preferences.into_any_element(),
        ));

        let mut schedule_list = v_flex().gap_2();
        if self.schedules.is_empty() {
            schedule_list = schedule_list.child(
                div()
                    .text_sm()
                    .text_color(palette.text_muted)
                    .child("No saved schedules."),
            );
        } else {
            for (index, schedule) in self.schedules.iter().enumerate() {
                let id = schedule.id;
                let target = match schedule.target {
                    nexus_core::ScheduleTarget::Task(id) => format!("Task {id}"),
                    nexus_core::ScheduleTarget::Queue(id) => format!("Queue {id}"),
                };
                let label = format!(
                    "{} · {} · {} · {} unix-ms",
                    target,
                    schedule.action.as_str(),
                    schedule.timezone,
                    schedule.run_at.as_unix_millis()
                );
                schedule_list = schedule_list.child(
                    Checkbox::new(format!("schedule-enabled-{index}"))
                        .label(label)
                        .checked(schedule.enabled)
                        .on_change(cx.listener(move |this, value, _, cx| {
                            this.set_schedule_enabled(id, *value);
                            cx.notify();
                        })),
                );
            }
        }
        page = page.child(Self::settings_section(
            "Schedules",
            "Enable or disable persisted Phase 4 schedules.",
            palette,
            schedule_list.into_any_element(),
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
                        .child("Phase 5 · recovery, maintenance, signed updates and onboarding"),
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

    fn browser_port_index(&self) -> Option<usize> {
        [0, 8765, 8766, 8767]
            .into_iter()
            .position(|port| port == self.phase4_settings.browser_bridge_port)
    }

    fn notification_checkbox(
        &self,
        id: &'static str,
        label: &'static str,
        category: NotificationCategory,
        cx: &mut Context<Self>,
    ) -> Checkbox {
        let checked = match category {
            NotificationCategory::DownloadCompleted => {
                self.phase4_settings.notifications.download_completed
            }
            NotificationCategory::DownloadFailed => {
                self.phase4_settings.notifications.download_failed
            }
            NotificationCategory::QueueCompleted => {
                self.phase4_settings.notifications.queue_completed
            }
            NotificationCategory::ScheduledDownloadStarted => {
                self.phase4_settings
                    .notifications
                    .scheduled_download_started
            }
            NotificationCategory::IntegrityVerificationFailed => {
                self.phase4_settings
                    .notifications
                    .integrity_verification_failed
            }
        };
        Checkbox::new(id)
            .label(label)
            .checked(checked)
            .on_change(cx.listener(move |this, value, _, cx| {
                this.set_notification_preference(category, *value);
                this.save_phase4_settings();
                cx.notify();
            }))
    }

    fn set_notification_preference(&mut self, category: NotificationCategory, allowed: bool) {
        match category {
            NotificationCategory::DownloadCompleted => {
                self.phase4_settings.notifications.download_completed = allowed;
            }
            NotificationCategory::DownloadFailed => {
                self.phase4_settings.notifications.download_failed = allowed;
            }
            NotificationCategory::QueueCompleted => {
                self.phase4_settings.notifications.queue_completed = allowed;
            }
            NotificationCategory::ScheduledDownloadStarted => {
                self.phase4_settings
                    .notifications
                    .scheduled_download_started = allowed;
            }
            NotificationCategory::IntegrityVerificationFailed => {
                self.phase4_settings
                    .notifications
                    .integrity_verification_failed = allowed;
            }
        }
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
        [1, 2, 4, 8, 16, 32]
            .into_iter()
            .position(|segments| segments == self.settings.max_segments_per_download)
    }

    fn global_connections_index(&self) -> Option<usize> {
        [16, 32, 64, 128, 256]
            .into_iter()
            .position(|connections| connections == self.settings.max_global_connections)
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
