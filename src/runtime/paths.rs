//! Per-user application paths.

use std::env;
use std::path::{Path, PathBuf};

use crate::error::OmnimizoError;

/// Per-user Omnimizo directories and file locations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    roaming_dir: PathBuf,
    local_dir: PathBuf,
    config_file: PathBuf,
    backup_file: PathBuf,
    recovery_journal_file: PathBuf,
    log_dir: PathBuf,
}

impl AppPaths {
    /// Build paths beneath explicit roaming and local application-data roots.
    ///
    /// Tests use this constructor with a temporary directory so no real user profile is
    /// touched.
    pub fn from_bases(roaming_base: &Path, local_base: &Path) -> Self {
        let roaming_dir = roaming_base.join("Omnimizo");
        let local_dir = local_base.join("Omnimizo");
        let config_file = roaming_dir.join("config.json");
        let backup_file = roaming_dir.join("config.backup.json");
        let recovery_journal_file = local_dir.join("recovery-journal.json");
        let log_dir = local_dir.join("logs");

        Self {
            roaming_dir,
            local_dir,
            config_file,
            backup_file,
            recovery_journal_file,
            log_dir,
        }
    }

    /// Discover the current user's application-data directories.
    pub fn discover() -> Result<Self, OmnimizoError> {
        let roaming = env_dir("APPDATA")
            .or_else(|| {
                env_dir("USERPROFILE").map(|profile| profile.join("AppData").join("Roaming"))
            })
            .ok_or_else(|| {
                OmnimizoError::App(
                    "could not determine the roaming application-data directory (APPDATA is not set)"
                        .into(),
                )
            })?;

        let local = env_dir("LOCALAPPDATA").ok_or_else(|| {
            OmnimizoError::App(
                "could not determine the local application-data directory (LOCALAPPDATA is not set)"
                    .into(),
            )
        })?;

        Ok(Self::from_bases(&roaming, &local))
    }

    /// Directory holding persistent configuration.
    pub fn roaming_dir(&self) -> &Path {
        &self.roaming_dir
    }

    /// Directory holding local, non-roaming state such as logs.
    pub fn local_dir(&self) -> &Path {
        &self.local_dir
    }

    /// Primary configuration file.
    pub fn config_file(&self) -> &Path {
        &self.config_file
    }

    /// Backup of the last valid configuration.
    pub fn backup_file(&self) -> &Path {
        &self.backup_file
    }

    /// Recovery journal tracking pending shell modifications for crash recovery.
    pub fn recovery_journal_file(&self) -> &Path {
        &self.recovery_journal_file
    }

    /// Directory holding rolling diagnostic logs.
    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }
}

fn env_dir(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty() && path.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_uses_omnimizo_subdirectories() {
        let base = Path::new("C:/Users/Example/AppData");
        let paths = AppPaths::from_bases(&base.join("Roaming"), &base.join("Local"));

        assert_eq!(paths.roaming_dir(), base.join("Roaming").join("Omnimizo"));
        assert_eq!(paths.local_dir(), base.join("Local").join("Omnimizo"));
        assert_eq!(
            paths.config_file(),
            base.join("Roaming").join("Omnimizo").join("config.json")
        );
        assert_eq!(
            paths.backup_file(),
            base.join("Roaming")
                .join("Omnimizo")
                .join("config.backup.json")
        );
        assert_eq!(
            paths.recovery_journal_file(),
            base.join("Local")
                .join("Omnimizo")
                .join("recovery-journal.json")
        );
        assert_eq!(
            paths.log_dir(),
            base.join("Local").join("Omnimizo").join("logs")
        );
    }
}
