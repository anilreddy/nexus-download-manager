use nexus_core::EngineProviderState;
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::time::Instant;
use std::{ffi::OsString, path::PathBuf, process::Stdio, time::Duration};
use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::mpsc,
    task::JoinHandle,
};
use uuid::Uuid;

const CONTRACT_MAJOR: u32 = 0;
const CONFIG_VERSION: u32 = 1;
const PROVIDER_ID: &str = "blood-foundation";
const PROVIDER_VERSION: &str = "0.1.0+blood.0.0.28";
const MAX_MESSAGE_BYTES: usize = 65_536;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub struct BloodRuntimeConfig {
    executable: PathBuf,
    config_version: u32,
    log_level: String,
    command_timeout: Duration,
}

impl BloodRuntimeConfig {
    fn from_environment() -> Result<Option<Self>, BloodRuntimeError> {
        Self::from_executable(std::env::var_os("NEXUS_BLOOD_ENGINE_BIN"))
    }

    fn from_executable(executable: Option<OsString>) -> Result<Option<Self>, BloodRuntimeError> {
        let Some(executable) = executable else {
            return Ok(None);
        };
        if executable.is_empty() {
            return Err(BloodRuntimeError::Configuration(
                "NEXUS_BLOOD_ENGINE_BIN cannot be empty".to_owned(),
            ));
        }
        Ok(Some(Self {
            executable: PathBuf::from(executable),
            config_version: CONFIG_VERSION,
            log_level: "error".to_owned(),
            command_timeout: DEFAULT_TIMEOUT,
        }))
    }

    #[cfg(test)]
    fn for_test_binary(executable: OsString) -> Self {
        Self {
            executable: PathBuf::from(executable),
            config_version: CONFIG_VERSION,
            log_level: "off".to_owned(),
            command_timeout: DEFAULT_TIMEOUT,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BloodEngineEvent {
    pub request_id: Uuid,
    pub outcome: String,
    pub state: EngineProviderState,
    pub revision: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BloodEngineResponse {
    pub request_id: Uuid,
    pub outcome: String,
    pub state: EngineProviderState,
    pub revision: u64,
    pub commands_processed: u64,
    pub events_emitted: u64,
}

#[derive(Debug, Error)]
pub enum BloodRuntimeError {
    #[error("Blood engine configuration is invalid: {0}")]
    Configuration(String),
    #[error("Blood engine process could not start ({0})")]
    Spawn(std::io::ErrorKind),
    #[error("Blood engine control channel failed ({0})")]
    Io(std::io::ErrorKind),
    #[error("Blood engine protocol error: {0}")]
    Protocol(String),
    #[error("Blood engine rejected a command ({code}): {message}")]
    Rejected {
        code: String,
        message: String,
        retryable: bool,
    },
    #[error("Blood engine command timed out")]
    Timeout,
    #[error("Blood engine process exited unexpectedly")]
    Exited,
}

#[derive(Debug, Serialize)]
struct WireCommand<'a> {
    contract_major: u32,
    request_id: String,
    operation: &'a str,
    config_version: u32,
    log_level: &'a str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireMessage {
    contract_major: u32,
    request_id: String,
    message_type: String,
    outcome: String,
    ok: bool,
    provider_id: String,
    provider_version: String,
    state: EngineProviderState,
    revision: u64,
    commands_processed: u64,
    events_emitted: u64,
    error_code: String,
    error_message: String,
    retryable: bool,
}

/// Supervised, single-owner Blood child process. `&mut self` serializes commands, which avoids a
/// request router and makes cancellation/shutdown ordering explicit on the app worker.
pub struct BloodRuntime {
    config: BloodRuntimeConfig,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    stderr_task: JoinHandle<()>,
    events: mpsc::Sender<BloodEngineEvent>,
    last_revision: u64,
    closed: bool,
}

impl BloodRuntime {
    pub async fn start_from_environment()
    -> Result<Option<(Self, mpsc::Receiver<BloodEngineEvent>)>, BloodRuntimeError> {
        let Some(config) = BloodRuntimeConfig::from_environment()? else {
            return Ok(None);
        };
        let (mut runtime, events) = Self::spawn(config).await?;
        if let Err(error) = runtime.initialize().await {
            runtime.force_terminate().await;
            return Err(error);
        }
        Ok(Some((runtime, events)))
    }

    async fn spawn(
        config: BloodRuntimeConfig,
    ) -> Result<(Self, mpsc::Receiver<BloodEngineEvent>), BloodRuntimeError> {
        let mut command = Command::new(&config.executable);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command
            .spawn()
            .map_err(|error| BloodRuntimeError::Spawn(error.kind()))?;
        let stdin = child.stdin.take().ok_or_else(|| {
            BloodRuntimeError::Protocol("child process has no stdin pipe".to_owned())
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            BloodRuntimeError::Protocol("child process has no stdout pipe".to_owned())
        })?;
        let stderr = child.stderr.take().ok_or_else(|| {
            BloodRuntimeError::Protocol("child process has no stderr pipe".to_owned())
        })?;
        let stderr_task = tokio::spawn(async move {
            let mut stderr = BufReader::new(stderr);
            let mut chunk = [0_u8; 1024];
            loop {
                match stderr.read(&mut chunk).await {
                    Ok(0) => break,
                    Ok(read) => {
                        let text = String::from_utf8_lossy(&chunk[..read]);
                        tracing::warn!(message = %text.trim(), "Blood engine diagnostic");
                    }
                    Err(error) => {
                        tracing::warn!(kind = ?error.kind(), "Blood engine stderr closed with an error");
                        break;
                    }
                }
            }
        });
        let (events_tx, events_rx) = mpsc::channel(32);
        Ok((
            Self {
                config,
                child,
                stdin,
                stdout: BufReader::new(stdout),
                stderr_task,
                events: events_tx,
                last_revision: 0,
                closed: false,
            },
            events_rx,
        ))
    }

    pub async fn initialize(&mut self) -> Result<BloodEngineResponse, BloodRuntimeError> {
        let config_version = self.config.config_version;
        let log_level = self.config.log_level.clone();
        let response = self
            .transact("initialize", config_version, &log_level)
            .await?;
        if response.state != EngineProviderState::Ready {
            return Err(BloodRuntimeError::Protocol(
                "initialize succeeded without reaching ready state".to_owned(),
            ));
        }
        Ok(response)
    }

    pub async fn probe(&mut self) -> Result<BloodEngineResponse, BloodRuntimeError> {
        self.transact_with_defaults("probe").await
    }

    pub async fn status(&mut self) -> Result<BloodEngineResponse, BloodRuntimeError> {
        self.transact_with_defaults("get_status").await
    }

    pub async fn statistics(&mut self) -> Result<BloodEngineResponse, BloodRuntimeError> {
        self.transact_with_defaults("get_statistics").await
    }

    pub async fn cancel(&mut self) -> Result<BloodEngineResponse, BloodRuntimeError> {
        let response = self.transact_with_defaults("cancel").await?;
        if response.state != EngineProviderState::Cancelled {
            return Err(BloodRuntimeError::Protocol(
                "cancel succeeded without reaching cancelled state".to_owned(),
            ));
        }
        Ok(response)
    }

    pub async fn shutdown(&mut self) -> Result<BloodEngineResponse, BloodRuntimeError> {
        if self.closed {
            return Err(BloodRuntimeError::Exited);
        }
        let response = self.transact_with_defaults("shutdown").await?;
        if response.state != EngineProviderState::ShuttingDown {
            return Err(BloodRuntimeError::Protocol(
                "shutdown succeeded without reaching shutting_down state".to_owned(),
            ));
        }
        self.stdin
            .shutdown()
            .await
            .map_err(|error| BloodRuntimeError::Io(error.kind()))?;
        match tokio::time::timeout(SHUTDOWN_TIMEOUT, self.child.wait()).await {
            Ok(Ok(status)) if status.success() => {}
            Ok(Ok(_)) => return Err(BloodRuntimeError::Exited),
            Ok(Err(error)) => return Err(BloodRuntimeError::Io(error.kind())),
            Err(_) => {
                self.force_terminate().await;
                return Err(BloodRuntimeError::Timeout);
            }
        }
        self.closed = true;
        self.stderr_task.abort();
        Ok(response)
    }

    async fn transact_with_defaults(
        &mut self,
        operation: &str,
    ) -> Result<BloodEngineResponse, BloodRuntimeError> {
        let config_version = self.config.config_version;
        let log_level = self.config.log_level.clone();
        self.transact(operation, config_version, &log_level).await
    }

    async fn transact(
        &mut self,
        operation: &str,
        config_version: u32,
        log_level: &str,
    ) -> Result<BloodEngineResponse, BloodRuntimeError> {
        if self.closed {
            return Err(BloodRuntimeError::Exited);
        }
        let request_id = Uuid::new_v4();
        let command = WireCommand {
            contract_major: CONTRACT_MAJOR,
            request_id: request_id.to_string(),
            operation,
            config_version,
            log_level,
        };
        let mut bytes = serde_json::to_vec(&command)
            .map_err(|error| BloodRuntimeError::Protocol(error.to_string()))?;
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(BloodRuntimeError::Protocol(
                "outbound command exceeded protocol limit".to_owned(),
            ));
        }
        bytes.push(b'\n');
        self.stdin
            .write_all(&bytes)
            .await
            .map_err(|error| BloodRuntimeError::Io(error.kind()))?;
        self.stdin
            .flush()
            .await
            .map_err(|error| BloodRuntimeError::Io(error.kind()))?;
        let timeout = self.config.command_timeout;
        tokio::time::timeout(timeout, self.read_response(request_id))
            .await
            .map_err(|_| BloodRuntimeError::Timeout)?
    }

    async fn read_bounded_line(&mut self) -> Result<Vec<u8>, BloodRuntimeError> {
        let mut line = Vec::with_capacity(512);
        loop {
            let available = self
                .stdout
                .fill_buf()
                .await
                .map_err(|error| BloodRuntimeError::Io(error.kind()))?;
            if available.is_empty() {
                return if line.is_empty() {
                    Err(BloodRuntimeError::Exited)
                } else {
                    Err(BloodRuntimeError::Protocol(
                        "child closed stdout in the middle of a message".to_owned(),
                    ))
                };
            }
            let (take, complete) = match available.iter().position(|byte| *byte == b'\n') {
                Some(index) => (index + 1, true),
                None => (available.len(), false),
            };
            if line.len().saturating_add(take) > MAX_MESSAGE_BYTES + 1 {
                return Err(BloodRuntimeError::Protocol(
                    "inbound message exceeded protocol limit".to_owned(),
                ));
            }
            line.extend_from_slice(&available[..take]);
            self.stdout.consume(take);
            if complete {
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(line);
            }
        }
    }

    async fn read_response(
        &mut self,
        request_id: Uuid,
    ) -> Result<BloodEngineResponse, BloodRuntimeError> {
        loop {
            let line = self.read_bounded_line().await?;
            let message: WireMessage = serde_json::from_slice(&line)
                .map_err(|error| BloodRuntimeError::Protocol(error.to_string()))?;
            self.validate_message(&message)?;
            if message.revision < self.last_revision {
                return Err(BloodRuntimeError::Protocol(
                    "message revision moved backwards".to_owned(),
                ));
            }
            self.last_revision = message.revision;
            let message_request_id = Uuid::parse_str(&message.request_id).map_err(|_| {
                BloodRuntimeError::Protocol("response request_id is not a UUID".to_owned())
            })?;
            if message_request_id.to_string() != message.request_id {
                return Err(BloodRuntimeError::Protocol(
                    "response request_id is not canonical lowercase UUID text".to_owned(),
                ));
            }
            if message.message_type == "event" {
                if message_request_id != request_id {
                    return Err(BloodRuntimeError::Protocol(
                        "event request_id did not match the active command".to_owned(),
                    ));
                }
                let _ = self.events.try_send(BloodEngineEvent {
                    request_id: message_request_id,
                    outcome: message.outcome,
                    state: message.state,
                    revision: message.revision,
                });
                continue;
            }
            if message.message_type != "response" {
                return Err(BloodRuntimeError::Protocol(
                    "message_type must be event or response".to_owned(),
                ));
            }
            if message_request_id != request_id {
                return Err(BloodRuntimeError::Protocol(
                    "response request_id did not match the active command".to_owned(),
                ));
            }
            if !message.ok {
                return Err(BloodRuntimeError::Rejected {
                    code: message.error_code,
                    message: message.error_message,
                    retryable: message.retryable,
                });
            }
            if !message.error_code.is_empty() || !message.error_message.is_empty() {
                return Err(BloodRuntimeError::Protocol(
                    "successful response carried an error".to_owned(),
                ));
            }
            return Ok(BloodEngineResponse {
                request_id: message_request_id,
                outcome: message.outcome,
                state: message.state,
                revision: message.revision,
                commands_processed: message.commands_processed,
                events_emitted: message.events_emitted,
            });
        }
    }

    fn validate_message(&self, message: &WireMessage) -> Result<(), BloodRuntimeError> {
        if message.contract_major != CONTRACT_MAJOR {
            return Err(BloodRuntimeError::Protocol(
                "response contract major version mismatch".to_owned(),
            ));
        }
        if message.provider_id != PROVIDER_ID || message.provider_version != PROVIDER_VERSION {
            return Err(BloodRuntimeError::Protocol(
                "unexpected Blood engine provider identity".to_owned(),
            ));
        }
        if message.message_type == "event" && !message.ok {
            return Err(BloodRuntimeError::Protocol(
                "state event cannot be an error response".to_owned(),
            ));
        }
        Ok(())
    }

    async fn force_terminate(&mut self) {
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, self.child.wait()).await;
        self.closed = true;
        self.stderr_task.abort();
    }

    #[cfg(test)]
    async fn send_test_operation(
        &mut self,
        operation: &str,
    ) -> Result<BloodEngineResponse, BloodRuntimeError> {
        self.transact_with_defaults(operation).await
    }

    #[cfg(test)]
    async fn spawn_and_initialize_for_test(
        config: BloodRuntimeConfig,
    ) -> Result<(Self, mpsc::Receiver<BloodEngineEvent>), BloodRuntimeError> {
        let (mut runtime, events) = Self::spawn(config).await?;
        if let Err(error) = runtime.initialize().await {
            runtime.force_terminate().await;
            return Err(error);
        }
        Ok((runtime, events))
    }
}

impl Drop for BloodRuntime {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.child.start_kill();
        }
        self.stderr_task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> Option<BloodRuntimeConfig> {
        std::env::var_os("NEXUS_BLOOD_ENGINE_BIN").map(BloodRuntimeConfig::for_test_binary)
    }

    #[test]
    fn provider_is_disabled_when_no_executable_is_configured() {
        assert!(BloodRuntimeConfig::from_executable(None).unwrap().is_none());
    }

    #[test]
    fn empty_executable_configuration_fails_closed() {
        let error = BloodRuntimeConfig::from_executable(Some(OsString::new())).unwrap_err();
        assert!(matches!(error, BloodRuntimeError::Configuration(_)));
    }

    #[tokio::test]
    async fn process_lifecycle_events_cancellation_and_cleanup() {
        let Some(config) = test_config() else {
            eprintln!("Blood integration test skipped: NEXUS_BLOOD_ENGINE_BIN is not set");
            return;
        };
        let (mut runtime, mut events) = BloodRuntime::spawn_and_initialize_for_test(config)
            .await
            .expect("Blood foundation initializes");

        let first = events.recv().await.expect("initializing event");
        let second = events.recv().await.expect("ready event");
        assert_eq!(first.state, EngineProviderState::Initializing);
        assert_eq!(second.state, EngineProviderState::Ready);
        assert!(first.revision < second.revision);

        let repeated = runtime.initialize().await.expect("repeated initialize");
        assert_eq!(repeated.outcome, "already_applied");
        assert_eq!(
            runtime.probe().await.unwrap().state,
            EngineProviderState::Ready
        );
        assert_eq!(
            runtime.status().await.unwrap().state,
            EngineProviderState::Ready
        );
        assert_eq!(
            runtime.statistics().await.unwrap().state,
            EngineProviderState::Ready
        );

        let invalid = runtime
            .send_test_operation("not_an_operation")
            .await
            .unwrap_err();
        assert!(matches!(
            invalid,
            BloodRuntimeError::Rejected { ref code, retryable: false, .. } if code == "invalid_command"
        ));

        let cancelled = runtime.cancel().await.expect("runtime cancellation");
        assert_eq!(cancelled.state, EngineProviderState::Cancelled);
        assert_eq!(
            events.recv().await.expect("cancelling event").state,
            EngineProviderState::Cancelling
        );
        assert_eq!(
            events.recv().await.expect("cancelled event").state,
            EngineProviderState::Cancelled
        );

        runtime.shutdown().await.expect("clean Blood shutdown");
        assert!(runtime.closed);
        assert_eq!(
            events.recv().await.expect("shutdown event").state,
            EngineProviderState::ShuttingDown
        );
    }

    #[tokio::test]
    async fn initialization_failure_is_structured_and_process_is_reaped() {
        let Some(mut config) = test_config() else {
            eprintln!("Blood integration test skipped: NEXUS_BLOOD_ENGINE_BIN is not set");
            return;
        };
        config.config_version = 99;
        let error = match BloodRuntime::spawn_and_initialize_for_test(config).await {
            Ok(_) => panic!("unsupported config unexpectedly initialized"),
            Err(error) => error,
        };
        assert!(matches!(
            error,
            BloodRuntimeError::Rejected { ref code, retryable: false, .. } if code == "invalid_config"
        ));
    }

    #[tokio::test]
    async fn process_initialization_and_round_trip_overhead() {
        let Some(config) = test_config() else {
            eprintln!("Blood overhead test skipped: NEXUS_BLOOD_ENGINE_BIN is not set");
            return;
        };
        let started = Instant::now();
        let (mut runtime, _events) = BloodRuntime::spawn_and_initialize_for_test(config)
            .await
            .expect("Blood foundation initializes");
        let initialization = started.elapsed();
        let mut samples = Vec::with_capacity(100);
        for _ in 0..100 {
            let started = Instant::now();
            runtime.probe().await.expect("probe round trip");
            samples.push(started.elapsed());
        }
        samples.sort_unstable();
        let median = samples[samples.len() / 2];
        let p95 = samples[samples.len() * 95 / 100];
        let maximum = *samples.last().expect("samples");
        println!(
            "blood-foundation-overhead: initialize_us={} probe_samples=100 median_us={} p95_us={} max_us={}",
            initialization.as_micros(),
            median.as_micros(),
            p95.as_micros(),
            maximum.as_micros(),
        );
        runtime.shutdown().await.expect("clean Blood shutdown");
    }
}
