//! Deterministic Phase 6 policy and extension contracts.
//!
//! These types contain no I/O, GPUI, native-library loader, or network client.
//! They are intentionally small data contracts so validation and preview can be
//! tested without starting a download or a remote listener.

use super::{
    DownloadProtocol, DownloadStatus, DownloadTask, NotificationCategory, Priority, Timestamp,
    config::UserSettings,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};
use thiserror::Error;
use uuid::Uuid;

pub const MAX_REMOTE_RULES: usize = 64;
pub const MAX_RULE_ACTIONS: usize = 16;
pub const EXTENSION_MANIFEST_VERSION: u32 = 1;
pub const REMOTE_BACKUP_VERSION: u32 = 1;
pub const MAX_REMOTE_BACKUP_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_REMOTE_BACKUP_DOWNLOADS: usize = 1_000;

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum Phase6Error {
    #[error("invalid Phase 6 policy: {0}")]
    Invalid(String),
    #[error("duplicate Phase 6 identifier: {0}")]
    DuplicateId(String),
    #[error("unsupported Phase 6 contract version: {0}")]
    UnsupportedVersion(u32),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteRule {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    /// Larger values run first. Rule ID breaks ties deterministically.
    pub priority: i32,
    pub matcher: RemoteRuleMatcher,
    pub actions: Vec<RemoteRuleAction>,
}

impl RemoteRule {
    pub fn new(
        name: impl Into<String>,
        matcher: RemoteRuleMatcher,
        actions: Vec<RemoteRuleAction>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            enabled: true,
            priority: 0,
            matcher,
            actions,
        }
    }

    pub fn validate(&self) -> Result<(), Phase6Error> {
        validate_policy_text("rule name", &self.name, 120)?;
        match &self.matcher {
            RemoteRuleMatcher::FilenameContains(value)
            | RemoteRuleMatcher::SourceContains(value) => {
                validate_policy_text("rule matcher", value, 512)?;
            }
            RemoteRuleMatcher::Extension(value) => {
                validate_policy_text("rule extension", value, 32)?;
                if value.contains(['/', '\\']) || value.contains("..") {
                    return Err(Phase6Error::Invalid(
                        "rule extension must be a single filename extension".to_owned(),
                    ));
                }
            }
            RemoteRuleMatcher::Protocol(_) => {}
        }
        if self.actions.is_empty() || self.actions.len() > MAX_RULE_ACTIONS {
            return Err(Phase6Error::Invalid(format!(
                "a rule must contain between 1 and {MAX_RULE_ACTIONS} actions"
            )));
        }
        for action in &self.actions {
            match action {
                RemoteRuleAction::Destination(path) if !is_safe_relative_path(path) => {
                    return Err(Phase6Error::Invalid(
                        "rule destination must be a safe relative path".to_owned(),
                    ));
                }
                RemoteRuleAction::Bandwidth { queue_id, .. }
                | RemoteRuleAction::Priority { queue_id, .. }
                    if queue_id.is_nil() =>
                {
                    return Err(Phase6Error::Invalid(
                        "queue rule actions require a non-nil queue ID".to_owned(),
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn matches(&self, task: &DownloadTask) -> bool {
        match &self.matcher {
            RemoteRuleMatcher::FilenameContains(value) => task
                .filename
                .to_ascii_lowercase()
                .contains(&value.to_ascii_lowercase()),
            RemoteRuleMatcher::SourceContains(value) => task
                .source_uri
                .to_ascii_lowercase()
                .contains(&value.to_ascii_lowercase()),
            RemoteRuleMatcher::Extension(value) => task
                .filename
                .rsplit('.')
                .next()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(value)),
            RemoteRuleMatcher::Protocol(protocol) => task.protocol == *protocol,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum RemoteRuleMatcher {
    FilenameContains(String),
    SourceContains(String),
    Extension(String),
    Protocol(DownloadProtocol),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum RemoteRuleAction {
    Category(Uuid),
    /// Relative to the configured download root; never an arbitrary path.
    Destination(PathBuf),
    /// Apply a real queue bandwidth limit. Zero explicitly means unlimited.
    Bandwidth {
        bytes_per_second: u64,
        queue_id: Uuid,
    },
    /// Apply priority within an existing queue so scheduling uses the value.
    Priority {
        priority: Priority,
        queue_id: Uuid,
    },
    Notification {
        category: NotificationCategory,
        enabled: bool,
    },
}

impl RemoteRuleAction {
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Category(_) => "category",
            Self::Destination(_) => "destination",
            Self::Bandwidth { .. } => "bandwidth",
            Self::Priority { .. } => "priority",
            Self::Notification { .. } => "notification",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteRuleNotification {
    pub category: NotificationCategory,
    pub enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteRuleAuditEntry {
    pub sequence: u64,
    pub task_id: Uuid,
    pub rule_id: Uuid,
    pub action_index: usize,
    pub action: String,
    pub conflict: bool,
}

/// A side-effect-free preview of the policy that would be applied to a task.
/// The first action for a given destination/category/bandwidth/priority or
/// notification category wins; later conflicting actions are audited and not
/// applied. Non-conflicting actions from lower-priority rules still apply.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteRuleEvaluation {
    pub destination: Option<PathBuf>,
    pub category_id: Option<Uuid>,
    pub bandwidth_limit_bps: Option<u64>,
    pub bandwidth_queue_id: Option<Uuid>,
    pub priority: Option<Priority>,
    pub priority_queue_id: Option<Uuid>,
    pub notifications: Vec<RemoteRuleNotification>,
    pub matched_rule_ids: Vec<Uuid>,
    pub audit: Vec<RemoteRuleAuditEntry>,
}

pub fn evaluate_remote_rules(
    task: &DownloadTask,
    rules: &[RemoteRule],
) -> Result<RemoteRuleEvaluation, Phase6Error> {
    if rules.len() > MAX_REMOTE_RULES {
        return Err(Phase6Error::Invalid(format!(
            "at most {MAX_REMOTE_RULES} rules are supported"
        )));
    }
    let mut ids = HashSet::new();
    for rule in rules {
        rule.validate()?;
        if !ids.insert(rule.id) {
            return Err(Phase6Error::DuplicateId(rule.id.to_string()));
        }
    }
    let mut ordered = rules.iter().collect::<Vec<_>>();
    ordered.sort_by(|left, right| {
        right
            .priority
            .cmp(&left.priority)
            .then_with(|| left.id.cmp(&right.id))
    });

    let mut evaluation = RemoteRuleEvaluation::default();
    let mut destination_set = false;
    let mut category_set = false;
    let mut bandwidth_set = false;
    let mut priority_set = false;
    let mut sequence = 0_u64;
    for rule in ordered.into_iter().filter(|rule| rule.enabled) {
        if !rule.matches(task) {
            continue;
        }
        evaluation.matched_rule_ids.push(rule.id);
        for (action_index, action) in rule.actions.iter().enumerate() {
            let mut conflict = false;
            match action {
                RemoteRuleAction::Destination(path) => {
                    if destination_set {
                        conflict = true;
                    } else {
                        evaluation.destination = Some(path.clone());
                        destination_set = true;
                    }
                }
                RemoteRuleAction::Category(id) => {
                    if category_set {
                        conflict = true;
                    } else {
                        evaluation.category_id = Some(*id);
                        category_set = true;
                    }
                }
                RemoteRuleAction::Bandwidth {
                    bytes_per_second,
                    queue_id,
                } => {
                    if bandwidth_set {
                        conflict = true;
                    } else {
                        evaluation.bandwidth_limit_bps = Some(*bytes_per_second);
                        evaluation.bandwidth_queue_id = Some(*queue_id);
                        bandwidth_set = true;
                    }
                }
                RemoteRuleAction::Priority { priority, queue_id } => {
                    if priority_set {
                        conflict = true;
                    } else {
                        evaluation.priority = Some(*priority);
                        evaluation.priority_queue_id = Some(*queue_id);
                        priority_set = true;
                    }
                }
                RemoteRuleAction::Notification { category, enabled } => {
                    if evaluation
                        .notifications
                        .iter()
                        .any(|notification| notification.category == *category)
                    {
                        conflict = true;
                    } else {
                        evaluation.notifications.push(RemoteRuleNotification {
                            category: *category,
                            enabled: *enabled,
                        });
                    }
                }
            }
            evaluation.audit.push(RemoteRuleAuditEntry {
                sequence,
                task_id: task.id,
                rule_id: rule.id,
                action_index,
                action: action.kind().to_owned(),
                conflict,
            });
            sequence = sequence.saturating_add(1);
        }
    }
    Ok(evaluation)
}

fn validate_policy_text(field: &str, value: &str, maximum: usize) -> Result<(), Phase6Error> {
    if value.trim().is_empty()
        || value.len() > maximum
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(Phase6Error::Invalid(format!(
            "{field} is empty, too long, or contains controls"
        )));
    }
    Ok(())
}

fn is_safe_relative_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionCapability {
    DownloadListing,
    DownloadControl,
    Settings,
    Events,
    ImportExport,
    Rules,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionNetworkAccess {
    None,
    LoopbackOnly,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionTrustBoundary {
    pub network: ExtensionNetworkAccess,
    pub authentication_required: bool,
}

/// Declarative metadata only. Unknown fields such as `code`, `path`, or
/// `install_url` are rejected by serde, so a manifest cannot request native
/// code loading, automatic installation, or arbitrary filesystem access.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionManifest {
    pub id: String,
    pub version: u32,
    pub name: String,
    pub capabilities: Vec<ExtensionCapability>,
    pub trust: ExtensionTrustBoundary,
}

impl ExtensionManifest {
    pub fn validate(&self) -> Result<(), Phase6Error> {
        if self.version != EXTENSION_MANIFEST_VERSION {
            return Err(Phase6Error::UnsupportedVersion(self.version));
        }
        validate_policy_text("extension id", &self.id, 128)?;
        validate_policy_text("extension name", &self.name, 120)?;
        if self.capabilities.is_empty() || self.capabilities.len() > 16 {
            return Err(Phase6Error::Invalid(
                "an extension must declare between 1 and 16 capabilities".to_owned(),
            ));
        }
        let mut capabilities = HashSet::new();
        if self
            .capabilities
            .iter()
            .any(|capability| !capabilities.insert(capability))
        {
            return Err(Phase6Error::Invalid(
                "extension capabilities must be unique".to_owned(),
            ));
        }
        if !self.trust.authentication_required {
            return Err(Phase6Error::Invalid(
                "extensions must require authentication".to_owned(),
            ));
        }
        if self.trust.network != ExtensionNetworkAccess::LoopbackOnly
            && self
                .capabilities
                .contains(&ExtensionCapability::DownloadControl)
        {
            return Err(Phase6Error::Invalid(
                "remote control requires a loopback-only trust boundary".to_owned(),
            ));
        }
        Ok(())
    }
}

pub fn builtin_extension_manifests() -> Vec<ExtensionManifest> {
    vec![ExtensionManifest {
        id: "nexus.desktop".to_owned(),
        version: EXTENSION_MANIFEST_VERSION,
        name: "BloodFlow desktop capabilities".to_owned(),
        capabilities: vec![
            ExtensionCapability::DownloadListing,
            ExtensionCapability::DownloadControl,
            ExtensionCapability::Settings,
            ExtensionCapability::Events,
            ExtensionCapability::ImportExport,
            ExtensionCapability::Rules,
        ],
        trust: ExtensionTrustBoundary {
            network: ExtensionNetworkAccess::LoopbackOnly,
            authentication_required: true,
        },
    }]
}

/// Versioned, portable metadata snapshot. File contents, resume temp paths,
/// authentication tokens, and extension executable payloads are never included.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteBackup {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub downloads: Vec<RemoteBackupDownload>,
    #[serde(default)]
    pub settings: UserSettings,
    #[serde(default)]
    pub secrets_redacted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteBackupDownload {
    pub id: Uuid,
    pub filename: String,
    pub source_uri: String,
    pub protocol: DownloadProtocol,
    pub destination: PathBuf,
    pub total_size: u64,
    pub downloaded_bytes: u64,
    pub status: DownloadStatus,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[serde(default)]
    pub source_redacted: bool,
    /// Trust boundary associated with the task when this backup was created.
    /// Older backups omit it and therefore use the legacy default. Remote
    /// import planning explicitly upgrades every imported task to strict mode.
    #[serde(default)]
    pub strict_network: bool,
}

impl RemoteBackupDownload {
    pub fn from_task(task: &DownloadTask) -> Self {
        Self {
            id: task.id,
            filename: task.filename.clone(),
            source_uri: task.source_uri.clone(),
            protocol: task.protocol,
            destination: task.destination.clone(),
            total_size: task.total_size,
            downloaded_bytes: task.downloaded_bytes,
            status: task.status,
            created_at: task.created_at,
            updated_at: task.updated_at,
            source_redacted: false,
            strict_network: task.resume.strict_network,
        }
    }

    pub fn to_task(&self, destination: PathBuf) -> Result<DownloadTask, Phase6Error> {
        if self.source_redacted {
            return Err(Phase6Error::Invalid(
                "a redacted source cannot be imported".to_owned(),
            ));
        }
        if self.total_size != 0 && self.downloaded_bytes > self.total_size {
            return Err(Phase6Error::Invalid(
                "backup download progress exceeds its total size".to_owned(),
            ));
        }
        let mut task = DownloadTask::new_with_id(
            self.id,
            self.filename.clone(),
            self.source_uri.clone(),
            self.protocol,
            destination,
        )
        .map_err(|error| Phase6Error::Invalid(error.to_string()))?;
        task.resume.strict_network = self.strict_network;
        task.total_size = self.total_size;
        task.downloaded_bytes = self.downloaded_bytes;
        task.status = self.status;
        task.created_at = self.created_at;
        task.updated_at = self.updated_at;
        Ok(task)
    }
}

impl RemoteBackup {
    pub fn validate(&self) -> Result<(), Phase6Error> {
        if self.version != REMOTE_BACKUP_VERSION {
            return Err(Phase6Error::UnsupportedVersion(self.version));
        }
        if self.downloads.len() > MAX_REMOTE_BACKUP_DOWNLOADS {
            return Err(Phase6Error::Invalid(
                "backup contains too many downloads".to_owned(),
            ));
        }
        self.settings
            .validate()
            .map_err(|error| Phase6Error::Invalid(error.to_string()))?;
        let mut ids = HashSet::new();
        for download in &self.downloads {
            if !ids.insert(download.id) {
                return Err(Phase6Error::DuplicateId(download.id.to_string()));
            }
            let source_is_file =
                url::Url::parse(download.source_uri.trim()).is_ok_and(|url| url.scheme() == "file");
            if download.filename.is_empty()
                || download.filename.len() > 200
                || download.filename.contains(['/', '\\'])
                || download.filename.contains("..")
                || download.filename.chars().any(char::is_control)
            {
                return Err(Phase6Error::Invalid(
                    "backup contains an unsafe filename".to_owned(),
                ));
            }
            if download.source_uri.is_empty()
                || download.source_uri.len() > 8 * 1024
                || download.source_uri.chars().any(char::is_control)
                || source_is_file
                || !download.protocol.accepts_source(&download.source_uri)
            {
                return Err(Phase6Error::Invalid(
                    "backup contains an unsafe or mismatched source".to_owned(),
                ));
            }
            if download.destination.as_os_str().is_empty() {
                return Err(Phase6Error::Invalid(
                    "backup contains an empty destination".to_owned(),
                ));
            }
            if download.total_size != 0 && download.downloaded_bytes > download.total_size {
                return Err(Phase6Error::Invalid(
                    "backup download progress exceeds its total size".to_owned(),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteBackupPreview {
    pub version: u32,
    pub download_count: usize,
    pub import_count: usize,
    pub duplicate_count: usize,
    pub skipped_count: usize,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> DownloadTask {
        DownloadTask::new(
            "report.pdf",
            "https://example.com/report.pdf",
            DownloadProtocol::Https,
            "/tmp",
        )
        .unwrap()
    }

    #[test]
    fn rules_are_deterministic_and_conflicts_are_audited() {
        let task = task();
        let mut high = RemoteRule::new(
            "high",
            RemoteRuleMatcher::Extension("pdf".to_owned()),
            vec![
                RemoteRuleAction::Destination(PathBuf::from("documents")),
                RemoteRuleAction::Bandwidth {
                    bytes_per_second: 1_000,
                    queue_id: Uuid::from_u128(10),
                },
            ],
        );
        high.priority = 10;
        let mut low = RemoteRule::new(
            "low",
            RemoteRuleMatcher::Protocol(DownloadProtocol::Https),
            vec![
                RemoteRuleAction::Destination(PathBuf::from("other")),
                RemoteRuleAction::Priority {
                    priority: Priority::High,
                    queue_id: Uuid::from_u128(11),
                },
            ],
        );
        low.priority = 1;
        let high_id = high.id;
        let low_id = low.id;
        let evaluation = evaluate_remote_rules(&task, &[low, high]).unwrap();
        assert_eq!(evaluation.destination, Some(PathBuf::from("documents")));
        assert_eq!(evaluation.bandwidth_limit_bps, Some(1_000));
        assert_eq!(evaluation.priority, Some(Priority::High));
        // Every action is audited, including non-conflicting actions from the
        // lower-priority rule. The low rule contributes destination and
        // priority entries after the high rule's two entries.
        assert_eq!(evaluation.audit.len(), 4);
        assert!(evaluation.audit[2].conflict);
        assert!(!evaluation.audit[3].conflict);
        assert_eq!(evaluation.matched_rule_ids, vec![high_id, low_id]);
    }

    #[test]
    fn equal_priority_uses_rule_id_and_disabled_rules_do_nothing() {
        let task = task();
        let mut first = RemoteRule::new(
            "first",
            RemoteRuleMatcher::Protocol(DownloadProtocol::Https),
            vec![RemoteRuleAction::Bandwidth {
                bytes_per_second: 10,
                queue_id: Uuid::from_u128(12),
            }],
        );
        let mut second = first.clone();
        second.id = Uuid::from_u128(1);
        first.id = Uuid::from_u128(2);
        second.enabled = false;
        let evaluation = evaluate_remote_rules(&task, &[first, second]).unwrap();
        assert_eq!(evaluation.bandwidth_limit_bps, Some(10));
        assert_eq!(evaluation.matched_rule_ids.len(), 1);
    }

    #[test]
    fn unsafe_destinations_and_duplicate_ids_are_rejected() {
        let task = task();
        let mut rule = RemoteRule::new(
            "unsafe",
            RemoteRuleMatcher::Protocol(DownloadProtocol::Https),
            vec![RemoteRuleAction::Destination(PathBuf::from("../outside"))],
        );
        assert!(rule.validate().is_err());
        rule.actions = vec![RemoteRuleAction::Bandwidth {
            bytes_per_second: 1,
            queue_id: Uuid::from_u128(13),
        }];
        let error = evaluate_remote_rules(&task, &[rule.clone(), rule]).unwrap_err();
        assert!(matches!(error, Phase6Error::DuplicateId(_)));
    }

    #[test]
    fn backup_download_preserves_strict_network_and_defaults_legacy_payloads() {
        let mut task = task();
        task.resume.strict_network = true;
        let download = RemoteBackupDownload::from_task(&task);
        assert!(download.strict_network);
        let restored = download.to_task(PathBuf::from("/tmp")).unwrap();
        assert!(restored.resume.strict_network);

        let mut value = serde_json::to_value(download).unwrap();
        value.as_object_mut().unwrap().remove("strict_network");
        let legacy: RemoteBackupDownload = serde_json::from_value(value).unwrap();
        assert!(!legacy.strict_network);
    }

    #[test]
    fn extension_manifests_cannot_disable_authentication() {
        let mut manifest = builtin_extension_manifests().remove(0);
        manifest.trust.authentication_required = false;
        assert!(manifest.validate().is_err());
        let json = serde_json::to_string(&manifest).unwrap();
        assert!(!json.contains("install_url"));
    }
}
