use crate::MaintenanceError;
use crate::diagnostics::redact_diagnostics;
pub use nexus_core::current_platform;
use nexus_core::{Timestamp, UpdateAssetInfo, UpdateChannel, UpdateOfferInfo};
use ring::{
    digest::{Context as DigestContext, SHA256},
    signature::{ED25519, UnparsedPublicKey},
};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use url::Url;
use uuid::Uuid;

const MAX_METADATA_BYTES: usize = 64 * 1024;
const MAX_ASSET_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_ASSETS: usize = 32;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpdateTrustAnchor {
    pub key_id: String,
    pub public_key_hex: String,
}

impl UpdateTrustAnchor {
    pub fn new(
        key_id: impl Into<String>,
        public_key_hex: impl Into<String>,
    ) -> Result<Self, MaintenanceError> {
        let anchor = Self {
            key_id: key_id.into(),
            public_key_hex: public_key_hex.into().to_ascii_lowercase(),
        };
        anchor.validate()?;
        Ok(anchor)
    }

    fn validate(&self) -> Result<(), MaintenanceError> {
        if self.key_id.trim().is_empty() || self.key_id.len() > 128 {
            return Err(MaintenanceError::invalid("invalid update key identifier"));
        }
        let key = hex::decode(&self.public_key_hex)
            .map_err(|_| MaintenanceError::invalid("update public key is not hex"))?;
        if key.len() != 32 {
            return Err(MaintenanceError::invalid(
                "update public key must be a 32-byte Ed25519 key",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdatePayload {
    pub schema_version: u32,
    pub channel: UpdateChannel,
    pub version: String,
    #[serde(default)]
    pub minimum_version: Option<String>,
    pub assets: Vec<UpdateAssetInfo>,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl UpdatePayload {
    fn validate(&self) -> Result<(), MaintenanceError> {
        if self.schema_version != 1 {
            return Err(MaintenanceError::invalid("unsupported update schema"));
        }
        Version::parse(&self.version)
            .map_err(|_| MaintenanceError::invalid("invalid update version"))?;
        if let Some(minimum) = &self.minimum_version {
            Version::parse(minimum)
                .map_err(|_| MaintenanceError::invalid("invalid minimum update version"))?;
        }
        if self.assets.is_empty() || self.assets.len() > MAX_ASSETS {
            return Err(MaintenanceError::invalid(
                "update must contain a bounded asset list",
            ));
        }
        if self.notes.len() > 20
            || self
                .notes
                .iter()
                .any(|note| note.len() > 512 || note.contains('\0'))
        {
            return Err(MaintenanceError::invalid("invalid update notes"));
        }
        let mut assets = std::collections::BTreeSet::new();
        for asset in &self.assets {
            validate_asset(asset)?;
            if !assets.insert((asset.platform.as_str(), asset.name.as_str())) {
                return Err(MaintenanceError::invalid(
                    "duplicate update asset in metadata",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateEnvelope {
    payload: UpdatePayload,
    /// Hex-encoded Ed25519 signature over canonical JSON payload bytes.
    signature: String,
    key_id: String,
}

/// A signature-verified offer. Possession of this value is not installation
/// consent; `download` requires a consent value bound to its fingerprint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedUpdate {
    payload: UpdatePayload,
    fingerprint: String,
}

impl VerifiedUpdate {
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    fn select_asset(
        &self,
        platform: &str,
        asset_name: &str,
    ) -> Result<UpdateAssetInfo, MaintenanceError> {
        self.payload
            .assets
            .iter()
            .find(|asset| asset.platform == platform && asset.name == asset_name)
            .cloned()
            .ok_or_else(|| {
                MaintenanceError::invalid(format!(
                    "no update asset named {asset_name} for platform {platform}"
                ))
            })
    }

    pub fn summary(&self) -> UpdateOfferInfo {
        UpdateOfferInfo {
            version: self.payload.version.clone(),
            channel: self.payload.channel,
            fingerprint: self.fingerprint.clone(),
            assets: self.payload.assets.clone(),
        }
    }

    pub fn status_message(&self) -> String {
        format!(
            "Verified update {} is ready for review; no files have been installed.",
            self.payload.version
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpdateConsent {
    fingerprint: String,
    accepted: bool,
}

impl UpdateConsent {
    /// Construct consent only from an explicit UI/user action. The fingerprint
    /// prevents a consent for one release from being replayed for another.
    pub fn confirmed(fingerprint: impl Into<String>) -> Self {
        Self {
            fingerprint: fingerprint.into(),
            accepted: true,
        }
    }

    fn validate(&self, update: &VerifiedUpdate) -> Result<(), MaintenanceError> {
        if !self.accepted || self.fingerprint != update.fingerprint {
            return Err(MaintenanceError::ConsentRequired);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedUpdate {
    pub update: VerifiedUpdate,
    pub asset: UpdateAssetInfo,
    pub path: PathBuf,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateJournalState {
    Verified,
    Installing,
    Installed,
    RolledBack,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct UpdateJournal {
    state: UpdateJournalState,
    version: String,
    staged_path: Option<PathBuf>,
    target_path: Option<PathBuf>,
    backup_path: Option<PathBuf>,
    previous_version: Option<String>,
    last_accepted_version: Option<String>,
    updated_at_unix_ms: i64,
}

/// HTTPS metadata client and transactional update staging service.
#[derive(Clone)]
pub struct UpdateService {
    client: reqwest::Client,
    metadata_url: Url,
    current_version: Version,
    channel: UpdateChannel,
    anchor: UpdateTrustAnchor,
    staging_dir: PathBuf,
    journal_path: PathBuf,
}

impl UpdateService {
    pub fn new(
        metadata_url: Url,
        current_version: &str,
        channel: UpdateChannel,
        anchor: UpdateTrustAnchor,
        staging_dir: impl Into<PathBuf>,
        journal_path: impl Into<PathBuf>,
    ) -> Result<Self, MaintenanceError> {
        validate_https_url(metadata_url.as_str())?;
        anchor.validate()?;
        let current_version = Version::parse(current_version)
            .map_err(|_| MaintenanceError::invalid("invalid current application version"))?;
        let redirect_client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 3 {
                    return attempt.error("too many update redirects");
                }
                match attempt.url().scheme() {
                    "https"
                        if attempt.url().username().is_empty()
                            && attempt.url().password().is_none() =>
                    {
                        attempt.follow()
                    }
                    _ => attempt.error("unsafe update redirect"),
                }
            }))
            .build()
            .map_err(|error| MaintenanceError::Network(error.to_string()))?;
        Ok(Self {
            client: redirect_client,
            metadata_url,
            current_version,
            channel,
            anchor,
            staging_dir: staging_dir.into(),
            journal_path: journal_path.into(),
        })
    }

    /// Fetch and authenticate metadata. This method does not download an
    /// artifact and does not change the installed application.
    pub async fn check(&self) -> Result<VerifiedUpdate, MaintenanceError> {
        recover_interrupted_update(&self.journal_path).await?;
        let response = self
            .client
            .get(self.metadata_url.clone())
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await
            .map_err(network_error)?;
        if !response.status().is_success() {
            return Err(MaintenanceError::Network(format!(
                "metadata returned HTTP {}",
                response.status().as_u16()
            )));
        }
        let bytes = read_bounded(response, MAX_METADATA_BYTES).await?;
        let update = verify_update_envelope(&bytes, &self.anchor)?;
        let previous = self.last_accepted_version().await?;
        update.validate_policy(&self.current_version, self.channel, previous.as_ref())?;
        Ok(update)
    }

    /// Download one platform artifact to a staging directory and verify its
    /// size and SHA-256 before writing a recovery journal. No target executable
    /// or package is replaced by this method.
    pub async fn download(
        &self,
        update: &VerifiedUpdate,
        platform: &str,
        asset_name: &str,
        consent: UpdateConsent,
    ) -> Result<StagedUpdate, MaintenanceError> {
        consent.validate(update)?;
        update.payload.validate()?;
        let previous = self.last_accepted_version().await?;
        update.validate_policy(&self.current_version, self.channel, previous.as_ref())?;
        let asset = update.select_asset(platform, asset_name)?;
        validate_https_url(&asset.url)?;
        recover_interrupted_update(&self.journal_path).await?;
        tokio::fs::create_dir_all(&self.staging_dir)
            .await
            .map_err(|error| MaintenanceError::io(&self.staging_dir, error))?;
        set_owner_only_directory(&self.staging_dir)?;
        let nonce = Uuid::new_v4().to_string();
        let temporary = self.staging_dir.join(format!(".{nonce}.part"));
        let final_path =
            self.staging_dir
                .join(format!("{}-{}", &update.fingerprint[..16], asset.name));
        if tokio::fs::metadata(&final_path).await.is_ok() {
            return Err(MaintenanceError::invalid(
                "a staged update with this name already exists",
            ));
        }
        let result = self.download_asset(&asset, &temporary).await;
        let (sha256, size_bytes) = match result {
            Ok(result) => result,
            Err(error) => {
                let _ = tokio::fs::remove_file(&temporary).await;
                return Err(error);
            }
        };
        if sha256 != asset.sha256.to_ascii_lowercase() {
            let _ = tokio::fs::remove_file(&temporary).await;
            return Err(MaintenanceError::Integrity(format!(
                "SHA-256 mismatch for {}",
                asset.name
            )));
        }
        if size_bytes != asset.size_bytes {
            let _ = tokio::fs::remove_file(&temporary).await;
            return Err(MaintenanceError::Integrity(format!(
                "size mismatch for {}",
                asset.name
            )));
        }
        if let Err(error) = tokio::fs::rename(&temporary, &final_path).await {
            let _ = tokio::fs::remove_file(&temporary).await;
            return Err(MaintenanceError::io(&final_path, error));
        }
        let staged = StagedUpdate {
            update: update.clone(),
            asset,
            path: final_path.clone(),
            sha256,
            size_bytes,
        };
        let journal = UpdateJournal {
            state: UpdateJournalState::Verified,
            version: update.payload.version.clone(),
            staged_path: Some(final_path),
            target_path: None,
            backup_path: None,
            previous_version: Some(self.current_version.to_string()),
            last_accepted_version: self
                .last_accepted_version()
                .await?
                .map(|version| version.to_string()),
            updated_at_unix_ms: Timestamp::now().as_unix_millis(),
        };
        if let Err(error) = write_journal(&self.journal_path, &journal).await {
            let _ = tokio::fs::remove_file(&staged.path).await;
            return Err(error);
        }
        Ok(staged)
    }

    async fn download_asset(
        &self,
        asset: &UpdateAssetInfo,
        temporary: &Path,
    ) -> Result<(String, u64), MaintenanceError> {
        let url = validate_https_url(&asset.url)?;
        let response = self
            .client
            .get(url)
            .timeout(std::time::Duration::from_secs(15 * 60))
            .send()
            .await
            .map_err(network_error)?;
        if !response.status().is_success() {
            return Err(MaintenanceError::Network(format!(
                "asset returned HTTP {}",
                response.status().as_u16()
            )));
        }
        if response
            .content_length()
            .is_some_and(|length| length != asset.size_bytes)
        {
            return Err(MaintenanceError::Integrity(
                "asset Content-Length does not match metadata".to_owned(),
            ));
        }
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = options
            .open(temporary)
            .await
            .map_err(|error| MaintenanceError::io(temporary, error))?;
        let mut digest = DigestContext::new(&SHA256);
        let mut response = response;
        let mut written = 0_u64;
        while let Some(chunk) = response.chunk().await.map_err(network_error)? {
            written = written.saturating_add(chunk.len() as u64);
            if written > asset.size_bytes || written > MAX_ASSET_BYTES {
                return Err(MaintenanceError::Integrity(
                    "asset exceeds the declared or supported size".to_owned(),
                ));
            }
            digest.update(&chunk);
            file.write_all(&chunk)
                .await
                .map_err(|error| MaintenanceError::io(temporary, error))?;
        }
        file.sync_all()
            .await
            .map_err(|error| MaintenanceError::io(temporary, error))?;
        drop(file);
        let digest = hex::encode(digest.finish().as_ref());
        Ok((digest, written))
    }

    /// Install a staged file for a portable target with an explicit backup and
    /// rollback journal. Package installers remain external OS operations; this
    /// method is for applications that update a single portable executable.
    pub async fn install_file_with_rollback(
        &self,
        staged: &StagedUpdate,
        target: &Path,
        backup: &Path,
        consent: UpdateConsent,
    ) -> Result<(), MaintenanceError> {
        consent.validate(&staged.update)?;
        recover_interrupted_update(&self.journal_path).await?;
        verify_staged_file(staged).await?;
        if target == backup || target == staged.path {
            return Err(MaintenanceError::invalid("invalid update target paths"));
        }
        if target.parent() != backup.parent() {
            return Err(MaintenanceError::invalid(
                "the rollback backup must be beside the target for atomic rename",
            ));
        }
        if tokio::fs::metadata(target).await.is_err() || tokio::fs::metadata(backup).await.is_ok() {
            return Err(MaintenanceError::invalid(
                "update target must exist and backup must not exist",
            ));
        }
        let previous = self.last_accepted_version().await?;
        staged
            .update
            .validate_policy(&self.current_version, self.channel, previous.as_ref())?;
        let journal = UpdateJournal {
            state: UpdateJournalState::Installing,
            version: staged.update.payload.version.clone(),
            staged_path: Some(staged.path.clone()),
            target_path: Some(target.to_path_buf()),
            backup_path: Some(backup.to_path_buf()),
            previous_version: Some(self.current_version.to_string()),
            last_accepted_version: previous.as_ref().map(ToString::to_string),
            updated_at_unix_ms: Timestamp::now().as_unix_millis(),
        };
        write_journal(&self.journal_path, &journal).await?;
        let temporary = target.with_extension(format!("nexus-update-{}", Uuid::new_v4()));
        let mut backup_created = false;
        let result = async {
            tokio::fs::rename(target, backup)
                .await
                .map_err(|error| MaintenanceError::io(target, error))?;
            backup_created = true;
            tokio::fs::copy(&staged.path, &temporary)
                .await
                .map_err(|error| MaintenanceError::io(&temporary, error))?;
            let copied = StagedUpdate {
                path: temporary.clone(),
                ..staged.clone()
            };
            verify_staged_file(&copied).await?;
            tokio::fs::rename(&temporary, target)
                .await
                .map_err(|error| MaintenanceError::io(target, error))?;
            let installed = UpdateJournal {
                state: UpdateJournalState::Installed,
                last_accepted_version: Some(staged.update.payload.version.clone()),
                ..journal.clone()
            };
            write_journal(&self.journal_path, &installed).await?;
            Ok::<(), MaintenanceError>(())
        }
        .await;
        if let Err(error) = result {
            let _ = tokio::fs::remove_file(&temporary).await;
            if backup_created && tokio::fs::metadata(target).await.is_ok() {
                let _ = tokio::fs::remove_file(target).await;
            }
            if backup_created
                && tokio::fs::metadata(backup).await.is_ok()
                && let Err(rollback_error) = tokio::fs::rename(backup, target).await
            {
                return Err(MaintenanceError::Integrity(format!(
                    "update failed and rollback failed: {error}; {rollback_error}"
                )));
            }
            let rolled_back = UpdateJournal {
                state: UpdateJournalState::RolledBack,
                ..journal
            };
            let _ = write_journal(&self.journal_path, &rolled_back).await;
            return Err(error);
        }
        Ok(())
    }

    async fn last_accepted_version(&self) -> Result<Option<Version>, MaintenanceError> {
        let Some(journal) = read_journal(&self.journal_path).await? else {
            return Ok(None);
        };
        journal
            .last_accepted_version
            .as_deref()
            .map(Version::parse)
            .transpose()
            .map_err(|_| MaintenanceError::invalid("invalid journal version"))
    }
}

impl VerifiedUpdate {
    fn validate_policy(
        &self,
        current: &Version,
        channel: UpdateChannel,
        previous: Option<&Version>,
    ) -> Result<(), MaintenanceError> {
        let candidate = Version::parse(&self.payload.version)
            .map_err(|_| MaintenanceError::invalid("invalid candidate version"))?;
        if self.payload.channel != channel {
            return Err(MaintenanceError::VersionPolicy(
                "update channel does not match the configured channel".to_owned(),
            ));
        }
        if candidate <= *current {
            return Err(MaintenanceError::VersionPolicy(
                "downgrade or same-version update refused".to_owned(),
            ));
        }
        if let Some(minimum) = &self.payload.minimum_version {
            let minimum = Version::parse(minimum)
                .map_err(|_| MaintenanceError::invalid("invalid minimum version"))?;
            if candidate < minimum {
                return Err(MaintenanceError::VersionPolicy(
                    "candidate is below the signed minimum version".to_owned(),
                ));
            }
        }
        if previous.is_some_and(|previous| candidate <= *previous) {
            return Err(MaintenanceError::VersionPolicy(
                "candidate would roll back a previously accepted update".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Verify an update envelope using a pinned Ed25519 public key. The signature
/// covers canonical JSON, so whitespace and object-key order cannot change the
/// authenticated payload.
pub fn verify_update_envelope(
    bytes: &[u8],
    anchor: &UpdateTrustAnchor,
) -> Result<VerifiedUpdate, MaintenanceError> {
    if bytes.is_empty() || bytes.len() > MAX_METADATA_BYTES {
        return Err(MaintenanceError::invalid("update metadata size is invalid"));
    }
    anchor.validate()?;
    let envelope: UpdateEnvelope = serde_json::from_slice(bytes)
        .map_err(|error| MaintenanceError::invalid(error.to_string()))?;
    if envelope.key_id != anchor.key_id {
        return Err(MaintenanceError::SignatureVerification);
    }
    envelope.payload.validate()?;
    let value = serde_json::to_value(&envelope.payload)?;
    let canonical = canonical_json(&value)?;
    let signature =
        hex::decode(&envelope.signature).map_err(|_| MaintenanceError::SignatureVerification)?;
    if signature.len() != 64 {
        return Err(MaintenanceError::SignatureVerification);
    }
    let public_key =
        hex::decode(&anchor.public_key_hex).map_err(|_| MaintenanceError::SignatureVerification)?;
    UnparsedPublicKey::new(&ED25519, public_key)
        .verify(&canonical, &signature)
        .map_err(|_| MaintenanceError::SignatureVerification)?;
    let mut fingerprint_context = DigestContext::new(&SHA256);
    fingerprint_context.update(&canonical);
    let fingerprint = hex::encode(fingerprint_context.finish().as_ref());
    Ok(VerifiedUpdate {
        payload: envelope.payload,
        fingerprint,
    })
}

/// Recover an interrupted portable-file installation. A journal in
/// `Installing` state is rolled back to its saved original before any new
/// update is offered. Other states are left untouched.
pub async fn recover_interrupted_update(journal_path: &Path) -> Result<bool, MaintenanceError> {
    let Some(mut journal) = read_journal(journal_path).await? else {
        return Ok(false);
    };
    if journal.state != UpdateJournalState::Installing {
        return Ok(false);
    }
    let target = journal.target_path.clone().ok_or_else(|| {
        MaintenanceError::Integrity("interrupted update has no target".to_owned())
    })?;
    let backup = journal.backup_path.clone().ok_or_else(|| {
        MaintenanceError::Integrity("interrupted update has no backup".to_owned())
    })?;
    if target.parent() != backup.parent() {
        return Err(MaintenanceError::Integrity(
            "interrupted update paths are not atomic siblings".to_owned(),
        ));
    }
    if tokio::fs::metadata(&backup).await.is_ok() {
        if tokio::fs::metadata(&target).await.is_ok() {
            tokio::fs::remove_file(&target)
                .await
                .map_err(|error| MaintenanceError::io(&target, error))?;
        }
        tokio::fs::rename(&backup, &target)
            .await
            .map_err(|error| MaintenanceError::io(&backup, error))?;
    } else {
        return Err(MaintenanceError::Integrity(
            "interrupted update has no rollback backup".to_owned(),
        ));
    }
    journal.state = UpdateJournalState::RolledBack;
    journal.last_accepted_version = journal.previous_version.clone();
    journal.updated_at_unix_ms = Timestamp::now().as_unix_millis();
    write_journal(journal_path, &journal).await?;
    Ok(true)
}

async fn verify_staged_file(staged: &StagedUpdate) -> Result<(), MaintenanceError> {
    let (digest, size) = hash_file(&staged.path).await?;
    if size != staged.size_bytes || digest != staged.sha256 {
        return Err(MaintenanceError::Integrity(
            "staged update changed after verification".to_owned(),
        ));
    }
    Ok(())
}

async fn hash_file(path: &Path) -> Result<(String, u64), MaintenanceError> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|error| MaintenanceError::io(path, error))?;
    let mut digest = DigestContext::new(&SHA256);
    let mut buffer = [0_u8; 64 * 1024];
    let mut size = 0_u64;
    loop {
        let read = file
            .read(&mut buffer)
            .await
            .map_err(|error| MaintenanceError::io(path, error))?;
        if read == 0 {
            break;
        }
        size = size.saturating_add(read as u64);
        if size > MAX_ASSET_BYTES {
            return Err(MaintenanceError::Integrity(
                "file exceeds update size limit".to_owned(),
            ));
        }
        digest.update(&buffer[..read]);
    }
    Ok((hex::encode(digest.finish().as_ref()), size))
}

async fn read_bounded(
    mut response: reqwest::Response,
    maximum: usize,
) -> Result<Vec<u8>, MaintenanceError> {
    if response
        .content_length()
        .is_some_and(|length| length > maximum as u64)
    {
        return Err(MaintenanceError::invalid("update metadata is too large"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if bytes.len().saturating_add(chunk.len()) > maximum {
            return Err(MaintenanceError::invalid("update metadata is too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn validate_asset(asset: &UpdateAssetInfo) -> Result<(), MaintenanceError> {
    if asset.name.is_empty()
        || asset.name.len() > 255
        || asset.name == "."
        || asset.name == ".."
        || asset
            .name
            .chars()
            .any(|character| matches!(character, '/' | '\\' | '\0'))
    {
        return Err(MaintenanceError::invalid("invalid update asset name"));
    }
    if asset.platform.is_empty()
        || asset.platform.len() > 64
        || !asset
            .platform
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(MaintenanceError::invalid("invalid update platform"));
    }
    validate_https_url(&asset.url)?;
    if asset.size_bytes == 0 || asset.size_bytes > MAX_ASSET_BYTES {
        return Err(MaintenanceError::invalid("invalid update asset size"));
    }
    let digest = hex::decode(&asset.sha256)
        .map_err(|_| MaintenanceError::invalid("update asset digest is not hex"))?;
    if digest.len() != 32 || asset.sha256 != asset.sha256.to_ascii_lowercase() {
        return Err(MaintenanceError::invalid("invalid update asset SHA-256"));
    }
    Ok(())
}

fn validate_https_url(raw: &str) -> Result<Url, MaintenanceError> {
    if raw.len() > 8_192 {
        return Err(MaintenanceError::invalid("update URL is too long"));
    }
    let url = Url::parse(raw).map_err(|_| MaintenanceError::invalid("invalid update URL"))?;
    if url.scheme() != "https"
        || url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(MaintenanceError::invalid(
            "updates require HTTPS URLs without credentials",
        ));
    }
    Ok(url)
}

fn network_error(error: reqwest::Error) -> MaintenanceError {
    MaintenanceError::Network(redact_diagnostics(&error.to_string()))
}

fn canonical_json(value: &serde_json::Value) -> Result<Vec<u8>, MaintenanceError> {
    let mut output = String::new();
    write_canonical_json(value, &mut output)?;
    Ok(output.into_bytes())
}

fn write_canonical_json(
    value: &serde_json::Value,
    output: &mut String,
) -> Result<(), MaintenanceError> {
    match value {
        serde_json::Value::Null => output.push_str("null"),
        serde_json::Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        serde_json::Value::Number(value) => output.push_str(&value.to_string()),
        serde_json::Value::String(value) => {
            output.push_str(&serde_json::to_string(value)?);
        }
        serde_json::Value::Array(values) => {
            output.push('[');
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    output.push(',');
                }
                write_canonical_json(value, output)?;
            }
            output.push(']');
        }
        serde_json::Value::Object(values) => {
            output.push('{');
            let mut keys = values.keys().collect::<Vec<_>>();
            keys.sort();
            for (index, key) in keys.into_iter().enumerate() {
                if index != 0 {
                    output.push(',');
                }
                output.push_str(&serde_json::to_string(key)?);
                output.push(':');
                let value = values.get(key).ok_or_else(|| {
                    MaintenanceError::invalid("canonical JSON object key disappeared")
                })?;
                write_canonical_json(value, output)?;
            }
            output.push('}');
        }
    }
    Ok(())
}

async fn read_journal(path: &Path) -> Result<Option<UpdateJournal>, MaintenanceError> {
    let bytes = match tokio::fs::read(path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(MaintenanceError::io(path, error)),
    };
    let journal: UpdateJournal = serde_json::from_slice(&bytes)
        .map_err(|error| MaintenanceError::invalid(format!("invalid update journal: {error}")))?;
    Version::parse(&journal.version)
        .map_err(|_| MaintenanceError::invalid("invalid update journal version"))?;
    Ok(Some(journal))
}

async fn write_journal(path: &Path, journal: &UpdateJournal) -> Result<(), MaintenanceError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| MaintenanceError::io(parent, error))?;
        set_owner_only_directory(parent)?;
    }
    let temporary = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let bytes = serde_json::to_vec(journal)?;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    let mut file = options
        .open(&temporary)
        .await
        .map_err(|error| MaintenanceError::io(&temporary, error))?;
    file.write_all(&bytes)
        .await
        .map_err(|error| MaintenanceError::io(&temporary, error))?;
    file.sync_all()
        .await
        .map_err(|error| MaintenanceError::io(&temporary, error))?;
    drop(file);
    replace_file(&temporary, path).await
}

/// Replace a journal without relying on Unix rename-overwrite behavior. The
/// old journal is retained until the new one is in place and is restored if the
/// second rename fails.
async fn replace_file(temporary: &Path, path: &Path) -> Result<(), MaintenanceError> {
    match tokio::fs::metadata(path).await {
        Ok(_) => {
            let backup = path.with_extension(format!("backup-{}", Uuid::new_v4()));
            tokio::fs::rename(path, &backup)
                .await
                .map_err(|error| MaintenanceError::io(path, error))?;
            if let Err(error) = tokio::fs::rename(temporary, path).await {
                let _ = tokio::fs::rename(&backup, path).await;
                return Err(MaintenanceError::io(path, error));
            }
            let _ = tokio::fs::remove_file(backup).await;
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            tokio::fs::rename(temporary, path)
                .await
                .map_err(|rename_error| MaintenanceError::io(path, rename_error))?;
            Ok(())
        }
        Err(error) => Err(MaintenanceError::io(path, error)),
    }
}

fn set_owner_only_directory(path: &Path) -> Result<(), MaintenanceError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| MaintenanceError::io(path, error))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair as _},
    };

    fn payload(version: &str) -> UpdatePayload {
        UpdatePayload {
            schema_version: 1,
            channel: UpdateChannel::Beta,
            version: version.to_owned(),
            minimum_version: Some("0.5.0-beta.1".to_owned()),
            assets: vec![UpdateAssetInfo {
                name: "NEXUS-test.zip".to_owned(),
                platform: "linux-x64".to_owned(),
                url: "https://example.com/NEXUS-test.zip".to_owned(),
                sha256: hex::encode([7_u8; 32]),
                size_bytes: 3,
            }],
            notes: vec!["test release".to_owned()],
        }
    }

    fn signed_envelope(payload: &UpdatePayload) -> (Vec<u8>, UpdateTrustAnchor) {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let canonical = canonical_json(&serde_json::to_value(payload).unwrap()).unwrap();
        let signature = pair.sign(&canonical);
        let envelope = UpdateEnvelope {
            payload: payload.clone(),
            signature: hex::encode(signature.as_ref()),
            key_id: "test-key".to_owned(),
        };
        let anchor = UpdateTrustAnchor {
            key_id: "test-key".to_owned(),
            public_key_hex: hex::encode(pair.public_key().as_ref()),
        };
        (serde_json::to_vec(&envelope).unwrap(), anchor)
    }

    #[test]
    fn signature_and_canonical_payload_are_verified() {
        let (bytes, anchor) = signed_envelope(&payload("0.6.0-beta.1"));
        let update = verify_update_envelope(&bytes, &anchor).unwrap();
        assert_eq!(update.payload.version, "0.6.0-beta.1");
        assert_eq!(update.fingerprint.len(), 64);

        let mut tampered: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        tampered["payload"]["version"] = serde_json::Value::String("9.0.0-beta.1".to_owned());
        assert!(verify_update_envelope(&serde_json::to_vec(&tampered).unwrap(), &anchor).is_err());
    }

    #[test]
    fn python_signed_release_metadata_is_verified() {
        let bytes = include_bytes!("../tests/fixtures/python-ed25519-update.json");
        let anchor = UpdateTrustAnchor::new(
            "test-key",
            "931129e313a7d38cb91b988dc590096547c3830d6fcafdf4a69b36822f6b2f51",
        )
        .unwrap();
        let update = verify_update_envelope(bytes, &anchor).unwrap();
        assert_eq!(update.payload.assets.len(), 2);

        let mut tampered: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        tampered["payload"]["notes"][0] =
            serde_json::Value::String("tampered release notes".to_owned());
        assert!(verify_update_envelope(&serde_json::to_vec(&tampered).unwrap(), &anchor).is_err());
    }

    #[test]
    fn downgrade_and_channel_are_rejected() {
        let update = VerifiedUpdate {
            payload: payload("0.5.0-beta.1"),
            fingerprint: "f".repeat(64),
        };
        let current = Version::parse("0.5.0-beta.1").unwrap();
        assert!(
            update
                .validate_policy(&current, UpdateChannel::Beta, None)
                .is_err()
        );
        let update = VerifiedUpdate {
            payload: payload("0.6.0-beta.1"),
            fingerprint: "f".repeat(64),
        };
        assert!(
            update
                .validate_policy(&current, UpdateChannel::Stable, None)
                .is_err()
        );
        let previous = Version::parse("0.7.0-beta.1").unwrap();
        assert!(
            update
                .validate_policy(&current, UpdateChannel::Beta, Some(&previous))
                .is_err()
        );
    }

    #[test]
    fn multiple_assets_for_one_platform_require_exact_selection() {
        let mut offer = payload("0.6.0-beta.1");
        let mut portable = offer.assets[0].clone();
        portable.name = "NEXUS-linux-x64-portable.tar.gz".to_owned();
        portable.sha256 = hex::encode([8_u8; 32]);
        offer.assets.push(portable);
        let update = VerifiedUpdate {
            payload: offer,
            fingerprint: "f".repeat(64),
        };
        assert!(update.payload.validate().is_ok());
        assert_eq!(
            update
                .select_asset("linux-x64", "NEXUS-test.zip")
                .unwrap()
                .name,
            "NEXUS-test.zip"
        );
        assert_eq!(
            update
                .select_asset("linux-x64", "NEXUS-linux-x64-portable.tar.gz")
                .unwrap()
                .name,
            "NEXUS-linux-x64-portable.tar.gz"
        );
        assert!(update.select_asset("linux-x64", "missing").is_err());
        assert!(
            update
                .select_asset("windows-x64", "NEXUS-test.zip")
                .is_err()
        );

        let mut duplicate = update.payload.clone();
        let first = duplicate.assets[0].clone();
        duplicate.assets.push(first);
        assert!(duplicate.validate().is_err());
    }

    #[tokio::test]
    async fn interrupted_file_install_is_restored() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("NEXUS");
        let backup = directory.path().join("NEXUS.backup");
        tokio::fs::write(&target, b"new").await.unwrap();
        tokio::fs::write(&backup, b"old").await.unwrap();
        tokio::fs::remove_file(&target).await.unwrap();
        let journal_path = directory.path().join("update-journal.json");
        let journal = UpdateJournal {
            state: UpdateJournalState::Installing,
            version: "0.6.0-beta.1".to_owned(),
            staged_path: None,
            target_path: Some(target.clone()),
            backup_path: Some(backup.clone()),
            previous_version: Some("0.5.0-beta.1".to_owned()),
            last_accepted_version: None,
            updated_at_unix_ms: 0,
        };
        write_journal(&journal_path, &journal).await.unwrap();
        assert!(recover_interrupted_update(&journal_path).await.unwrap());
        assert_eq!(tokio::fs::read(&target).await.unwrap(), b"old");
        assert!(!recover_interrupted_update(&journal_path).await.unwrap());
    }

    #[tokio::test]
    async fn interrupted_install_without_backup_fails_closed() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("NEXUS");
        let backup = directory.path().join("NEXUS.backup");
        tokio::fs::write(&target, b"original").await.unwrap();
        let journal_path = directory.path().join("update-journal.json");
        let journal = UpdateJournal {
            state: UpdateJournalState::Installing,
            version: "0.6.0-beta.1".to_owned(),
            staged_path: None,
            target_path: Some(target.clone()),
            backup_path: Some(backup),
            previous_version: Some("0.5.0-beta.1".to_owned()),
            last_accepted_version: None,
            updated_at_unix_ms: 0,
        };
        write_journal(&journal_path, &journal).await.unwrap();
        assert!(recover_interrupted_update(&journal_path).await.is_err());
        assert_eq!(tokio::fs::read(&target).await.unwrap(), b"original");
        let saved = read_journal(&journal_path).await.unwrap().unwrap();
        assert_eq!(saved.state, UpdateJournalState::Installing);
    }

    #[tokio::test]
    async fn staged_file_hash_is_checked_before_install() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("update.bin");
        tokio::fs::write(&path, b"abc").await.unwrap();
        let update = VerifiedUpdate {
            payload: payload("0.6.0-beta.1"),
            fingerprint: "f".repeat(64),
        };
        let staged = StagedUpdate {
            update,
            asset: payload("0.6.0-beta.1").assets[0].clone(),
            path,
            sha256: "00".repeat(32),
            size_bytes: 3,
        };
        assert!(verify_staged_file(&staged).await.is_err());
    }
}
