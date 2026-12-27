use std::path::PathBuf;

/// Platform-owned locations for user configuration and application state.
#[derive(Clone, Debug)]
pub struct LocalApplicationPaths {
    root: PathBuf,
}

impl LocalApplicationPaths {
    pub fn discover() -> Self {
        if let Some(root) = std::env::var_os("NEXUS_DATA_DIR").map(PathBuf::from) {
            return Self { root };
        }
        let base = platform_base_directory();
        Self {
            root: base.join("NEXUS"),
        }
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn database_file(&self) -> PathBuf {
        self.root.join("nexus.db")
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }
}

#[cfg(target_os = "windows")]
fn platform_base_directory() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("AppData/Roaming"))
        })
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(target_os = "macos")]
fn platform_base_directory() -> PathBuf {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"))
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_base_directory() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(not(any(unix, target_os = "windows")))]
fn platform_base_directory() -> PathBuf {
    std::env::temp_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_stable_and_separate() {
        let paths = LocalApplicationPaths::from_root("/tmp/nexus-test");
        assert_eq!(
            paths.config_file(),
            PathBuf::from("/tmp/nexus-test/config.toml")
        );
        assert_eq!(
            paths.database_file(),
            PathBuf::from("/tmp/nexus-test/nexus.db")
        );
        assert_ne!(paths.config_file(), paths.database_file());
    }
}
