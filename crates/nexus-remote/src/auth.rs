use ring::rand::{SecureRandom as _, SystemRandom};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    fs,
    io::Write as _,
    net::SocketAddr,
    path::{Path, PathBuf},
};
use thiserror::Error;

pub const AUTH_HEADER: &str = "x-nexus-auth";
pub const MIN_TOKEN_BYTES: usize = 32;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("could not generate a secure management token")]
    Random,
    #[error("management token file is invalid")]
    InvalidToken,
    #[error("could not access management credentials: {0}")]
    Io(#[from] std::io::Error),
}

/// Connection details are written separately from application settings. The
/// token is redacted from Debug output and the file is owner-only on Unix.
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteConnection {
    pub token: String,
    pub address: SocketAddr,
    pub dashboard_url: String,
}

impl fmt::Debug for RemoteConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoteConnection")
            .field("token", &"<redacted>")
            .field("address", &self.address)
            .field("dashboard_url", &self.dashboard_url)
            .finish()
    }
}

impl RemoteConnection {
    pub fn new(token: String, address: SocketAddr) -> Result<Self, AuthError> {
        if !valid_token(&token) {
            return Err(AuthError::InvalidToken);
        }
        let dashboard_url = format!("http://{address}/dashboard");
        Ok(Self {
            token,
            address,
            dashboard_url,
        })
    }

    pub fn write_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = temporary_path(path);
        let bytes = serde_json::to_vec(self).map_err(|error| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, error)
        })?;
        let write_result = (|| {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            restrict_permissions(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            Ok::<(), std::io::Error>(())
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        if path.exists() {
            let _ = fs::remove_file(&temporary);
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "connection file already exists",
            ));
        }
        if let Err(error) = fs::rename(&temporary, path) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        restrict_permissions(path)
    }

    pub fn read_from(path: &Path) -> std::io::Result<Self> {
        let bytes = fs::read(path)?;
        let connection: Self = serde_json::from_slice(&bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        Self::new(connection.token, connection.address).map_err(|error| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
        })
    }
}

pub fn generate_token() -> Result<String, AuthError> {
    let mut bytes = [0_u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| AuthError::Random)?;
    Ok(hex::encode(bytes))
}

pub fn valid_token(token: &str) -> bool {
    (MIN_TOKEN_BYTES..=256).contains(&token.len())
        && token
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || matches!(byte, b'-' | b'_'))
}

pub fn constant_time_eq(left: &str, right: &str) -> bool {
    let mut difference = left.len() ^ right.len();
    for (left, right) in left.bytes().zip(right.bytes()) {
        difference |= usize::from(left ^ right);
    }
    difference == 0
}

/// Load an existing token without silently replacing a malformed credential
/// file, or create a new high-entropy token with owner-only permissions.
pub fn load_or_create_token(path: &Path) -> Result<String, AuthError> {
    match fs::read_to_string(path) {
        Ok(existing) => {
            let token = existing.trim();
            if !valid_token(token) {
                return Err(AuthError::InvalidToken);
            }
            restrict_permissions(path)?;
            return Ok(token.to_owned());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(AuthError::Io(error)),
    }
    let token = generate_token()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = temporary_path(path);
    let write_result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        restrict_permissions(&temporary)?;
        file.write_all(token.as_bytes())?;
        file.sync_all()?;
        Ok::<(), std::io::Error>(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temporary);
        return Err(AuthError::Io(error));
    }
    if path.exists() {
        let _ = fs::remove_file(&temporary);
        return Err(AuthError::InvalidToken);
    }
    fs::rename(&temporary, path)?;
    restrict_permissions(path)?;
    Ok(token)
}

fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("nexus-remote");
    path.with_file_name(format!(".{name}.{}.tmp", std::process::id()))
}

fn restrict_permissions(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn token_comparison_and_validation_are_strict() {
        assert!(constant_time_eq(TOKEN, TOKEN));
        assert!(!constant_time_eq(TOKEN, "wrong"));
        assert!(valid_token(TOKEN));
        assert!(!valid_token("short"));
        assert!(!valid_token(&"!".repeat(32)));
    }

    #[test]
    fn connection_file_is_redacted_and_owner_only() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connection.json");
        let address = "127.0.0.1:8765".parse().unwrap();
        let connection = RemoteConnection::new(TOKEN.to_owned(), address).unwrap();
        connection.write_to(&path).unwrap();
        assert_eq!(RemoteConnection::read_from(&path).unwrap(), connection);
        assert!(!format!("{connection:?}").contains(TOKEN));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn generated_tokens_are_high_entropy_hex() {
        let first = generate_token().unwrap();
        let second = generate_token().unwrap();
        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
        assert!(valid_token(&first));
    }
}
