use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::error::{KosterError, Result};

/// Cross-platform directory layout for Koster launcher files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KosterPaths {
    config_dir: PathBuf,
    data_dir: PathBuf,
    cache_dir: PathBuf,
}

impl KosterPaths {
    /// Resolves standard OS-specific directories via `directories::ProjectDirs`.
    pub fn system() -> Result<Self> {
        let dirs = ProjectDirs::from("gg", "koster", "Koster").ok_or_else(|| {
            KosterError::InvalidConfig(
                "Could not determine system directories for Koster".to_string(),
            )
        })?;

        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            data_dir: dirs.data_local_dir().to_path_buf(),
            cache_dir: dirs.cache_dir().to_path_buf(),
        })
    }

    /// Creates a self-contained directory layout rooted at `root` (for portable mode and tests).
    pub fn from_root(root: PathBuf) -> Self {
        Self {
            config_dir: root.clone(),
            data_dir: root.clone(),
            cache_dir: root.join("cache"),
        }
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.json")
    }

    pub fn accounts_file(&self) -> PathBuf {
        self.config_dir.join("accounts.json")
    }

    pub fn instances_dir(&self) -> PathBuf {
        self.data_dir.join("instances")
    }

    pub fn instance_dir(&self, id: &str) -> PathBuf {
        self.instances_dir().join(id)
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.data_dir.join("assets")
    }

    pub fn libraries_dir(&self) -> PathBuf {
        self.data_dir.join("libraries")
    }

    pub fn versions_dir(&self) -> PathBuf {
        self.data_dir.join("versions")
    }

    pub fn runtimes_dir(&self) -> PathBuf {
        self.data_dir.join("runtimes")
    }

    pub fn backgrounds_dir(&self) -> PathBuf {
        self.data_dir.join("backgrounds")
    }

    pub fn skins_dir(&self) -> PathBuf {
        self.data_dir.join("skins")
    }

    pub fn skins_library_dir(&self) -> PathBuf {
        self.skins_dir().join("library")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.cache_dir.clone()
    }

    /// Creates all base directories required by the launcher.
    pub fn ensure_base_dirs(&self) -> Result<()> {
        let dirs = [
            self.config_dir.clone(),
            self.data_dir.clone(),
            self.instances_dir(),
            self.assets_dir(),
            self.libraries_dir(),
            self.versions_dir(),
            self.runtimes_dir(),
            self.cache_dir(),
        ];

        for dir in dirs {
            fs::create_dir_all(&dir)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn from_root_creates_all_base_dirs() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());

        paths.ensure_base_dirs().unwrap();

        assert!(paths.config_dir().is_dir());
        assert!(paths.instances_dir().is_dir());
        assert!(paths.assets_dir().is_dir());
        assert!(paths.libraries_dir().is_dir());
        assert!(paths.versions_dir().is_dir());
        assert!(paths.runtimes_dir().is_dir());
        assert!(paths.cache_dir().is_dir());
        assert_eq!(paths.config_file(), tmp.path().join("config.json"));
        assert_eq!(paths.accounts_file(), tmp.path().join("accounts.json"));
        assert_eq!(
            paths.instance_dir("demo"),
            tmp.path().join("instances").join("demo")
        );
    }
}
