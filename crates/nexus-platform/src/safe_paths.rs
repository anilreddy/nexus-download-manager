//! Safe download paths: filename sanitisation, destination validation,
//! temporary-file handling and atomic finalization. Remote input is
//! untrusted: a filename from a server must never escape the destination
//! directory or overwrite an existing file without explicit consent.

use std::path::{Component, Path, PathBuf};

/// Make a server-supplied filename safe to use inside a destination
/// directory. Removes path separators, control characters, leading dots,
/// and Windows-reserved device names; truncates to 200 chars. Returns
/// `"download"` when nothing usable remains.
pub fn sanitize_filename(raw: &str) -> String {
    // Take the last path segment: a server-supplied "../../etc/passwd"
    // becomes "passwd", never a path.
    let segment = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let mut cleaned: String = segment
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '\0')
        .collect();
    cleaned = cleaned.trim().trim_matches('.').trim().to_owned();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", ".");
    }
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = cleaned
        .rsplit('.')
        .nth(1)
        .unwrap_or(cleaned.as_str())
        .to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        cleaned = format!("_{cleaned}");
    }
    if cleaned.is_empty() {
        return "download".to_owned();
    }
    // Truncate on a char boundary, keeping the extension when possible.
    if cleaned.chars().count() > 200 {
        cleaned = cleaned.chars().take(200).collect();
    }
    cleaned
}

/// Join a sanitized filename onto a destination directory, refusing any
/// result that escapes the directory (defence in depth: `sanitize_filename`
/// already strips separators, this also rejects `..` components).
pub fn safe_join(destination: &Path, filename: &str) -> Option<PathBuf> {
    let filename = sanitize_filename(filename);
    let joined = destination.join(&filename);
    let mut components = joined.components();
    if components.any(|component| matches!(component, Component::ParentDir)) {
        return None;
    }
    Some(joined)
}

/// A destination is valid when it exists (or can be created) and is a
/// directory. Returns its canonical form so later confinement checks compare
/// paths in the same namespace rather than mixing symlink and lexical forms.
pub fn validate_destination(destination: &Path) -> Result<PathBuf, String> {
    if destination.as_os_str().is_empty() {
        return Err("destination directory is empty".to_owned());
    }
    match std::fs::metadata(destination) {
        Ok(metadata) if metadata.is_dir() => std::fs::canonicalize(destination).map_err(|error| {
            format!(
                "could not canonicalize destination {}: {error}",
                destination.display()
            )
        }),
        Ok(_) => Err(format!(
            "destination {} is not a directory",
            destination.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(destination).map_err(|error| {
                format!(
                    "could not create destination {}: {error}",
                    destination.display()
                )
            })?;
            std::fs::canonicalize(destination).map_err(|error| {
                format!(
                    "could not canonicalize destination {}: {error}",
                    destination.display()
                )
            })
        }
        Err(error) => Err(format!(
            "could not access destination {}: {error}",
            destination.display()
        )),
    }
}

/// Resolve a caller-supplied relative destination without allowing an
/// absolute path, `..`, or an existing symlink to escape `root`.
///
/// This is deliberately a synchronous filesystem helper for the platform
/// crate. The remote service has an asynchronous equivalent because its
/// listener runs on Tokio; both use the same component and canonical-root
/// invariants. A final symlink swap immediately before a file operation is
/// still protected by the engine's task-owned staging path and no-replace
/// publication, rather than by a check-only path validation.
pub fn resolve_destination_within(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let root = validate_destination(root)?;
    if relative.as_os_str().is_empty()
        || relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return Err("destination must be a safe relative path".to_owned());
    }
    let mut current = root.clone();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            continue;
        };
        current.push(part);
        match std::fs::metadata(&current) {
            Ok(metadata) if metadata.is_dir() => {
                current = std::fs::canonicalize(&current).map_err(|error| {
                    format!("could not canonicalize destination component: {error}")
                })?;
            }
            Ok(_) => return Err("destination component is not a directory".to_owned()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&current)
                    .map_err(|error| format!("could not create destination component: {error}"))?;
                current = std::fs::canonicalize(&current).map_err(|error| {
                    format!("could not canonicalize destination component: {error}")
                })?;
            }
            Err(error) => {
                return Err(format!("could not access destination component: {error}"));
            }
        }
        if !current.starts_with(&root) {
            return Err("destination escapes the approved download root".to_owned());
        }
    }
    Ok(current)
}

/// Temporary partial file for a download: hidden, inside the destination
/// directory, keyed by task id so two downloads never share one.
pub fn temp_path_for(destination: &Path, filename: &str, task_id: &str) -> PathBuf {
    destination.join(format!(".{}.{task_id}.part", sanitize_filename(filename)))
}

/// Final path that never silently overwrites: when `path` exists, append
/// ` (1)`, ` (2)`, … before the extension.
pub fn unique_final_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download".to_owned());
    let extension = path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()));
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut counter = 1_u32;
    loop {
        let candidate = match &extension {
            Some(extension) => parent.join(format!("{stem} ({counter}){extension}")),
            None => parent.join(format!("{stem} ({counter})")),
        };
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

/// Atomically replace a task-owned metadata file after its temporary file has
/// been written and synced. This is intentionally separate from download
/// publication: session state must replace its previous generation, whereas a
/// completed download must never overwrite an unrelated destination file.
pub fn atomic_replace(temp: &Path, final_path: &Path) -> std::io::Result<()> {
    if temp == final_path {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "temporary and final paths must differ",
        ));
    }
    if temp.parent() != final_path.parent() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "temporary and final paths must be in the same directory",
        ));
    }
    std::fs::rename(temp, final_path)?;
    sync_parent_directory(final_path)
}

/// Publish a completely written and synced temporary file without replacing
/// an existing destination.
///
/// `rename` is not a no-replace operation on Unix: it can overwrite an
/// existing file. A hard link, when it succeeds, atomically adds the final
/// name only if that name does not already exist. Temp and final paths are
/// required to be siblings so the operation stays on one filesystem. The
/// temporary name is removed after publication; a crash between the link and
/// unlink is safe because both names refer to the same complete bytes and the
/// HTTP recovery path reconciles them.
pub fn atomic_finalize(temp: &Path, final_path: &Path) -> std::io::Result<()> {
    if temp == final_path {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "temporary and final paths must differ",
        ));
    }
    if temp.parent() != final_path.parent() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "temporary and final paths must be in the same directory",
        ));
    }
    std::fs::hard_link(temp, final_path)?;
    sync_parent_directory(final_path)?;
    match std::fs::remove_file(temp) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        // The final name is already a complete, published file. Return the
        // cleanup error so callers can reconcile the leftover temp name during
        // recovery instead of deleting or overwriting the published file.
        Err(error) => Err(error),
    }
}

fn sync_parent_directory(path: &Path) -> std::io::Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    #[cfg(unix)]
    {
        std::fs::File::open(parent)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        // Windows does not expose a safe standard-library directory
        // FlushFileBuffers operation. The hard-link publication itself is
        // atomic; the file was already synced by the caller.
        let _ = parent;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_traversal_and_reserved_names() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("..\\..\\secret.txt"), "secret.txt");
        assert_eq!(sanitize_filename(""), "download");
        assert_eq!(sanitize_filename("..."), "download");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("report.pdf"), "report.pdf");
        assert_eq!(
            sanitize_filename("café — ünïcode.zip"),
            "café — ünïcode.zip"
        );
    }

    #[test]
    fn safe_join_never_escapes() {
        let joined = safe_join(Path::new("/tmp/downloads"), "a/b.txt").unwrap();
        assert_eq!(joined, PathBuf::from("/tmp/downloads/b.txt"));
    }

    #[test]
    fn unique_path_does_not_overwrite() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file.txt");
        std::fs::write(&path, b"x").unwrap();
        let unique = unique_final_path(&path);
        assert_ne!(unique, path);
        assert!(unique.to_string_lossy().contains("(1)"));
        assert!(!unique.exists());
    }

    #[test]
    fn atomic_finalize_never_replaces_an_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let temp = directory.path().join(".download.part");
        let final_path = directory.path().join("file.txt");
        std::fs::write(&temp, b"complete").unwrap();
        std::fs::write(&final_path, b"unrelated").unwrap();
        let error = atomic_finalize(&temp, &final_path).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&final_path).unwrap(), b"unrelated");
        assert_eq!(std::fs::read(&temp).unwrap(), b"complete");
    }

    #[test]
    fn atomic_finalize_publishes_complete_bytes_and_removes_temp() {
        let directory = tempfile::tempdir().unwrap();
        let temp = directory.path().join(".download.part");
        let final_path = directory.path().join("file.txt");
        std::fs::write(&temp, b"complete").unwrap();
        atomic_finalize(&temp, &final_path).unwrap();
        assert_eq!(std::fs::read(&final_path).unwrap(), b"complete");
        assert!(!temp.exists());
    }

    #[test]
    fn atomic_replace_updates_an_existing_session_file() {
        let directory = tempfile::tempdir().unwrap();
        let temporary = directory.path().join("session.tmp");
        let session = directory.path().join("session.json");
        std::fs::write(&temporary, b"new").unwrap();
        std::fs::write(&session, b"old").unwrap();
        atomic_replace(&temporary, &session).unwrap();
        assert_eq!(std::fs::read(&session).unwrap(), b"new");
        assert!(!temporary.exists());
    }

    #[test]
    fn relative_destination_cannot_escape_or_follow_a_symlink() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let outside = directory.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        assert!(resolve_destination_within(&root, Path::new("/tmp")).is_err());
        assert!(resolve_destination_within(&root, Path::new("../outside")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
            assert!(resolve_destination_within(&root, Path::new("link/file")).is_err());
        }
        let nested = resolve_destination_within(&root, Path::new("nested/file")).unwrap();
        assert!(nested.starts_with(std::fs::canonicalize(root).unwrap()));
    }
}
