use crate::phase6::{ExtensionManifest, MAX_REMOTE_RULES, Phase6Error, RemoteRule};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    /// Resolve System using the operating system/window appearance supplied by
    /// the UI layer. The domain remains independent of GPUI.
    pub const fn resolve(self, system_is_dark: bool) -> Self {
        match self {
            Self::System if system_is_dark => Self::Dark,
            Self::System => Self::Light,
            explicit => explicit,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    #[default]
    Beta,
}

impl UpdateChannel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ApplicationConfig {
    pub name: String,
    pub theme: ThemePreference,
    pub start_minimized: bool,
    pub launch_at_login: bool,
}

impl Default for ApplicationConfig {
    fn default() -> Self {
        Self {
            name: "BloodFlow".to_owned(),
            theme: ThemePreference::System,
            start_minimized: false,
            launch_at_login: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DownloadsConfig {
    /// Empty means that the platform-provided default directory is used.
    pub default_directory: PathBuf,
    pub max_concurrent_downloads: u8,
    /// Upper bound on connections/segments per download (1 = single-stream
    /// only). Adaptive mode may use fewer connections as conditions require.
    pub max_segments_per_download: u8,
    /// Start with a conservative connection count and ramp using measured
    /// throughput. When false, use the configured maximum immediately.
    pub adaptive_connections: bool,
    /// Upper bound on active HTTP workers across all downloads. Zero is not
    /// permitted; this is independent of the concurrent-download limit.
    pub max_global_connections: u32,
    /// Files smaller than this are never segmented (bytes).
    pub min_segment_size_bytes: u64,
    /// Global speed cap in bytes/second; 0 means unlimited.
    pub global_speed_limit_bps: u64,
    /// Per-download speed cap in bytes/second; 0 means unlimited.
    pub per_download_speed_limit_bps: u64,
    pub connect_timeout_secs: u64,
    pub request_timeout_secs: u64,
    pub max_redirects: u8,
    pub max_retries: u32,
    /// Base delay (ms) for exponential-backoff retries.
    pub retry_base_delay_ms: u64,
    /// Remove the temporary partial file when a download is cancelled.
    pub delete_temp_on_cancel: bool,
    /// Interrupted active downloads are restored as Paused at startup.
    pub resume_on_startup: bool,
}

impl Default for DownloadsConfig {
    fn default() -> Self {
        Self {
            default_directory: PathBuf::new(),
            max_concurrent_downloads: 5,
            max_segments_per_download: 4,
            adaptive_connections: true,
            max_global_connections: 64,
            min_segment_size_bytes: 1_048_576,
            global_speed_limit_bps: 0,
            per_download_speed_limit_bps: 0,
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            max_redirects: 5,
            max_retries: 3,
            retry_base_delay_ms: 500,
            delete_temp_on_cancel: true,
            resume_on_startup: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceConfig {
    pub max_ui_update_interval_ms: u64,
    pub reduce_motion: bool,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            max_ui_update_interval_ms: 250,
            reduce_motion: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    pub level: LogLevel,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiagnosticsConfig {
    /// Maximum bytes in the current diagnostic log before rotation.
    pub retention_bytes: u64,
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self {
            retention_bytes: 4 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UpdateConfig {
    /// Automatic checks are opt-in. Downloading always requires a second,
    /// explicit user action; this flag never enables installation.
    pub automatic_checks: bool,
    pub channel: UpdateChannel,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            automatic_checks: false,
            channel: UpdateChannel::Beta,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageConfig {
    /// Empty means that the user must choose a backup destination.
    pub backup_directory: PathBuf,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            backup_directory: PathBuf::new(),
        }
    }
}

/// Resource and lifecycle limits for the independent BitTorrent engine.
/// Zero download/upload speed limits and zero seeding duration mean unlimited.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TorrentConfig {
    /// Global upper bound on peer connections across all torrents.
    pub max_peer_connections: u32,
    /// Upper bound on peer connections for one torrent.
    pub max_connections_per_torrent: u32,
    pub max_concurrent_torrents: u32,
    pub max_upload_speed_bps: u64,
    pub max_download_speed_bps: u64,
    pub enable_dht: bool,
    pub enable_trackers: bool,
    /// Seeding ratio in thousandths: 2000 means 2.0. Zero disables the ratio limit.
    pub seeding_ratio_per_mille: u32,
    /// Seeding time limit in seconds. Zero disables the duration limit.
    pub seeding_duration_secs: u64,
    pub disk_io_concurrency: u32,
}

impl Default for TorrentConfig {
    fn default() -> Self {
        Self {
            max_peer_connections: 512,
            max_connections_per_torrent: 64,
            max_concurrent_torrents: 4,
            max_upload_speed_bps: 0,
            max_download_speed_bps: 0,
            enable_dht: true,
            enable_trackers: true,
            seeding_ratio_per_mille: 2_000,
            seeding_duration_secs: 0,
            disk_io_concurrency: 4,
        }
    }
}

impl TorrentConfig {
    pub fn validate(&self) -> Result<(), ConfigValidationError> {
        if !(1..=4_096).contains(&self.max_peer_connections) {
            return Err(ConfigValidationError::InvalidTorrentPeerConnections(
                self.max_peer_connections,
            ));
        }
        if !(1..=256).contains(&self.max_connections_per_torrent)
            || self.max_connections_per_torrent > self.max_peer_connections
        {
            return Err(ConfigValidationError::InvalidTorrentConnectionsPerTorrent(
                self.max_connections_per_torrent,
            ));
        }
        if !(1..=64).contains(&self.max_concurrent_torrents) {
            return Err(ConfigValidationError::InvalidConcurrentTorrents(
                self.max_concurrent_torrents,
            ));
        }
        if !(1..=32).contains(&self.disk_io_concurrency) {
            return Err(ConfigValidationError::InvalidTorrentDiskIo(
                self.disk_io_concurrency,
            ));
        }
        if self.seeding_ratio_per_mille > 1_000_000 {
            return Err(ConfigValidationError::InvalidSeedingRatio(
                self.seeding_ratio_per_mille,
            ));
        }
        Ok(())
    }
}

/// Optional remote-management listener preferences. The authentication token
/// is deliberately not part of this serializable settings structure.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RemoteManagementSettings {
    /// Remote management is opt-in and is disabled by default.
    pub enabled: bool,
    /// An IP literal. The safe default is IPv4 loopback.
    pub listen_address: String,
    /// Zero asks the operating system for an available port.
    pub port: u16,
    /// Separate explicit approval required for any non-loopback listener.
    pub allow_non_loopback: bool,
}

impl Default for RemoteManagementSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            listen_address: "127.0.0.1".to_owned(),
            port: 0,
            allow_non_loopback: false,
        }
    }
}

impl RemoteManagementSettings {
    pub fn validate(&self) -> Result<(), ConfigValidationError> {
        let address = self
            .listen_address
            .parse::<std::net::IpAddr>()
            .map_err(|_| {
                ConfigValidationError::InvalidRemoteListenAddress(self.listen_address.clone())
            })?;
        if !address.is_loopback() {
            // The current transport is plaintext HTTP. An approval flag must
            // never make a LAN/public listener safe; TLS is required first.
            return Err(ConfigValidationError::RemoteExposureNotApproved);
        }
        Ok(())
    }

    pub fn is_loopback(&self) -> bool {
        self.listen_address
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
    }
}

/// Internal/runtime configuration loaded from an optional TOML file.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    pub application: ApplicationConfig,
    pub downloads: DownloadsConfig,
    pub performance: PerformanceConfig,
    pub logging: LoggingConfig,
    pub diagnostics: DiagnosticsConfig,
    pub updates: UpdateConfig,
    pub storage: StorageConfig,
    pub torrent: TorrentConfig,
    pub remote_management: RemoteManagementSettings,
    #[serde(default)]
    pub remote_rules: Vec<RemoteRule>,
    #[serde(default)]
    pub extensions: Vec<ExtensionManifest>,
}

/// The subset a user can change at runtime and persist in SQLite.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserSettings {
    pub theme: ThemePreference,
    pub default_directory: PathBuf,
    pub start_minimized: bool,
    pub launch_at_login: bool,
    pub reduce_motion: bool,
    pub ui_update_interval_ms: u64,
    pub log_level: LogLevel,
    pub max_concurrent_downloads: u8,
    pub max_segments_per_download: u8,
    pub adaptive_connections: bool,
    pub max_global_connections: u32,
    pub min_segment_size_bytes: u64,
    pub global_speed_limit_bps: u64,
    pub per_download_speed_limit_bps: u64,
    pub max_retries: u32,
    pub connect_timeout_secs: u64,
    pub request_timeout_secs: u64,
    pub max_redirects: u8,
    pub retry_base_delay_ms: u64,
    pub delete_temp_on_cancel: bool,
    pub resume_on_startup: bool,
    pub torrent: TorrentConfig,
    pub onboarding_completed: bool,
    pub automatic_update_checks: bool,
    pub update_channel: UpdateChannel,
    pub diagnostics_retention_bytes: u64,
    pub backup_directory: PathBuf,
    pub remote_management: RemoteManagementSettings,
    #[serde(default)]
    pub remote_rules: Vec<RemoteRule>,
    #[serde(default)]
    pub extensions: Vec<ExtensionManifest>,
}

impl Default for UserSettings {
    fn default() -> Self {
        let config = AppConfig::default();
        Self::from_config(&config)
    }
}

impl UserSettings {
    pub fn from_config(config: &AppConfig) -> Self {
        Self {
            theme: config.application.theme,
            default_directory: config.downloads.default_directory.clone(),
            start_minimized: config.application.start_minimized,
            launch_at_login: config.application.launch_at_login,
            reduce_motion: config.performance.reduce_motion,
            ui_update_interval_ms: config.performance.max_ui_update_interval_ms,
            log_level: config.logging.level,
            max_concurrent_downloads: config.downloads.max_concurrent_downloads,
            max_segments_per_download: config.downloads.max_segments_per_download,
            adaptive_connections: config.downloads.adaptive_connections,
            max_global_connections: config.downloads.max_global_connections,
            min_segment_size_bytes: config.downloads.min_segment_size_bytes,
            global_speed_limit_bps: config.downloads.global_speed_limit_bps,
            per_download_speed_limit_bps: config.downloads.per_download_speed_limit_bps,
            max_retries: config.downloads.max_retries,
            connect_timeout_secs: config.downloads.connect_timeout_secs,
            request_timeout_secs: config.downloads.request_timeout_secs,
            max_redirects: config.downloads.max_redirects,
            retry_base_delay_ms: config.downloads.retry_base_delay_ms,
            delete_temp_on_cancel: config.downloads.delete_temp_on_cancel,
            resume_on_startup: config.downloads.resume_on_startup,
            torrent: config.torrent.clone(),
            onboarding_completed: false,
            automatic_update_checks: config.updates.automatic_checks,
            update_channel: config.updates.channel,
            diagnostics_retention_bytes: config.diagnostics.retention_bytes,
            backup_directory: config.storage.backup_directory.clone(),
            remote_management: config.remote_management.clone(),
            remote_rules: config.remote_rules.clone(),
            extensions: config.extensions.clone(),
        }
    }

    pub fn apply_to_config(&self, config: &mut AppConfig) {
        config.application.theme = self.theme;
        config.application.start_minimized = self.start_minimized;
        config.application.launch_at_login = self.launch_at_login;
        config.downloads.default_directory = self.default_directory.clone();
        config.downloads.max_concurrent_downloads = self.max_concurrent_downloads;
        config.downloads.max_segments_per_download = self.max_segments_per_download;
        config.downloads.adaptive_connections = self.adaptive_connections;
        config.downloads.max_global_connections = self.max_global_connections;
        config.downloads.min_segment_size_bytes = self.min_segment_size_bytes;
        config.downloads.global_speed_limit_bps = self.global_speed_limit_bps;
        config.downloads.per_download_speed_limit_bps = self.per_download_speed_limit_bps;
        config.downloads.max_retries = self.max_retries;
        config.downloads.connect_timeout_secs = self.connect_timeout_secs;
        config.downloads.request_timeout_secs = self.request_timeout_secs;
        config.downloads.max_redirects = self.max_redirects;
        config.downloads.retry_base_delay_ms = self.retry_base_delay_ms;
        config.downloads.delete_temp_on_cancel = self.delete_temp_on_cancel;
        config.downloads.resume_on_startup = self.resume_on_startup;
        config.torrent = self.torrent.clone();
        config.performance.reduce_motion = self.reduce_motion;
        config.performance.max_ui_update_interval_ms = self.ui_update_interval_ms;
        config.logging.level = self.log_level;
        config.updates.automatic_checks = self.automatic_update_checks;
        config.updates.channel = self.update_channel;
        config.diagnostics.retention_bytes = self.diagnostics_retention_bytes;
        config.storage.backup_directory = self.backup_directory.clone();
        config.remote_management = self.remote_management.clone();
        config.remote_rules = self.remote_rules.clone();
        config.extensions = self.extensions.clone();
        // Onboarding is application state, not a file-configuration default.
    }

    pub fn validate(&self) -> Result<(), ConfigValidationError> {
        validate_interval(self.ui_update_interval_ms)?;
        DownloadsConfig::from_settings(self).validate()?;
        validate_diagnostics_retention(self.diagnostics_retention_bytes)?;
        self.torrent.validate()?;
        self.remote_management.validate()?;
        validate_phase6_policy(&self.remote_rules, &self.extensions)?;
        Ok(())
    }
}

impl DownloadsConfig {
    pub fn validate(&self) -> Result<(), ConfigValidationError> {
        Self::validate_values(
            self.max_concurrent_downloads,
            self.max_segments_per_download,
            self.min_segment_size_bytes,
        )?;
        if self.max_global_connections == 0 || self.max_global_connections > 1_024 {
            return Err(ConfigValidationError::InvalidGlobalConnections(
                self.max_global_connections,
            ));
        }
        if self.connect_timeout_secs == 0 || self.connect_timeout_secs > 300 {
            return Err(ConfigValidationError::InvalidTimeout(
                self.connect_timeout_secs,
            ));
        }
        if self.request_timeout_secs == 0 || self.request_timeout_secs > 86_400 {
            return Err(ConfigValidationError::InvalidTimeout(
                self.request_timeout_secs,
            ));
        }
        if self.max_redirects > 20 {
            return Err(ConfigValidationError::InvalidRedirects(self.max_redirects));
        }
        if self.max_retries > 10 {
            return Err(ConfigValidationError::InvalidRetries(self.max_retries));
        }
        if self.retry_base_delay_ms == 0 || self.retry_base_delay_ms > 60_000 {
            return Err(ConfigValidationError::InvalidRetryDelay(
                self.retry_base_delay_ms,
            ));
        }
        Ok(())
    }

    /// Build transfer settings from persisted user settings. Timeouts,
    /// redirect limits and retry delay keep workspace defaults; only the
    /// values the settings screen edits come from `UserSettings`.
    pub fn from_settings(settings: &UserSettings) -> Self {
        Self {
            default_directory: settings.default_directory.clone(),
            max_concurrent_downloads: settings.max_concurrent_downloads,
            max_segments_per_download: settings.max_segments_per_download,
            adaptive_connections: settings.adaptive_connections,
            max_global_connections: settings.max_global_connections,
            min_segment_size_bytes: settings.min_segment_size_bytes,
            global_speed_limit_bps: settings.global_speed_limit_bps,
            per_download_speed_limit_bps: settings.per_download_speed_limit_bps,
            connect_timeout_secs: settings.connect_timeout_secs,
            request_timeout_secs: settings.request_timeout_secs,
            max_redirects: settings.max_redirects,
            max_retries: settings.max_retries,
            retry_base_delay_ms: settings.retry_base_delay_ms,
            delete_temp_on_cancel: settings.delete_temp_on_cancel,
            resume_on_startup: settings.resume_on_startup,
        }
    }
}

impl AppConfig {
    pub fn user_settings(&self) -> UserSettings {
        UserSettings::from_config(self)
    }

    pub fn validate(&self) -> Result<(), ConfigValidationError> {
        if self.application.name.trim().is_empty() {
            return Err(ConfigValidationError::EmptyApplicationName);
        }
        self.downloads.validate()?;
        validate_interval(self.performance.max_ui_update_interval_ms)?;
        validate_diagnostics_retention(self.diagnostics.retention_bytes)?;
        self.torrent.validate()?;
        self.remote_management.validate()?;
        validate_phase6_policy(&self.remote_rules, &self.extensions)?;
        Ok(())
    }

    /// Load configuration from disk. A missing file is a normal first-run
    /// case; malformed or invalid files are reported to the caller.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let source = match fs::read_to_string(path) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConfigError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        let config: Self = toml::from_str(&source).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        config
            .validate()
            .map_err(|source| ConfigError::Validation {
                path: path.to_path_buf(),
                source,
            })?;
        Ok(config)
    }
}

fn validate_phase6_policy(
    rules: &[RemoteRule],
    extensions: &[ExtensionManifest],
) -> Result<(), ConfigValidationError> {
    let result = (|| -> Result<(), Phase6Error> {
        if rules.len() > MAX_REMOTE_RULES {
            return Err(Phase6Error::Invalid(format!(
                "at most {MAX_REMOTE_RULES} rules are supported"
            )));
        }
        let mut rule_ids = std::collections::HashSet::new();
        for rule in rules {
            rule.validate()?;
            if !rule_ids.insert(rule.id) {
                return Err(Phase6Error::DuplicateId(rule.id.to_string()));
            }
        }
        let mut extension_ids = std::collections::HashSet::new();
        for extension in extensions {
            extension.validate()?;
            if !extension_ids.insert(extension.id.clone()) {
                return Err(Phase6Error::DuplicateId(extension.id.clone()));
            }
        }
        Ok(())
    })();
    result.map_err(|error| ConfigValidationError::InvalidPhase6Policy(error.to_string()))
}

fn validate_interval(interval: u64) -> Result<(), ConfigValidationError> {
    if !(16..=5_000).contains(&interval) {
        return Err(ConfigValidationError::InvalidUpdateInterval(interval));
    }
    Ok(())
}

fn validate_diagnostics_retention(bytes: u64) -> Result<(), ConfigValidationError> {
    if !(64 * 1024..=64 * 1024 * 1024).contains(&bytes) {
        return Err(ConfigValidationError::InvalidDiagnosticsRetention(bytes));
    }
    Ok(())
}

impl DownloadsConfig {
    pub fn validate_values(
        max_concurrent: u8,
        max_segments: u8,
        min_segment_size: u64,
    ) -> Result<(), ConfigValidationError> {
        if !(1..=64).contains(&max_concurrent) {
            return Err(ConfigValidationError::InvalidConcurrency(max_concurrent));
        }
        if !(1..=32).contains(&max_segments) {
            return Err(ConfigValidationError::InvalidSegments(max_segments));
        }
        if min_segment_size < 65_536 {
            return Err(ConfigValidationError::InvalidSegmentSize(min_segment_size));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ConfigValidationError {
    #[error("application.name cannot be empty")]
    EmptyApplicationName,
    #[error("downloads.max_concurrent_downloads must be between 1 and 64, got {0}")]
    InvalidConcurrency(u8),
    #[error("downloads.max_segments_per_download must be between 1 and 32, got {0}")]
    InvalidSegments(u8),
    #[error("downloads.max_global_connections must be between 1 and 1024, got {0}")]
    InvalidGlobalConnections(u32),
    #[error("downloads.min_segment_size_bytes must be at least 65536, got {0}")]
    InvalidSegmentSize(u64),
    #[error("timeout must be between 1 and 86400 seconds, got {0}")]
    InvalidTimeout(u64),
    #[error("downloads.max_redirects must be between 0 and 20, got {0}")]
    InvalidRedirects(u8),
    #[error("downloads.max_retries must be between 0 and 10, got {0}")]
    InvalidRetries(u32),
    #[error("downloads.retry_base_delay_ms must be between 1 and 60000, got {0}")]
    InvalidRetryDelay(u64),
    #[error("diagnostics.retention_bytes must be between 65536 and 67108864, got {0}")]
    InvalidDiagnosticsRetention(u64),
    #[error("performance.max_ui_update_interval_ms must be between 16 and 5000, got {0}")]
    InvalidUpdateInterval(u64),
    #[error("torrent.max_peer_connections must be between 1 and 4096, got {0}")]
    InvalidTorrentPeerConnections(u32),
    #[error(
        "torrent.max_connections_per_torrent must be between 1 and 256 and no greater than max_peer_connections, got {0}"
    )]
    InvalidTorrentConnectionsPerTorrent(u32),
    #[error("torrent.max_concurrent_torrents must be between 1 and 64, got {0}")]
    InvalidConcurrentTorrents(u32),
    #[error("torrent.disk_io_concurrency must be between 1 and 32, got {0}")]
    InvalidTorrentDiskIo(u32),
    #[error("torrent.seeding_ratio_per_mille cannot exceed 1000000, got {0}")]
    InvalidSeedingRatio(u32),
    #[error("remote_management.listen_address must be an IP literal")]
    InvalidRemoteListenAddress(String),
    #[error("remote management requires a loopback listener until TLS is available")]
    RemoteExposureNotApproved,
    #[error("invalid Phase 6 policy: {0}")]
    InvalidPhase6Policy(String),
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not read configuration {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("could not parse configuration {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: Box<toml::de::Error>,
    },
    #[error("invalid configuration {path}: {source}")]
    Validation {
        path: PathBuf,
        #[source]
        source: ConfigValidationError,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
[application]
name = "BloodFlow"
theme = "dark"
start_minimized = true

[downloads]
default_directory = "/tmp/nexus"
max_concurrent_downloads = 3

[performance]
max_ui_update_interval_ms = 100

[logging]
level = "debug"
"#;

    #[test]
    fn parses_typed_toml_and_validates() {
        let config: AppConfig = toml::from_str(VALID).unwrap();
        config.validate().unwrap();
        assert_eq!(config.application.theme, ThemePreference::Dark);
        assert_eq!(config.downloads.max_concurrent_downloads, 3);
        assert_eq!(config.user_settings().ui_update_interval_ms, 100);
    }

    #[test]
    fn missing_file_uses_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let config = AppConfig::load(directory.path().join("missing.toml")).unwrap();
        assert_eq!(config, AppConfig::default());
    }

    #[test]
    fn invalid_values_are_not_silently_accepted() {
        let error =
            toml::from_str::<AppConfig>("[downloads]\nmax_concurrent_downloads = 0\n").unwrap();
        assert!(matches!(
            error.validate(),
            Err(ConfigValidationError::InvalidConcurrency(0))
        ));
        let error =
            toml::from_str::<AppConfig>("[performance]\nmax_ui_update_interval_ms = 1\n").unwrap();
        assert!(matches!(
            error.validate(),
            Err(ConfigValidationError::InvalidUpdateInterval(1))
        ));
    }

    #[test]
    fn adaptive_connection_limits_validate_and_legacy_defaults() {
        let mut config = DownloadsConfig {
            max_segments_per_download: 32,
            max_global_connections: 64,
            ..DownloadsConfig::default()
        };
        config.validate().unwrap();
        config.max_segments_per_download = 33;
        assert!(matches!(
            config.validate(),
            Err(ConfigValidationError::InvalidSegments(33))
        ));
        config.max_segments_per_download = 4;
        config.max_global_connections = 0;
        assert!(matches!(
            config.validate(),
            Err(ConfigValidationError::InvalidGlobalConnections(0))
        ));

        let legacy: UserSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.adaptive_connections);
        assert_eq!(legacy.max_global_connections, 64);
    }

    #[test]
    fn settings_round_trip_and_theme_resolution() {
        let settings = UserSettings {
            theme: ThemePreference::System,
            ..UserSettings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            serde_json::from_str::<UserSettings>(&json).unwrap(),
            settings
        );
        assert_eq!(ThemePreference::System.resolve(true), ThemePreference::Dark);
        assert_eq!(
            ThemePreference::System.resolve(false),
            ThemePreference::Light
        );
        assert_eq!(ThemePreference::Dark.resolve(false), ThemePreference::Dark);
    }

    #[test]
    fn torrent_configuration_defaults_and_validates() {
        let config = AppConfig::default();
        config.validate().unwrap();
        assert_eq!(config.torrent, TorrentConfig::default());
        assert_eq!(config.user_settings().torrent, TorrentConfig::default());

        let invalid = TorrentConfig {
            max_connections_per_torrent: 0,
            ..TorrentConfig::default()
        };
        assert!(matches!(
            invalid.validate(),
            Err(ConfigValidationError::InvalidTorrentConnectionsPerTorrent(
                0
            ))
        ));
        let invalid = TorrentConfig {
            disk_io_concurrency: 0,
            ..TorrentConfig::default()
        };
        assert!(matches!(
            invalid.validate(),
            Err(ConfigValidationError::InvalidTorrentDiskIo(0))
        ));
    }

    #[test]
    fn legacy_settings_json_receives_torrent_defaults() {
        let settings: UserSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings, UserSettings::default());
        assert_eq!(settings.torrent, TorrentConfig::default());
    }

    #[test]
    fn startup_preferences_round_trip() {
        let settings = UserSettings {
            start_minimized: true,
            launch_at_login: true,
            ..UserSettings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let restored: UserSettings = serde_json::from_str(&json).unwrap();
        assert!(restored.start_minimized);
        assert!(restored.launch_at_login);
    }
}
