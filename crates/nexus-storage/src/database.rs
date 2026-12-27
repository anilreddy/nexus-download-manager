use nexus_core::config::ConfigValidationError;
use sqlx::{
    SqlitePool, SqlitePoolOptions,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous},
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use thiserror::Error;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("src/migrations");

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Database(#[source] sqlx::Error),
    #[error("database migration failed: {0}")]
    Migration(#[source] sqlx::migrate::MigrateError),
    #[error("database file appears corrupt: {0}")]
    Corrupted(String),
    #[error("could not prepare storage directory {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid stored download task: {0}")]
    InvalidTask(String),
    #[error("stored value {field} is outside the supported SQLite INTEGER range")]
    ValueOutOfRange { field: &'static str },
    #[error("invalid user settings: {0}")]
    InvalidSettings(#[from] ConfigValidationError),
    #[error("could not serialize settings: {0}")]
    SettingsSerialization(#[from] serde_json::Error),
}

impl From<sqlx::Error> for StorageError {
    fn from(error: sqlx::Error) -> Self {
        let message = error.to_string();
        if message.contains("file is not a database")
            || message.contains("database disk image is malformed")
        {
            Self::Corrupted(message)
        } else {
            Self::Database(error)
        }
    }
}

impl From<sqlx::migrate::MigrateError> for StorageError {
    fn from(error: sqlx::migrate::MigrateError) -> Self {
        let message = error.to_string();
        if message.contains("file is not a database")
            || message.contains("database disk image is malformed")
        {
            Self::Corrupted(message)
        } else {
            Self::Migration(error)
        }
    }
}

/// A cloneable handle to the asynchronous SQLite pool.
#[derive(Clone, Debug)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    /// Open (or create) a database, enable WAL where supported, and apply all
    /// pending migrations. A corrupt database is returned as an error rather
    /// than being deleted or overwritten.
    pub async fn connect(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = path.as_ref();
        let in_memory = path == Path::new(":memory:");
        if !in_memory {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|source| StorageError::Io {
                        path: parent.to_path_buf(),
                        source,
                    })?;
            }
        }

        let mut options = SqliteConnectOptions::new()
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        if in_memory {
            options = options.in_memory(true);
        } else {
            options = options.filename(path);
        }

        // A single connection is required for a private in-memory database;
        // file-backed databases can safely use a small pool with WAL enabled.
        let max_connections = if in_memory { 1 } else { 4 };
        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            .connect_with(options)
            .await?;
        MIGRATOR.run(&pool).await?;
        tracing::info!("SQLite initialized");
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}
