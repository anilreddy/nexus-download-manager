//! Versioned, redacted metadata backup and preview-first import planning.
//!
//! This module does not start downloads or write application state. The
//! desktop worker applies a validated plan only after an explicit user action.

use nexus_core::{
    DownloadProtocol, DownloadTask, Phase6Error, REMOTE_BACKUP_VERSION, RemoteBackup,
    RemoteBackupDownload, RemoteBackupPreview, UserSettings, duplicate_key,
};
use std::{
    collections::HashSet,
    fs,
    io::Write as _,
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum TransferError {
    #[error("invalid remote backup: {0}")]
    Invalid(String),
    #[error("could not access remote backup {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not serialize remote backup: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl From<Phase6Error> for TransferError {
    fn from(error: Phase6Error) -> Self {
        Self::Invalid(error.to_string())
    }
}

impl TransferError {
    fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Build a snapshot without starting any transfer. `selected = None` selects
/// all tasks; `Some(ids)` selects exactly those IDs. Terminal history is only
/// included when `include_history` is true.
pub fn create_backup(
    tasks: &[DownloadTask],
    settings: &UserSettings,
    selected: Option<&HashSet<Uuid>>,
    include_history: bool,
) -> RemoteBackup {
    let mut backup = RemoteBackup {
        version: REMOTE_BACKUP_VERSION,
        downloads: Vec::new(),
        settings: settings.clone(),
        secrets_redacted: false,
    };
    for task in tasks {
        if selected.is_some_and(|ids| !ids.contains(&task.id))
            || (!include_history && task.status.is_terminal())
        {
            continue;
        }
        let mut download = RemoteBackupDownload::from_task(task);
        let (source, redacted) = redact_source(&task.source_uri);
        download.source_uri = source;
        download.source_redacted = redacted;
        backup.secrets_redacted |= redacted;
        backup.downloads.push(download);
    }
    backup
}

/// Parse and migrate a bounded backup byte sequence. Version zero is the
/// initial unversioned preview format and is migrated to the current envelope;
/// unknown future versions are rejected rather than guessed at.
pub fn decode_backup(bytes: &[u8]) -> Result<RemoteBackup, TransferError> {
    if bytes.len() > nexus_core::MAX_REMOTE_BACKUP_BYTES {
        return Err(TransferError::Invalid(
            "backup exceeds the bounded payload size".to_owned(),
        ));
    }
    let mut backup: RemoteBackup = serde_json::from_slice(bytes)?;
    if backup.version == 0 {
        backup.version = REMOTE_BACKUP_VERSION;
    }
    backup.validate()?;
    Ok(backup)
}

pub fn encode_backup(backup: &RemoteBackup) -> Result<Vec<u8>, TransferError> {
    backup.validate()?;
    let bytes = serde_json::to_vec_pretty(backup)?;
    if bytes.len() > nexus_core::MAX_REMOTE_BACKUP_BYTES {
        return Err(TransferError::Invalid(
            "encoded backup exceeds the bounded payload size".to_owned(),
        ));
    }
    Ok(bytes)
}

pub fn read_backup(path: &Path) -> Result<RemoteBackup, TransferError> {
    let length = fs::metadata(path)
        .map_err(|error| TransferError::io(path, error))?
        .len();
    if length > nexus_core::MAX_REMOTE_BACKUP_BYTES as u64 {
        return Err(TransferError::Invalid(
            "backup file exceeds the bounded payload size".to_owned(),
        ));
    }
    let bytes = fs::read(path).map_err(|error| TransferError::io(path, error))?;
    decode_backup(&bytes)
}

/// Write a complete JSON document beside the destination and atomically
/// persist it. A failed write leaves the previous complete file recoverable;
/// temporary files are removed by `NamedTempFile` on error.
pub fn write_backup(path: &Path, backup: &RemoteBackup) -> Result<(), TransferError> {
    let bytes = encode_backup(backup)?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| TransferError::io(parent, error))?;
    let mut temporary =
        NamedTempFile::new_in(parent).map_err(|error| TransferError::io(parent, error))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| TransferError::io(temporary.path(), error))?;
    }
    temporary
        .as_file_mut()
        .write_all(&bytes)
        .map_err(|error| TransferError::io(temporary.path(), error))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| TransferError::io(temporary.path(), error))?;
    temporary
        .persist(path)
        .map_err(|error| TransferError::io(path, error.error))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|error| TransferError::io(path, error))?;
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteBackupImportPlan {
    pub tasks: Vec<DownloadTask>,
    pub settings: UserSettings,
    pub preview: RemoteBackupPreview,
    /// Canonical root used for destination checks. Apply rejects a plan if the
    /// configured root changed after the preview.
    pub current_root: PathBuf,
}

/// Produce a side-effect-free import plan. Unsafe/redacted entries and
/// duplicates are reported and skipped. Imported path preferences are not
/// allowed to redirect subsequent remote writes; the current local paths are
/// retained and the difference is surfaced in the preview warnings.
pub fn plan_import(
    backup: &RemoteBackup,
    existing: &[DownloadTask],
    current_root: &Path,
    current_settings: &UserSettings,
) -> Result<RemoteBackupImportPlan, TransferError> {
    backup.validate()?;
    let mut preview = RemoteBackupPreview {
        version: backup.version,
        download_count: backup.downloads.len(),
        ..RemoteBackupPreview::default()
    };
    let mut ids = existing.iter().map(|task| task.id).collect::<HashSet<_>>();
    let mut keys = existing
        .iter()
        .map(|task| duplicate_key(&task.source_uri))
        .collect::<HashSet<_>>();
    let mut tasks = Vec::new();
    for download in &backup.downloads {
        if download.source_redacted {
            preview.skipped_count += 1;
            preview.warnings.push(format!(
                "Skipped {} because its source contained redacted credentials.",
                download.filename
            ));
            continue;
        }
        if !import_source_is_allowed(download) {
            preview.skipped_count += 1;
            preview.warnings.push(format!(
                "Skipped {} because its source is not safe for a strict import.",
                download.filename
            ));
            continue;
        }
        let key = duplicate_key(&download.source_uri);
        if ids.contains(&download.id) || keys.contains(&key) {
            preview.duplicate_count += 1;
            continue;
        }
        let Some(destination) = import_destination(download, current_root) else {
            preview.skipped_count += 1;
            preview.warnings.push(format!(
                "Skipped {} because its destination is outside the current download root.",
                download.filename
            ));
            continue;
        };
        let mut task = download.to_task(destination)?;
        // Backup import arrives through the remote management boundary. Do
        // not let an imported legacy record silently select compatibility
        // networking when the user later resumes it.
        task.resume.strict_network = true;
        ids.insert(task.id);
        keys.insert(duplicate_key(&task.source_uri));
        tasks.push(task);
    }
    preview.import_count = tasks.len();

    let mut settings = backup.settings.clone();
    if settings.default_directory != current_settings.default_directory
        || settings.backup_directory != current_settings.backup_directory
    {
        preview.warnings.push(
            "Imported path preferences were not applied; current local paths were retained."
                .to_owned(),
        );
    }
    settings.default_directory = current_settings.default_directory.clone();
    settings.backup_directory = current_settings.backup_directory.clone();
    // Listener exposure and onboarding are local security/state decisions, not
    // portable backup payloads. They remain under the current user's control.
    if settings.remote_management != current_settings.remote_management {
        preview
            .warnings
            .push("Imported listener settings were not applied; current remote management settings were retained.".to_owned());
    }
    settings.remote_management = current_settings.remote_management.clone();
    settings.onboarding_completed = current_settings.onboarding_completed;
    settings
        .validate()
        .map_err(|error| TransferError::Invalid(error.to_string()))?;
    Ok(RemoteBackupImportPlan {
        tasks,
        settings,
        preview,
        current_root: current_root.to_path_buf(),
    })
}

fn import_source_is_allowed(download: &RemoteBackupDownload) -> bool {
    let Ok(url) = url::Url::parse(download.source_uri.trim()) else {
        return false;
    };
    if url.scheme() == "file" {
        return false;
    }
    if matches!(url.scheme(), "http" | "https")
        && (!url.username().is_empty()
            || url.password().is_some()
            || !nexus_core::is_public_http_url(&url))
    {
        return false;
    }
    if download.protocol == DownloadProtocol::BitTorrent
        && url.scheme() == "magnet"
        && url.query_pairs().any(|(key, _)| key == "tr")
    {
        // Strict torrent tasks do not use the upstream tracker network stack.
        return false;
    }
    // A crafted backup can clear `source_redacted`; never trust that flag as
    // proof that userinfo or a recognized sensitive query is absent.
    !redact_source(&download.source_uri).1
}

fn import_destination(download: &RemoteBackupDownload, root: &Path) -> Option<PathBuf> {
    let relative = if download.destination.is_absolute() {
        download.destination.strip_prefix(root).ok()?
    } else {
        &download.destination
    };
    if relative.as_os_str().is_empty() {
        return Some(root.to_path_buf());
    }
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    Some(root.join(relative))
}

/// Remove URL userinfo and sensitive query values without logging the original
/// credential. The boolean tells the import planner that the source must not be
/// reused as a download URL.
pub fn redact_source(source: &str) -> (String, bool) {
    let Ok(mut url) = url::Url::parse(source) else {
        return (source.to_owned(), false);
    };
    let mut redacted = false;
    if matches!(url.scheme(), "http" | "https")
        && (!url.username().is_empty() || url.password().is_some())
    {
        let _ = url.set_username("");
        let _ = url.set_password(None);
        redacted = true;
    }
    let pairs = url
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect::<Vec<_>>();
    if pairs
        .iter()
        .any(|(key, value)| sensitive_query_key(key) || (key == "tr" && redact_http_url(value).1))
    {
        url.query_pairs_mut().clear();
        {
            let mut query = url.query_pairs_mut();
            for (key, value) in pairs {
                let value = if sensitive_query_key(&key) {
                    "<redacted>".to_owned()
                } else if key == "tr" {
                    redact_http_url(&value).0
                } else {
                    value
                };
                query.append_pair(&key, &value);
            }
        }
        redacted = true;
    }
    (url.to_string(), redacted)
}

fn redact_http_url(value: &str) -> (String, bool) {
    let Ok(mut url) = url::Url::parse(value) else {
        return (value.to_owned(), false);
    };
    if matches!(url.scheme(), "http" | "https")
        && (!url.username().is_empty() || url.password().is_some())
    {
        let _ = url.set_username("");
        let _ = url.set_password(None);
        return (url.to_string(), true);
    }
    (value.to_owned(), false)
}

fn sensitive_query_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "auth",
        "signature",
        "sig",
        "key",
    ]
    .iter()
    .any(|needle| key.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_core::{DownloadProtocol, DownloadStatus};

    fn task() -> DownloadTask {
        let mut task = DownloadTask::new(
            "file.zip",
            "https://example.com/file.zip",
            DownloadProtocol::Https,
            "/downloads",
        )
        .unwrap();
        // The public constructor rejects credentials. Build a valid task first
        // so this redaction test can exercise the backup boundary itself.
        task.source_uri = "https://user:secret@example.com/file.zip".to_owned();
        task
    }

    #[test]
    fn backup_round_trip_redacts_credentials_and_skips_them_on_import() {
        let task = task();
        let settings = UserSettings::default();
        let backup = create_backup(&[task], &settings, None, true);
        assert!(backup.secrets_redacted);
        assert!(backup.downloads[0].source_redacted);
        assert!(!backup.downloads[0].source_uri.contains("secret"));
        let encoded = encode_backup(&backup).unwrap();
        let decoded = decode_backup(&encoded).unwrap();
        let plan = plan_import(
            &decoded,
            &[],
            Path::new("/downloads"),
            &UserSettings::default(),
        )
        .unwrap();
        assert_eq!(plan.preview.skipped_count, 1);
        assert!(plan.tasks.is_empty());
    }

    #[test]
    fn crafted_backup_cannot_bypass_source_redaction_or_public_policy() {
        for source in [
            "http://127.0.0.1/file.zip",
            "http://127.0.0.1/file.torrent",
            "http://[::1]/file.zip",
            "https://user:secret@example.com/file.zip",
            "https://example.com/file.zip?token=secret",
        ] {
            let mut task = task();
            task.source_uri = source.to_owned();
            let mut backup = create_backup(&[task], &UserSettings::default(), None, true);
            let download = &mut backup.downloads[0];
            download.source_uri = source.to_owned();
            download.source_redacted = false;

            let result = plan_import(
                &backup,
                &[],
                Path::new("/downloads"),
                &UserSettings::default(),
            );
            match result {
                Ok(plan) => {
                    assert_eq!(plan.preview.skipped_count, 1, "accepted {source}");
                    assert!(plan.tasks.is_empty(), "accepted {source}");
                    assert!(!plan.preview.warnings.join(" ").contains("secret"));
                }
                Err(error) => {
                    // Backup-wide validation may reject a malformed or
                    // credential-bearing entry before preview planning. That
                    // is also safe, but it must not disclose the source.
                    assert!(!error.to_string().contains("secret"), "{source}");
                }
            }
        }
    }

    #[test]
    fn crafted_torrent_sources_cannot_bypass_import_policy() {
        let mut file_task = task();
        file_task.protocol = DownloadProtocol::BitTorrent;
        file_task.source_uri = "FILE:///tmp/secret.torrent".to_owned();
        let file_backup = create_backup(&[file_task], &UserSettings::default(), None, true);
        assert!(file_backup.validate().is_err());

        let mut magnet_task = task();
        magnet_task.protocol = DownloadProtocol::BitTorrent;
        magnet_task.source_uri = "magnet:?xt=urn:btih:cfe1119f124881ca70f7306f32e292194c88c195&tr=http://127.0.0.1/announce".to_owned();
        let magnet_backup = create_backup(&[magnet_task], &UserSettings::default(), None, true);
        let plan = plan_import(
            &magnet_backup,
            &[],
            Path::new("/downloads"),
            &UserSettings::default(),
        )
        .unwrap();
        assert!(plan.tasks.is_empty());
        assert_eq!(plan.preview.skipped_count, 1);
    }

    #[test]
    fn import_preserves_safe_relative_destinations_and_reports_duplicates() {
        let root = std::env::temp_dir().join("nexus-remote-import-test");
        let destination = root.join("nested");
        let mut task = task();
        task.source_uri = "https://example.com/file.zip".to_owned();
        task.destination = destination.clone();
        let backup = create_backup(&[task.clone()], &UserSettings::default(), None, true);
        let plan = plan_import(&backup, &[task], &root, &UserSettings::default()).unwrap();
        assert_eq!(plan.preview.duplicate_count, 1);
        assert!(plan.tasks.is_empty());

        let backup = create_backup(
            &[DownloadTask::new(
                "other.zip",
                "https://example.com/other.zip",
                DownloadProtocol::Https,
                destination.clone(),
            )
            .unwrap()],
            &UserSettings::default(),
            None,
            true,
        );
        let plan = plan_import(&backup, &[], &root, &UserSettings::default()).unwrap();
        assert_eq!(plan.tasks.len(), 1);
        assert_eq!(plan.tasks[0].destination, destination);
        assert!(plan.tasks[0].resume.strict_network);
    }

    #[test]
    fn future_versions_and_oversized_payloads_are_rejected() {
        let backup = RemoteBackup {
            version: 99,
            downloads: Vec::new(),
            settings: UserSettings::default(),
            secrets_redacted: false,
        };
        let bytes = serde_json::to_vec(&backup).unwrap();
        assert!(decode_backup(&bytes).is_err());
        assert!(decode_backup(&vec![b' '; nexus_core::MAX_REMOTE_BACKUP_BYTES + 1]).is_err());
    }

    #[test]
    fn atomic_write_replaces_a_complete_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("backup.json");
        let backup = create_backup(&[], &UserSettings::default(), None, true);
        write_backup(&path, &backup).unwrap();
        assert_eq!(read_backup(&path).unwrap(), backup);
        let mut changed = backup.clone();
        changed.settings.start_minimized = true;
        write_backup(&path, &changed).unwrap();
        assert_eq!(read_backup(&path).unwrap(), changed);
    }

    #[test]
    fn terminal_history_is_opt_in() {
        let mut task = task();
        task.source_uri = "https://example.com/file.zip".to_owned();
        task.status = DownloadStatus::Completed;
        let settings = UserSettings::default();
        assert!(
            create_backup(&[task.clone()], &settings, None, false)
                .downloads
                .is_empty()
        );
        assert_eq!(
            create_backup(&[task], &settings, None, true)
                .downloads
                .len(),
            1
        );
    }
}
