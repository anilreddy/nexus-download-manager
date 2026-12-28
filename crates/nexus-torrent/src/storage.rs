//! Filesystem storage with NEXUS path and lifecycle safeguards.
//!
//! `librqbit` supplies the piece scheduler and peer protocol. This module
//! supplies its storage interface, but keeps all path decisions at the NEXUS
//! boundary. Paths are validated before any directory or file is created,
//! existing symlinks below the destination are rejected, and positioned I/O
//! lets the same handles be handed between live and paused torrent states.

use anyhow::{Context as _, bail};
use librqbit::{
    ManagedTorrentShared, TorrentMetadata,
    storage::{
        BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage,
        filesystem::FilesystemStorageFactory,
    },
};
use librqbit_core::lengths::ValidPieceIndex;
use nexus_core::InfoHash;
use std::{
    any::TypeId,
    collections::{HashMap, HashSet},
    fs::{File, OpenOptions},
    io::{self, IoSlice},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
};

const RESERVED_WINDOWS_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Clone, Debug)]
struct Destination {
    base: PathBuf,
    allow_overwrite: bool,
}

/// A storage factory which remembers the destination selected for each info
/// hash. The map is shared by clones so session persistence and per-torrent
/// options use the same safe backend after restoration.
#[derive(Clone, Debug)]
pub struct NexusStorageFactory {
    destinations: Arc<Mutex<HashMap<[u8; 20], Destination>>>,
    fallback: Destination,
}

impl NexusStorageFactory {
    pub fn new(destination: PathBuf) -> Self {
        Self {
            destinations: Arc::new(Mutex::new(HashMap::new())),
            fallback: Destination {
                base: destination,
                allow_overwrite: false,
            },
        }
    }

    /// Register the output directory and overwrite policy before adding a
    /// torrent. Recovery uses `allow_overwrite = true`; new downloads use
    /// `create_new` semantics and never overwrite an existing file.
    pub fn register(&self, info_hash: InfoHash, destination: PathBuf, allow_overwrite: bool) {
        if let Ok(mut destinations) = self.destinations.lock() {
            destinations.insert(
                *info_hash.as_bytes(),
                Destination {
                    base: destination,
                    allow_overwrite,
                },
            );
        }
    }

    fn destination_for(&self, info_hash: [u8; 20]) -> Destination {
        self.destinations
            .lock()
            .ok()
            .and_then(|destinations| destinations.get(&info_hash).cloned())
            .unwrap_or_else(|| self.fallback.clone())
    }
}

impl StorageFactory for NexusStorageFactory {
    type Storage = NexusFilesystemStorage;

    fn create(
        &self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<Self::Storage> {
        let destination = self.destination_for(shared.info_hash.0);
        let name = metadata
            .info
            .name()
            .context("torrent metadata has no name")?
            .into_owned();
        validate_component(&name)?;
        let root = if metadata.file_infos.len() > 1 {
            destination.base.join(name)
        } else {
            destination.base
        };
        Ok(NexusFilesystemStorage {
            root,
            allow_overwrite: destination.allow_overwrite,
            files: Mutex::new(None),
        })
    }

    fn is_type_id(&self, type_id: TypeId) -> bool {
        // JSON fastresume deliberately recognizes the upstream filesystem
        // backend. The NEXUS wrapper preserves that contract while adding
        // validation around every operation.
        StorageFactory::is_type_id(&FilesystemStorageFactory::default(), type_id)
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

#[derive(Clone, Debug)]
struct OpenedFile {
    path: PathBuf,
    file: Option<Arc<File>>,
    padding: bool,
}

impl OpenedFile {
    fn padding(path: PathBuf) -> Self {
        Self {
            path,
            file: None,
            padding: true,
        }
    }

    fn take_clone(&mut self) -> Self {
        Self {
            path: self.path.clone(),
            file: if self.padding { None } else { self.file.take() },
            padding: self.padding,
        }
    }
}

/// Safe positioned storage used by the BitTorrent engine.
#[derive(Debug)]
pub struct NexusFilesystemStorage {
    root: PathBuf,
    allow_overwrite: bool,
    // `take` moves each file handle into the replacement while retaining the
    // list container, matching librqbit's pause/resume contract.
    files: Mutex<Option<Vec<OpenedFile>>>,
}

impl NexusFilesystemStorage {
    fn file(&self, file_id: usize) -> anyhow::Result<(Arc<File>, PathBuf)> {
        let files = self
            .files
            .lock()
            .map_err(|_| anyhow::anyhow!("torrent storage lock is poisoned"))?;
        let opened = files
            .as_ref()
            .and_then(|files| files.get(file_id))
            .with_context(|| format!("torrent file {file_id} is not open"))?;
        let file = opened
            .file
            .as_ref()
            .with_context(|| format!("torrent file {file_id} is not open"))?
            .clone();
        Ok((file, opened.path.clone()))
    }

    fn path_for(&self, relative: &Path) -> anyhow::Result<PathBuf> {
        safe_full_path(&self.root, relative)
    }
}

impl TorrentStorage for NexusFilesystemStorage {
    fn init(
        &mut self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<()> {
        let _ = shared;
        self.files
            .lock()
            .map_err(|_| anyhow::anyhow!("torrent storage lock is poisoned"))?
            .take();
        let root = prepare_root(&self.root)?;
        self.root = root.clone();

        // Plan and validate every path before creating anything. A malformed
        // later entry must not leave a partially initialized torrent behind.
        let mut planned = Vec::with_capacity(metadata.file_infos.len());
        let mut seen = HashSet::with_capacity(metadata.file_infos.len());
        for file in &metadata.file_infos {
            let full_path = safe_full_path(&root, &file.relative_filename)?;
            if !file.attrs.padding && !seen.insert(full_path.clone()) {
                bail!("duplicate torrent output path: {}", full_path.display());
            }
            planned.push((full_path, file.attrs.padding));
        }

        let mut files = Vec::with_capacity(planned.len());
        for (full_path, padding) in planned {
            if padding {
                files.push(OpenedFile::padding(full_path));
                continue;
            }
            ensure_parent_directory(&root, &full_path)?;
            reject_non_regular_file(&full_path)?;
            let file = if self.allow_overwrite {
                OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true)
                    .open(&full_path)
            } else {
                // Some platforms do not permit create_new together with
                // read(true), so use the same two-step pattern as the
                // upstream filesystem backend.
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&full_path)
                    .and_then(|_| OpenOptions::new().read(true).write(true).open(&full_path))
            }
            .with_context(|| format!("could not open torrent file {}", full_path.display()))?;
            files.push(OpenedFile {
                path: full_path,
                file: Some(Arc::new(file)),
                padding: false,
            });
        }
        *self
            .files
            .lock()
            .map_err(|_| anyhow::anyhow!("torrent storage lock is poisoned"))? = Some(files);
        Ok(())
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        let (file, path) = self.file(file_id)?;
        read_exact_at(file.as_ref(), offset, buf)
            .with_context(|| format!("could not read torrent file {}", path.display()))?;
        Ok(())
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        let (file, path) = self.file(file_id)?;
        write_all_at(file.as_ref(), offset, buf)
            .with_context(|| format!("could not write torrent file {}", path.display()))?;
        Ok(())
    }

    fn pwrite_all_vectored(
        &self,
        file_id: usize,
        offset: u64,
        bufs: [IoSlice<'_>; 2],
    ) -> anyhow::Result<usize> {
        let (file, _path) = self.file(file_id)?;
        let mut current = offset;
        let mut written = 0_usize;
        for buf in bufs {
            write_all_at(file.as_ref(), current, &buf)?;
            current = current
                .checked_add(buf.len() as u64)
                .context("torrent write offset overflow")?;
            written = written
                .checked_add(buf.len())
                .context("torrent write length overflow")?;
        }
        Ok(written)
    }

    fn remove_file(&self, _file_id: usize, filename: &Path) -> anyhow::Result<()> {
        let path = self.path_for(filename)?;
        reject_symlink(&path)?;
        std::fs::remove_file(path)?;
        Ok(())
    }

    fn remove_directory_if_empty(&self, path: &Path) -> anyhow::Result<()> {
        let path = if path.as_os_str().is_empty() {
            self.root.clone()
        } else {
            self.path_for(path)?
        };
        reject_symlink(&path)?;
        if !path.is_dir() {
            bail!("torrent output path is not a directory: {}", path.display());
        }
        if std::fs::read_dir(&path)?.next().is_none() {
            std::fs::remove_dir(path)?;
        }
        Ok(())
    }

    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        let (file, _path) = self.file(file_id)?;
        file.set_len(length)?;
        Ok(())
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        let files = {
            let mut guard = self
                .files
                .lock()
                .map_err(|_| anyhow::anyhow!("torrent storage lock is poisoned"))?;
            let files = guard
                .as_mut()
                .context("torrent storage has not been initialized")?;
            files.iter_mut().map(OpenedFile::take_clone).collect()
        };
        Ok(Box::new(Self {
            root: self.root.clone(),
            allow_overwrite: self.allow_overwrite,
            files: Mutex::new(Some(files)),
        }))
    }

    fn on_piece_completed(&self, _piece_index: ValidPieceIndex) -> anyhow::Result<()> {
        Ok(())
    }
}

fn validate_component(component: &str) -> anyhow::Result<()> {
    if component.is_empty()
        || component == "."
        || component == ".."
        || component.contains(['/', '\\', ':', '\0'])
        || component.chars().any(char::is_control)
        || component.ends_with([' ', '.'])
        || component.len() > 255
    {
        bail!("unsafe torrent path component: {component:?}");
    }
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if RESERVED_WINDOWS_NAMES.contains(&stem.as_str()) {
        bail!("Windows-reserved torrent path component: {component:?}");
    }
    Ok(())
}

fn validate_relative_path(path: &Path) -> anyhow::Result<()> {
    if path.as_os_str().is_empty() {
        bail!("torrent path is empty");
    }
    // Path::components() removes `.` components on Unix. Validate the
    // original UTF-8 path so aliases cannot bypass the same checks on every
    // operating system. Torrent metadata uses `/` as its only separator.
    let text = path
        .to_str()
        .context("torrent path is not valid UTF-8")?;
    if path.is_absolute() || text.contains('\\') {
        bail!(
            "torrent path must be a safe relative path: {}",
            path.display()
        );
    }
    for component in text.split('/') {
        validate_component(component)?;
    }
    Ok(())
}

fn safe_full_path(root: &Path, relative: &Path) -> anyhow::Result<PathBuf> {
    validate_relative_path(relative)?;
    let mut full = root.to_path_buf();
    for component in relative.components() {
        if let Component::Normal(part) = component {
            full.push(part);
        }
    }
    if !full.starts_with(root) {
        bail!("torrent path escapes its destination");
    }
    Ok(full)
}

fn prepare_root(root: &Path) -> anyhow::Result<PathBuf> {
    reject_symlink(root)?;
    std::fs::create_dir_all(root)
        .with_context(|| format!("could not create torrent directory {}", root.display()))?;
    reject_symlink(root)?;
    let canonical = root.canonicalize().with_context(|| {
        format!(
            "could not canonicalize torrent directory {}",
            root.display()
        )
    })?;
    if !canonical.is_dir() {
        bail!(
            "torrent destination is not a directory: {}",
            canonical.display()
        );
    }
    Ok(canonical)
}

fn ensure_parent_directory(root: &Path, full_path: &Path) -> anyhow::Result<()> {
    let relative = full_path.strip_prefix(root)?;
    let mut components: Vec<_> = relative.components().collect();
    components.pop();
    let mut current = root.to_path_buf();
    for component in components {
        if let Component::Normal(part) = component {
            current.push(part);
            match std::fs::symlink_metadata(&current) {
                Ok(metadata) => {
                    if metadata.file_type().is_symlink() || !metadata.is_dir() {
                        bail!("unsafe torrent parent directory: {}", current.display());
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    std::fs::create_dir(&current).with_context(|| {
                        format!("could not create directory {}", current.display())
                    })?;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    let canonical_parent = full_path
        .parent()
        .context("torrent file has no parent")?
        .canonicalize()?;
    if !canonical_parent.starts_with(root) {
        bail!("torrent parent escapes its destination");
    }
    Ok(())
}

fn reject_symlink(path: &Path) -> anyhow::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            bail!("refusing to follow torrent symlink: {}", path.display())
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn reject_non_regular_file(path: &Path) -> anyhow::Result<()> {
    reject_symlink(path)?;
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            bail!("torrent output is not a regular file: {}", path.display())
        }
        _ => Ok(()),
    }
}

#[cfg(unix)]
fn read_exact_at(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt as _;
    file.read_exact_at(buf, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt as _;
    while !buf.is_empty() {
        let read = file.seek_read(buf, offset)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "torrent read reached EOF",
            ));
        }
        offset += read as u64;
        buf = &mut buf[read..];
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn read_exact_at(_file: &File, _offset: u64, _buf: &mut [u8]) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "positioned torrent reads are unsupported on this target",
    ))
}

#[cfg(unix)]
fn write_all_at(file: &File, offset: u64, buf: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt as _;
    file.write_all_at(buf, offset)
}

#[cfg(windows)]
fn write_all_at(file: &File, mut offset: u64, mut buf: &[u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt as _;
    while !buf.is_empty() {
        let written = file.seek_write(buf, offset)?;
        if written == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "torrent write made no progress",
            ));
        }
        offset += written as u64;
        buf = &buf[written..];
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn write_all_at(_file: &File, _offset: u64, _buf: &[u8]) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "positioned torrent writes are unsupported on this target",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_absolute_and_windows_alias_paths() {
        for path in [
            "../escape",
            "/absolute",
            "a/../../escape",
            "a/./b",
            "a//b",
            "a/",
            "a\\b",
            "\\\\server\\share",
            "C:/escape",
            "CON",
            "name.",
            "a:b",
        ] {
            assert!(
                validate_relative_path(Path::new(path)).is_err(),
                "accepted {path}"
            );
        }
        assert!(validate_relative_path(Path::new("folder/file.bin")).is_ok());
    }

    #[test]
    fn positioned_io_round_trips() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("data.bin");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        write_all_at(&file, 4, b"nexus").unwrap();
        let mut buf = [0_u8; 5];
        read_exact_at(&file, 4, &mut buf).unwrap();
        assert_eq!(&buf, b"nexus");
    }

    #[test]
    fn take_moves_file_handles_without_discarding_the_list() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("data.bin");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        write_all_at(&file, 4, b"nexus").unwrap();
        let storage = NexusFilesystemStorage {
            root: directory.path().to_path_buf(),
            allow_overwrite: true,
            files: Mutex::new(Some(vec![OpenedFile {
                path,
                file: Some(Arc::new(file)),
                padding: false,
            }])),
        };

        let replacement = storage.take().unwrap();
        let mut buf = [0_u8; 5];
        replacement.pread_exact(0, 4, &mut buf).unwrap();
        assert_eq!(&buf, b"nexus");
        assert!(storage.pread_exact(0, 4, &mut buf).is_err());

        // A second pause must not fail merely because the container was kept.
        let second = storage.take().unwrap();
        assert!(second.pread_exact(0, 4, &mut buf).is_err());
    }
}
