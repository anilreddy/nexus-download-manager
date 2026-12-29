use crate::MaintenanceError;
use nexus_storage::Database;
use sqlx::{
    Row as _, SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntegrityReport {
    pub ok: bool,
    pub messages: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupInfo {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub integrity: IntegrityReport,
}

/// Run SQLite's full integrity check without changing the database.
pub async fn check_database_integrity(
    database: &Database,
) -> Result<IntegrityReport, MaintenanceError> {
    integrity_from_pool(database.pool()).await
}

async fn integrity_from_pool(pool: &SqlitePool) -> Result<IntegrityReport, MaintenanceError> {
    let rows = sqlx::query("PRAGMA integrity_check")
        .fetch_all(pool)
        .await?;
    let mut messages = Vec::with_capacity(rows.len());
    for row in rows {
        messages.push(row.try_get::<String, _>(0)?);
    }
    let ok = messages.len() == 1 && messages[0].eq_ignore_ascii_case("ok");
    Ok(IntegrityReport { ok, messages })
}

async fn read_only_integrity(path: &Path) -> Result<IntegrityReport, MaintenanceError> {
    let options = SqliteConnectOptions::new().filename(path).read_only(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;
    let result = integrity_from_pool(&pool).await;
    pool.close().await;
    result
}

async fn require_integrity(path: &Path) -> Result<IntegrityReport, MaintenanceError> {
    let report = read_only_integrity(path).await?;
    if report.ok {
        Ok(report)
    } else {
        Err(MaintenanceError::Integrity(report.messages.join("; ")))
    }
}

/// Create a consistent SQLite backup with `VACUUM INTO`.
///
/// SQLite includes committed WAL content in the backup. The destination is
/// never overwritten: SQLite and the explicit existence check both reject an
/// existing file. The caller remains responsible for choosing a safe location.
pub async fn backup_database(
    database: &Database,
    destination: &Path,
) -> Result<BackupInfo, MaintenanceError> {
    if destination.as_os_str().is_empty() {
        return Err(MaintenanceError::invalid(
            "choose a backup file destination",
        ));
    }
    if tokio::fs::metadata(destination).await.is_ok() {
        return Err(MaintenanceError::invalid(format!(
            "backup destination already exists: {}",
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
    let destination_text = destination
        .to_str()
        .ok_or_else(|| MaintenanceError::invalid("backup path is not UTF-8"))?;
    sqlx::query("VACUUM INTO ?")
        .bind(destination_text)
        .execute(database.pool())
        .await?;
    let result = async {
        let integrity = require_integrity(destination).await?;
        let size_bytes = tokio::fs::metadata(destination)
            .await
            .map_err(|error| MaintenanceError::io(destination, error))?
            .len();
        Ok::<BackupInfo, MaintenanceError>(BackupInfo {
            path: destination.to_path_buf(),
            size_bytes,
            integrity,
        })
    }
    .await;
    match result {
        Ok(info) => Ok(info),
        Err(error) => {
            // VACUUM INTO succeeded, so this call created the destination.
            // Do not leave a partial or failed backup looking usable.
            let _ = tokio::fs::remove_file(destination).await;
            Err(error)
        }
    }
}

/// Restore a validated backup into a database path.
///
/// All existing `Database` handles must be closed before calling this function;
/// the desktop worker does so after stopping both transfer engines. The source
/// is checked read-only, migrated on a staged copy, and checked again before
/// the live path is replaced. If any step fails, the original files are put
/// back. This function never deletes the source backup.
pub async fn restore_database(
    database_path: &Path,
    backup_path: &Path,
) -> Result<(), MaintenanceError> {
    let same_file = match (
        tokio::fs::canonicalize(database_path).await,
        tokio::fs::canonicalize(backup_path).await,
    ) {
        (Ok(live), Ok(backup)) => live == backup,
        _ => false,
    };
    // Canonical paths catch symlink aliases on every platform. On Unix,
    // device/inode identity also catches hard-link aliases. Stable Windows
    // does not expose a safe file-index API; the staged copy and rollback
    // below remain the fallback for that platform.
    let same_inode = match (
        std::fs::metadata(database_path),
        std::fs::metadata(backup_path),
    ) {
        (Ok(live), Ok(backup)) => same_file_identity(&live, &backup),
        _ => false,
    };
    if database_path == backup_path || same_file || same_inode {
        return Err(MaintenanceError::invalid(
            "the restore source and live database must differ",
        ));
    }
    require_integrity(backup_path).await?;
    let parent = database_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty());
    if let Some(parent) = parent {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| MaintenanceError::io(parent, error))?;
    }
    let parent = parent.unwrap_or_else(|| Path::new("."));
    let nonce = Uuid::new_v4().to_string();
    let staging = parent.join(format!(".nexus-restore-{nonce}"));
    tokio::fs::create_dir(&staging)
        .await
        .map_err(|error| MaintenanceError::io(&staging, error))?;
    let staged = staging.join("nexus.db");
    if let Err(error) = tokio::fs::copy(backup_path, &staged).await {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(MaintenanceError::io(backup_path, error));
    }

    // Apply any pending migrations to the staged copy, never to the source or
    // live database. A damaged staged copy is rejected before the swap.
    let staged_result = async {
        let database = Database::connect(&staged).await?;
        let report = check_database_integrity(&database).await;
        database.close().await;
        let report = report?;
        if !report.ok {
            return Err(MaintenanceError::Integrity(report.messages.join("; ")));
        }
        Ok::<(), MaintenanceError>(())
    }
    .await;
    if let Err(error) = staged_result {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(error);
    }

    let rollback = parent.join(format!(".nexus-rollback-{nonce}"));
    tokio::fs::create_dir(&rollback)
        .await
        .map_err(|error| MaintenanceError::io(&rollback, error))?;
    let mut moved = Vec::<(PathBuf, PathBuf)>::new();
    let mut live_replaced = false;
    let swap_result = async {
        for original in [
            database_path.to_path_buf(),
            companion(database_path, "-wal"),
            companion(database_path, "-shm"),
        ] {
            // Resolve the destination before moving anything. If this fails,
            // the original remains in place and is not accidentally deleted
            // by the rollback below.
            let saved = rollback.join(file_name(&original)?);
            if move_if_exists(&original, &saved).await? {
                moved.push((original, saved));
            }
        }
        tokio::fs::rename(&staged, database_path)
            .await
            .map_err(|error| MaintenanceError::io(database_path, error))?;
        // From this point onward any live files are products of the new
        // restore. Earlier move failures must leave untouched originals alone.
        live_replaced = true;
        let database = Database::connect(database_path).await?;
        let report = check_database_integrity(&database).await;
        database.close().await;
        let report = report?;
        if !report.ok {
            return Err(MaintenanceError::Integrity(report.messages.join("; ")));
        }
        Ok::<(), MaintenanceError>(())
    }
    .await;

    if let Err(error) = swap_result {
        // Remove only files created by the new restore. If moving an original
        // sidecar failed, live_replaced is false and that original is kept.
        if live_replaced {
            for original in [
                database_path.to_path_buf(),
                companion(database_path, "-wal"),
                companion(database_path, "-shm"),
            ] {
                let _ = tokio::fs::remove_file(&original).await;
            }
        }
        for (original, saved) in moved.into_iter().rev() {
            if let Err(rollback_error) = tokio::fs::rename(&saved, &original).await {
                tracing::error!(
                    error = %rollback_error,
                    original = %original.display(),
                    saved = %saved.display(),
                    "could not roll back database restore"
                );
            }
        }
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(error);
    }

    // The new database passed its integrity check. Old files are no longer
    // needed; failure to clean them up is not a reason to roll back a valid
    // restore, but is reported through tracing for operator inspection.
    if let Err(cleanup_error) = tokio::fs::remove_dir_all(&rollback).await {
        tracing::warn!(error = %cleanup_error, path = %rollback.display(), "could not remove database rollback files");
    }
    let _ = tokio::fs::remove_dir_all(&staging).await;
    Ok(())
}

#[cfg(unix)]
fn same_file_identity(live: &std::fs::Metadata, backup: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    live.dev() == backup.dev() && live.ino() == backup.ino()
}

#[cfg(not(unix))]
fn same_file_identity(_live: &std::fs::Metadata, _backup: &std::fs::Metadata) -> bool {
    false
}

fn companion(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

fn file_name(path: &Path) -> Result<String, MaintenanceError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| MaintenanceError::invalid("database path has no UTF-8 file name"))
}

async fn move_if_exists(source: &Path, destination: &Path) -> Result<bool, MaintenanceError> {
    match tokio::fs::metadata(source).await {
        Ok(_) => {
            tokio::fs::rename(source, destination)
                .await
                .map_err(|error| MaintenanceError::io(source, error))?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(MaintenanceError::io(source, error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn backup_and_restore_preserve_settings_and_reject_corruption() {
        let directory = tempfile::tempdir().unwrap();
        let live = directory.path().join("live.db");
        let backup = directory.path().join("backup.db");
        let database = Database::connect(&live).await.unwrap();
        let settings = nexus_core::UserSettings {
            theme: nexus_core::ThemePreference::Dark,
            ..nexus_core::UserSettings::default()
        };
        nexus_storage::SettingsRepository::new(database.clone())
            .save_settings(&settings)
            .await
            .unwrap();
        let report = check_database_integrity(&database).await.unwrap();
        assert!(report.ok);
        backup_database(&database, &backup).await.unwrap();
        database.close().await;

        restore_database(&live, &backup).await.unwrap();
        let restored = Database::connect(&live).await.unwrap();
        let restored_settings = nexus_storage::SettingsRepository::new(restored.clone())
            .get_settings()
            .await
            .unwrap()
            .unwrap();
        assert_eq!(restored_settings, settings);
        restored.close().await;

        tokio::fs::write(&backup, b"not a sqlite database")
            .await
            .unwrap();
        assert!(restore_database(&live, &backup).await.is_err());
        assert!(Database::connect(&live).await.is_ok());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn restore_rejects_a_live_database_alias() {
        let directory = tempfile::tempdir().unwrap();
        let live = directory.path().join("live.db");
        let alias = directory.path().join("alias.db");
        let database = Database::connect(&live).await.unwrap();
        database.close().await;
        std::fs::hard_link(&live, &alias).unwrap();
        assert!(restore_database(&live, &alias).await.is_err());
        assert!(live.exists());
        let database = Database::connect(&live).await.unwrap();
        database.close().await;
    }

    #[tokio::test]
    async fn backup_does_not_overwrite_an_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let database = Database::connect(":memory:").await.unwrap();
        let destination = directory.path().join("existing.db");
        tokio::fs::write(&destination, b"keep me").await.unwrap();
        assert!(backup_database(&database, &destination).await.is_err());
        assert_eq!(tokio::fs::read(&destination).await.unwrap(), b"keep me");
        database.close().await;
    }
}
