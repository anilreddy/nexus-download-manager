use async_trait::async_trait;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("could not access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} is not a directory")]
    NotDirectory { path: PathBuf },
}

#[async_trait]
pub trait FileSystem: Send + Sync {
    async fn ensure_directory(&self, path: &Path) -> Result<(), PlatformError>;
    async fn is_directory(&self, path: &Path) -> Result<bool, PlatformError>;
    fn default_download_directory(&self) -> Option<PathBuf>;
}

/// Safe, Tokio-based filesystem implementation shared by desktop targets.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalFileSystem;

#[async_trait]
impl FileSystem for LocalFileSystem {
    async fn ensure_directory(&self, path: &Path) -> Result<(), PlatformError> {
        tokio::fs::create_dir_all(path)
            .await
            .map_err(|source| PlatformError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        if !self.is_directory(path).await? {
            return Err(PlatformError::NotDirectory {
                path: path.to_path_buf(),
            });
        }
        Ok(())
    }

    async fn is_directory(&self, path: &Path) -> Result<bool, PlatformError> {
        match tokio::fs::metadata(path).await {
            Ok(metadata) => Ok(metadata.is_dir()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(PlatformError::Io {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    fn default_download_directory(&self) -> Option<PathBuf> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)?;
        Some(home.join("Downloads"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ensures_nested_directories() {
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("one").join("two");
        let filesystem = LocalFileSystem;
        filesystem.ensure_directory(&nested).await.unwrap();
        assert!(filesystem.is_directory(&nested).await.unwrap());
    }
}
