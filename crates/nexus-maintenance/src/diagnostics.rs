use crate::MaintenanceError;
use nexus_core::Timestamp;
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};
use tracing_subscriber::fmt::MakeWriter;

const MAX_EVENTS: usize = 512;
const LOG_FILE: &str = "nexus.log";
const ROTATED_LOG_FILE: &str = "nexus.log.1";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCategory {
    Crash,
    Network,
    Storage,
    Log,
}

impl DiagnosticCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crash => "crash",
            Self::Network => "network",
            Self::Storage => "storage",
            Self::Log => "log",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticEvent {
    pub timestamp_unix_ms: i64,
    pub category: DiagnosticCategory,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticLogFile {
    pub name: String,
    pub contents: String,
}

/// A user-initiated export. It contains redacted diagnostics only; SQLite
/// rows, downloaded files, browser tokens, and credentials are never read.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsExport {
    pub schema_version: u32,
    pub application_version: String,
    pub platform: String,
    pub generated_at_unix_ms: i64,
    pub events: Vec<DiagnosticEvent>,
    pub logs: Vec<DiagnosticLogFile>,
}

struct LogState {
    file: Option<File>,
    len: u64,
    max_bytes: u64,
    events: Vec<DiagnosticEvent>,
}

/// A rotating, owner-only diagnostic log and a bounded in-memory event index.
/// Clones share the same writer, which allows tracing and panic hooks to use
/// the same destination without exposing credentials in their messages.
#[derive(Clone)]
pub struct DiagnosticLog {
    directory: Option<PathBuf>,
    state: Arc<Mutex<LogState>>,
}

impl DiagnosticLog {
    pub fn new(directory: impl AsRef<Path>, max_bytes: u64) -> Result<Self, MaintenanceError> {
        let directory = directory.as_ref().to_path_buf();
        std::fs::create_dir_all(&directory)
            .map_err(|error| MaintenanceError::io(&directory, error))?;
        set_owner_only_directory(&directory)
            .map_err(|error| MaintenanceError::io(&directory, error))?;
        let path = directory.join(LOG_FILE);
        let file = open_log(&path).map_err(|error| MaintenanceError::io(&path, error))?;
        let len = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
        Ok(Self {
            directory: Some(directory),
            state: Arc::new(Mutex::new(LogState {
                file: Some(file),
                len,
                max_bytes: max_bytes.max(1),
                events: Vec::new(),
            })),
        })
    }

    /// Used when the log directory cannot be created. Explicit records can
    /// still be exported, while file rotation is reported as unavailable.
    pub fn in_memory() -> Self {
        Self {
            directory: None,
            state: Arc::new(Mutex::new(LogState {
                file: None,
                len: 0,
                max_bytes: 4 * 1024 * 1024,
                events: Vec::new(),
            })),
        }
    }

    pub fn set_max_bytes(&self, max_bytes: u64) {
        lock(&self.state).max_bytes = max_bytes.max(1);
    }

    pub fn record(&self, category: DiagnosticCategory, message: impl AsRef<str>) {
        let event = DiagnosticEvent {
            timestamp_unix_ms: Timestamp::now().as_unix_millis(),
            category,
            message: redact_diagnostics(message.as_ref()),
        };
        let line = format!(
            "{} [{}] {}\n",
            event.timestamp_unix_ms,
            category.as_str(),
            event.message
        );
        let mut state = lock(&self.state);
        state.events.push(event);
        if state.events.len() > MAX_EVENTS {
            let excess = state.events.len() - MAX_EVENTS;
            state.events.drain(..excess);
        }
        let _ = write_state(&mut state, self.directory.as_deref(), line.as_bytes());
    }

    fn write_bytes(&self, bytes: &[u8]) -> io::Result<()> {
        let mut state = lock(&self.state);
        write_state(&mut state, self.directory.as_deref(), bytes)
    }

    /// Export to a new file. Existing exports are never overwritten.
    pub async fn export(&self, destination: &Path) -> Result<DiagnosticsExport, MaintenanceError> {
        if destination.as_os_str().is_empty() {
            return Err(MaintenanceError::invalid(
                "choose a diagnostics export path",
            ));
        }
        if tokio::fs::metadata(destination).await.is_ok() {
            return Err(MaintenanceError::invalid(format!(
                "diagnostics export already exists: {}",
                destination.display()
            )));
        }
        if let Some(parent) = destination.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| MaintenanceError::io(parent, error))?;
        }
        let (events, directory) = {
            let state = lock(&self.state);
            (state.events.clone(), self.directory.clone())
        };
        let mut logs = Vec::new();
        if let Some(directory) = directory {
            for name in [ROTATED_LOG_FILE, LOG_FILE] {
                let path = directory.join(name);
                match tokio::fs::read(&path).await {
                    Ok(bytes) => logs.push(DiagnosticLogFile {
                        name: name.to_owned(),
                        contents: redact_diagnostics(&String::from_utf8_lossy(&bytes)),
                    }),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(MaintenanceError::io(path, error)),
                }
            }
        }
        let export = DiagnosticsExport {
            schema_version: 1,
            application_version: env!("CARGO_PKG_VERSION").to_owned(),
            platform: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            generated_at_unix_ms: Timestamp::now().as_unix_millis(),
            events,
            logs,
        };
        let bytes = serde_json::to_vec_pretty(&export)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options
            .open(destination)
            .map_err(|error| MaintenanceError::io(destination, error))?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| MaintenanceError::io(destination, error))?;
        Ok(export)
    }
}

impl<'a> MakeWriter<'a> for DiagnosticLog {
    type Writer = DiagnosticWriter;

    fn make_writer(&'a self) -> Self::Writer {
        DiagnosticWriter {
            log: self.clone(),
            buffer: Vec::new(),
        }
    }
}

/// Buffers one formatted tracing event so redaction sees complete URLs and
/// authorization values rather than arbitrary write chunks.
pub struct DiagnosticWriter {
    log: DiagnosticLog,
    buffer: Vec<u8>,
}

impl io::Write for DiagnosticWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let bytes = std::mem::take(&mut self.buffer);
        self.log.write_bytes(&bytes)
    }
}

impl Drop for DiagnosticWriter {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

fn lock(state: &Mutex<LogState>) -> MutexGuard<'_, LogState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn open_log(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

fn set_owner_only_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn write_state(state: &mut LogState, directory: Option<&Path>, bytes: &[u8]) -> io::Result<()> {
    let Some(directory) = directory else {
        return Ok(());
    };
    let Some(file) = state.file.as_mut() else {
        return Ok(());
    };
    let mut bytes = bytes.to_vec();
    if !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    let bytes = redact_diagnostics(&String::from_utf8_lossy(&bytes));
    if state.len > 0 && state.len.saturating_add(bytes.len() as u64) > state.max_bytes {
        file.flush()?;
        state.file = None;
        let current = directory.join(LOG_FILE);
        let rotated = directory.join(ROTATED_LOG_FILE);
        if rotated.exists() {
            std::fs::remove_file(&rotated)?;
        }
        std::fs::rename(&current, &rotated)?;
        state.file = Some(open_log(&current)?);
        state.len = 0;
    }
    let file = state
        .file
        .as_mut()
        .ok_or_else(|| io::Error::other("diagnostic log is not open"))?;
    file.write_all(bytes.as_bytes())?;
    file.flush()?;
    state.len = state.len.saturating_add(bytes.len() as u64);
    Ok(())
}

/// Redact credentials before a diagnostic string is persisted or exported.
/// The function is intentionally conservative: when a sensitive value cannot
/// be bounded safely, the whole value is replaced rather than copied.
pub fn redact_diagnostics(input: &str) -> String {
    let mut value = redact_url_userinfo(input);
    value = redact_assignments(&value);
    value = redact_authorization_schemes(&value);
    value
}

fn redact_url_userinfo(input: &str) -> String {
    let mut result = input.to_owned();
    let mut search_from = 0;
    while let Some(relative) = result[search_from..].find("://") {
        let scheme_end = search_from + relative + 3;
        let tail = &result[scheme_end..];
        let authority_end = tail
            .find(|character| ['/', '?', '#', ' ', '\t', '\n'].contains(&character))
            .unwrap_or(tail.len());
        let authority = &tail[..authority_end];
        if let Some(at) = authority.rfind('@') {
            let start = scheme_end;
            let end = scheme_end + at + 1;
            result.replace_range(start..end, "[redacted]@");
            search_from = start + "[redacted]@".len();
        } else {
            search_from = scheme_end + authority_end;
        }
        if search_from >= result.len() {
            break;
        }
    }
    result
}

fn redact_assignments(input: &str) -> String {
    const KEYS: [&str; 12] = [
        "access_token=",
        "authorization=",
        "api_key=",
        "apikey=",
        "password=",
        "passwd=",
        "secret=",
        "token=",
        "auth=",
        "key=",
        "session=",
        "signature=",
    ];
    let mut result = input.to_owned();
    for key in KEYS {
        let mut offset = 0;
        while let Some(relative) = result[offset..].to_ascii_lowercase().find(key) {
            let start = offset + relative + key.len();
            let tail = &result[start..];
            let end = tail
                .find(|character: char| {
                    character.is_whitespace() || matches!(character, '&' | '}' | ',')
                })
                .unwrap_or(tail.len());
            if end > 0 {
                result.replace_range(start..start + end, "[redacted]");
            }
            offset = start + "[redacted]".len();
            if offset >= result.len() {
                break;
            }
        }
    }
    result
}

fn redact_authorization_schemes(input: &str) -> String {
    let mut result = input.to_owned();
    for scheme in ["bearer ", "basic "] {
        let mut offset = 0;
        while let Some(relative) = result[offset..].to_ascii_lowercase().find(scheme) {
            let start = offset + relative + scheme.len();
            let tail = &result[start..];
            let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
            if end > 0 {
                result.replace_range(start..start + end, "[redacted]");
            }
            offset = start + "[redacted]".len();
            if offset >= result.len() {
                break;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_removes_credentials_but_keeps_benign_values() {
        let input = "https://user:password@example.com/path?token=secret&next=%2Fhome Authorization: Bearer abcdef token=\"quoted-secret\"";
        let redacted = redact_diagnostics(input);
        assert!(!redacted.contains("password"));
        assert!(!redacted.contains("secret"));
        assert!(!redacted.contains("abcdef"));
        assert!(!redacted.contains("quoted-secret"));
        assert!(redacted.contains("next=%2Fhome"));
    }

    #[tokio::test]
    async fn export_contains_categories_and_never_contains_secrets() {
        let directory = tempfile::tempdir().unwrap();
        let log = DiagnosticLog::new(directory.path(), 4 * 1024).unwrap();
        log.record(DiagnosticCategory::Crash, "panic token=do-not-export");
        log.record(
            DiagnosticCategory::Network,
            "GET https://u:p@example.com/?access_token=also-secret",
        );
        log.record(DiagnosticCategory::Storage, "database integrity warning");
        let destination = directory.path().join("diagnostics.json");
        log.export(&destination).await.unwrap();
        let exported = tokio::fs::read_to_string(destination).await.unwrap();
        assert!(exported.contains("crash"));
        assert!(exported.contains("network"));
        assert!(exported.contains("storage"));
        assert!(!exported.contains("do-not-export"));
        assert!(!exported.contains("also-secret"));
        assert!(!exported.contains("u:p@example.com"));
    }

    #[tokio::test]
    async fn rotation_keeps_one_redacted_backup() {
        let directory = tempfile::tempdir().unwrap();
        let log = DiagnosticLog::new(directory.path(), 4 * 1024).unwrap();
        log.set_max_bytes(180);
        for index in 0..8 {
            log.record(
                DiagnosticCategory::Log,
                format!("message-{index}-{}", "x".repeat(80)),
            );
        }
        assert!(directory.path().join(ROTATED_LOG_FILE).exists());
        let rotated = tokio::fs::read_to_string(directory.path().join(ROTATED_LOG_FILE))
            .await
            .unwrap();
        assert!(!rotated.contains("token="));
    }
}
