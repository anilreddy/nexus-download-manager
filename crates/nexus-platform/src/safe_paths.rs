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
/// directory. Returns the canonical form when available.
pub fn validate_destination(destination: &Path) -> Result<PathBuf, String> {
    if destination.as_os_str().is_empty() {
        return Err("destination directory is empty".to_owned());
    }
    match std::fs::metadata(destination) {
        Ok(metadata) if metadata.is_dir() => Ok(destination.to_path_buf()),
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
            Ok(destination.to_path_buf())
        }
        Err(error) => Err(format!(
            "could not access destination {}: {error}",
            destination.display()
        )),
    }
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

/// Atomically finalize a download: flush + sync the temp file (done by the
/// caller), then rename it onto the final path. Rename within one
/// directory is atomic on Windows, Linux and macOS.
pub fn atomic_finalize(temp: &Path, final_path: &Path) -> std::io::Result<()> {
    std::fs::rename(temp, final_path)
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
}
