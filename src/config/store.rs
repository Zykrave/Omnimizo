//! Persistent configuration store with atomic writes, backup, and corruption recovery.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::config::schema::{self, AppConfig};
use crate::error::ConfigError;

/// How the current configuration was obtained during [`ConfigStore::load`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    /// Primary configuration loaded normally.
    Loaded,
    /// No primary or backup existed; defaults were supplied.
    DefaultsCreated,
    /// A legacy primary configuration was migrated.
    Migrated {
        /// Schema version found in the file before migration.
        from: u32,
    },
    /// The primary configuration was unusable and the backup was loaded instead.
    RecoveredFromBackup,
    /// Neither primary nor backup was usable; defaults were supplied.
    ResetAfterCorruption,
}

impl LoadStatus {
    /// Human-readable note shown in diagnostics and the UI.
    pub fn message(&self) -> Option<String> {
        match self {
            Self::Loaded => None,
            Self::DefaultsCreated => Some("Started with default settings.".into()),
            Self::Migrated { from } => {
                Some(format!("Migrated configuration from schema version {from}."))
            }
            Self::RecoveredFromBackup => {
                Some("Primary configuration was unusable; restored the last valid backup.".into())
            }
            Self::ResetAfterCorruption => Some(
                "Configuration could not be recovered; defaults were restored and the unreadable file was kept for diagnosis."
                    .into(),
            ),
        }
    }
}

/// Result of loading configuration. Loading always yields a usable configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadOutcome {
    /// Usable configuration, either loaded, recovered, migrated, or default.
    pub config: AppConfig,
    /// How the configuration was obtained.
    pub status: LoadStatus,
    /// Non-fatal problems worth logging or showing to the user.
    pub warnings: Vec<String>,
}

/// Reads and writes the user's configuration file.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
    backup_path: PathBuf,
}

impl ConfigStore {
    /// Create a store for the given primary config path. The backup sits beside it.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let backup_path = backup_path_for(&path);
        Self { path, backup_path }
    }

    /// Primary configuration path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Backup configuration path.
    pub fn backup_path(&self) -> &Path {
        &self.backup_path
    }

    /// Load configuration, falling back to backup and finally defaults.
    ///
    /// This method never fails: unreadable files are preserved for diagnosis and reported in
    /// [`LoadOutcome::warnings`].
    pub fn load(&self) -> LoadOutcome {
        let mut warnings = Vec::new();

        match read_config(&self.path) {
            ReadResult::Valid {
                config,
                migrated_from,
            } => LoadOutcome {
                config,
                status: migrated_from
                    .map_or(LoadStatus::Loaded, |from| LoadStatus::Migrated { from }),
                warnings,
            },
            ReadResult::Missing => match read_config(&self.backup_path) {
                ReadResult::Valid { config, .. } => {
                    warnings.push(
                        "Primary configuration was missing; loaded the last valid backup.".into(),
                    );
                    quarantine_with_warning(&self.path, &mut warnings);
                    LoadOutcome {
                        config,
                        status: LoadStatus::RecoveredFromBackup,
                        warnings,
                    }
                }
                ReadResult::Missing => LoadOutcome {
                    config: AppConfig::default(),
                    status: LoadStatus::DefaultsCreated,
                    warnings,
                },
                ReadResult::Invalid(error) => {
                    warnings.push(format!(
                        "Primary configuration was missing and the backup was unusable: {error}"
                    ));
                    quarantine_with_warning(&self.backup_path, &mut warnings);
                    LoadOutcome {
                        config: AppConfig::default(),
                        status: LoadStatus::DefaultsCreated,
                        warnings,
                    }
                }
            },
            ReadResult::Invalid(primary_error) => {
                warnings.push(format!(
                    "Primary configuration could not be loaded: {primary_error}"
                ));
                let backup = read_config(&self.backup_path);
                quarantine_with_warning(&self.path, &mut warnings);

                match backup {
                    ReadResult::Valid { config, .. } => {
                        warnings.push("Recovered configuration from the last valid backup.".into());
                        LoadOutcome {
                            config,
                            status: LoadStatus::RecoveredFromBackup,
                            warnings,
                        }
                    }
                    ReadResult::Missing => {
                        warnings.push(
                            "No valid backup was available; starting from default settings.".into(),
                        );
                        LoadOutcome {
                            config: AppConfig::default(),
                            status: LoadStatus::ResetAfterCorruption,
                            warnings,
                        }
                    }
                    ReadResult::Invalid(backup_error) => {
                        warnings.push(format!(
                            "The backup configuration was also unusable: {backup_error}"
                        ));
                        quarantine_with_warning(&self.backup_path, &mut warnings);
                        warnings.push(
                            "No valid backup was available; starting from default settings.".into(),
                        );
                        LoadOutcome {
                            config: AppConfig::default(),
                            status: LoadStatus::ResetAfterCorruption,
                            warnings,
                        }
                    }
                }
            }
        }
    }

    /// Validate and atomically save configuration.
    ///
    /// Before replacing a valid primary file, its bytes are written atomically to the backup
    /// path. An invalid primary file is quarantined and never replaces a valid backup.
    pub fn save(&self, config: &AppConfig) -> Result<(), ConfigError> {
        schema::validate(config)?;
        let json = schema::to_json_string(config)?;

        let parent = parent_dir(&self.path);
        fs::create_dir_all(parent).map_err(io_error)?;

        match fs::read(&self.path) {
            Ok(existing) => {
                let valid = serde_json::from_slice::<Value>(&existing)
                    .ok()
                    .is_some_and(|value| schema::from_value(value).is_ok());
                if valid {
                    write_atomic(&self.backup_path, &existing).map_err(io_error)?;
                } else {
                    // The unreadable primary must not be copied over the last valid backup.
                    let _ = quarantine(&self.path);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(error)),
        }

        write_atomic(&self.path, json.as_bytes()).map_err(io_error)
    }
}

/// Compute the backup file path beside a primary config file.
pub fn backup_path_for(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.json");
    let stem = file_name.strip_suffix(".json").unwrap_or(file_name);
    path.with_file_name(format!("{stem}.backup.json"))
}

/// Parse imported JSON text using the same migration and validation rules as startup.
pub fn parse_import(text: &str) -> Result<AppConfig, ConfigError> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| ConfigError::Parse(error.to_string()))?;
    schema::from_value(value)
}

/// Read and parse an exported configuration file.
pub fn import_from_path(path: &Path) -> Result<AppConfig, ConfigError> {
    let text = fs::read_to_string(path).map_err(io_error)?;
    parse_import(&text)
}

/// Write a configuration snapshot to an arbitrary path. This does not touch the live
/// configuration or its backup.
pub fn export_to_path(path: &Path, config: &AppConfig) -> Result<(), ConfigError> {
    let json = schema::to_json_string(config)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(io_error)?;
    }
    write_atomic(path, json.as_bytes()).map_err(io_error)
}

enum ReadResult {
    Missing,
    Valid {
        config: AppConfig,
        migrated_from: Option<u32>,
    },
    Invalid(String),
}

fn read_config(path: &Path) -> ReadResult {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return ReadResult::Missing,
        Err(error) => return ReadResult::Invalid(format!("could not read file: {error}")),
    };

    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(error) => return ReadResult::Invalid(format!("invalid JSON: {error}")),
    };
    let migrated_from = schema::detected_migration_source(&value);

    match schema::from_value(value) {
        Ok(config) => ReadResult::Valid {
            config,
            migrated_from,
        },
        Err(error) => ReadResult::Invalid(error.to_string()),
    }
}

fn quarantine_with_warning(path: &Path, warnings: &mut Vec<String>) {
    if !path.exists() {
        return;
    }
    match quarantine(path) {
        Ok(destination) => warnings.push(format!(
            "Preserved the unreadable file as {}.",
            destination.display()
        )),
        Err(error) => warnings.push(format!(
            "Could not preserve the unreadable file {}: {error}",
            path.display()
        )),
    }
}

fn quarantine(path: &Path) -> io::Result<PathBuf> {
    let parent = parent_dir(path);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("config");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);

    let mut last_error = None;
    for attempt in 0..100u32 {
        let candidate = parent.join(format!(
            "{stem}.corrupt-{stamp}-{}-{attempt}.json",
            std::process::id()
        ));
        match fs::rename(path, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }

    Err(last_error.unwrap_or_else(|| io::Error::other("could not allocate a quarantine name")))
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = parent_dir(path);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(".{file_name}.tmp-{}-{counter}", std::process::id()));

    let result = (|| -> io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

fn io_error(error: io::Error) -> ConfigError {
    ConfigError::Io(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::schema::{CURRENT_SCHEMA_VERSION, StoredFeatureConfig};
    use serde_json::json;
    use std::collections::BTreeMap;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "omnimizo-test-{label}-{}-{nanos}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_config(enabled: bool) -> AppConfig {
        let mut features = BTreeMap::new();
        features.insert(
            "legacy.future_feature".to_string(),
            StoredFeatureConfig::new(enabled, json!({ "legacy_option": true, "level": 3 })),
        );
        AppConfig {
            schema_version: CURRENT_SCHEMA_VERSION,
            ui: crate::config::UiConfig::default(),
            features,
            ..AppConfig::default()
        }
    }

    fn file_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .expect("read temp dir")
            .map(|entry| {
                entry
                    .expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    #[test]
    fn missing_file_loads_defaults_without_writing() {
        let dir = TempDir::new("missing");
        let store = ConfigStore::new(dir.path().join("config.json"));

        let outcome = store.load();
        assert_eq!(outcome.status, LoadStatus::DefaultsCreated);
        assert_eq!(outcome.config, AppConfig::default());
        assert!(outcome.warnings.is_empty());
        assert!(file_names(dir.path()).is_empty());
    }

    #[test]
    fn save_then_load_round_trips_and_preserves_unknown_feature_ids() {
        let dir = TempDir::new("roundtrip");
        let store = ConfigStore::new(dir.path().join("config.json"));
        let config = sample_config(true);

        store.save(&config).expect("save config");
        let outcome = store.load();

        assert_eq!(outcome.status, LoadStatus::Loaded);
        assert_eq!(outcome.config, config);
        assert_eq!(file_names(dir.path()), vec!["config.json".to_string()]);
    }

    #[test]
    fn second_save_backs_up_previous_valid_config_and_leaves_no_temp_files() {
        let dir = TempDir::new("backup");
        let store = ConfigStore::new(dir.path().join("config.json"));
        let first = sample_config(true);
        let second = sample_config(false);

        store.save(&first).expect("first save");
        store.save(&second).expect("second save");

        let backup = fs::read_to_string(store.backup_path()).expect("read backup");
        let backup_config: AppConfig = serde_json::from_str(&backup).expect("parse backup");
        assert_eq!(backup_config, first);
        assert_eq!(
            file_names(dir.path()),
            vec!["config.backup.json".to_string(), "config.json".to_string()]
        );
    }

    #[test]
    fn malformed_primary_recovers_from_valid_backup_and_quarantines_primary() {
        let dir = TempDir::new("recover");
        let store = ConfigStore::new(dir.path().join("config.json"));
        let backup_config = sample_config(true);
        store.save(&backup_config).expect("first save");
        store.save(&sample_config(false)).expect("second save");
        fs::write(store.path(), b"{ not valid json").expect("corrupt primary");

        let outcome = store.load();

        assert_eq!(outcome.status, LoadStatus::RecoveredFromBackup);
        assert_eq!(outcome.config, backup_config);
        assert!(!outcome.warnings.is_empty());
        assert!(!store.path().exists());
        assert!(
            file_names(dir.path())
                .iter()
                .any(|name| name.contains(".corrupt-"))
        );
    }

    #[test]
    fn malformed_primary_and_backup_reset_to_defaults() {
        let dir = TempDir::new("reset");
        let store = ConfigStore::new(dir.path().join("config.json"));
        fs::write(store.path(), b"not json").expect("write bad primary");
        fs::write(store.backup_path(), b"also not json").expect("write bad backup");

        let outcome = store.load();

        assert_eq!(outcome.status, LoadStatus::ResetAfterCorruption);
        assert_eq!(outcome.config, AppConfig::default());
        assert!(!store.path().exists());
        assert!(
            file_names(dir.path())
                .iter()
                .any(|name| name.starts_with("config.corrupt-"))
        );
        assert!(
            file_names(dir.path())
                .iter()
                .any(|name| name.starts_with("config.backup.corrupt-"))
        );
    }

    #[test]
    fn save_does_not_replace_valid_backup_with_corrupt_primary() {
        let dir = TempDir::new("preserve-backup");
        let store = ConfigStore::new(dir.path().join("config.json"));
        let good_backup = sample_config(true);
        fs::write(
            store.backup_path(),
            schema::to_json_string(&good_backup).expect("serialize backup"),
        )
        .expect("write backup");
        fs::write(store.path(), b"corrupt primary").expect("write corrupt primary");

        let replacement = sample_config(false);
        store.save(&replacement).expect("save replacement");

        let loaded = store.load();
        assert_eq!(loaded.status, LoadStatus::Loaded);
        assert_eq!(loaded.config, replacement);
        let backup: AppConfig =
            serde_json::from_str(&fs::read_to_string(store.backup_path()).expect("read backup"))
                .expect("parse backup");
        assert_eq!(backup, good_backup);
    }

    #[test]
    fn missing_primary_with_valid_backup_recovers() {
        let dir = TempDir::new("missing-primary");
        let store = ConfigStore::new(dir.path().join("config.json"));
        let backup_config = sample_config(true);
        fs::write(
            store.backup_path(),
            schema::to_json_string(&backup_config).expect("serialize backup"),
        )
        .expect("write backup");

        let outcome = store.load();

        assert_eq!(outcome.status, LoadStatus::RecoveredFromBackup);
        assert_eq!(outcome.config, backup_config);
    }

    #[test]
    fn legacy_version_zero_is_migrated_on_load() {
        let dir = TempDir::new("migration");
        let store = ConfigStore::new(dir.path().join("config.json"));
        fs::write(
            store.path(),
            r#"{"schema_version":0,"features":{"legacy.feature":{"enabled":true,"settings":{}}}}"#,
        )
        .expect("write legacy config");

        let outcome = store.load();

        assert_eq!(outcome.status, LoadStatus::Migrated { from: 0 });
        assert_eq!(outcome.config.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(outcome.config.features.contains_key("legacy.feature"));
    }

    #[test]
    fn future_schema_version_is_quarantined_and_reset() {
        let dir = TempDir::new("future");
        let store = ConfigStore::new(dir.path().join("config.json"));
        fs::write(
            store.path(),
            format!(
                r#"{{"schema_version":{},"features":{{}}}}"#,
                CURRENT_SCHEMA_VERSION + 1
            ),
        )
        .expect("write future config");

        let outcome = store.load();

        assert_eq!(outcome.status, LoadStatus::ResetAfterCorruption);
        assert_eq!(outcome.config, AppConfig::default());
        assert!(!store.path().exists());
    }

    #[test]
    fn save_rejects_invalid_config_without_creating_files() {
        let dir = TempDir::new("invalid-save");
        let store = ConfigStore::new(dir.path().join("config.json"));
        let config = AppConfig {
            schema_version: 0,
            ..AppConfig::default()
        };

        assert!(store.save(&config).is_err());
        assert!(file_names(dir.path()).is_empty());
    }

    #[test]
    fn legacy_version_one_is_migrated_on_load_with_ui_defaults() {
        let dir = TempDir::new("migration-v1");
        let store = ConfigStore::new(dir.path().join("config.json"));
        fs::write(
            store.path(),
            r#"{"schema_version":1,"features":{"legacy.feature":{"enabled":false,"settings":{}}}}"#,
        )
        .expect("write legacy config");

        let outcome = store.load();

        assert_eq!(outcome.status, LoadStatus::Migrated { from: 1 });
        assert_eq!(outcome.config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(outcome.config.ui, crate::config::UiConfig::default());
        assert!(outcome.config.features.contains_key("legacy.feature"));
    }

    #[test]
    fn exported_snapshot_can_be_imported_and_keeps_ui_preferences() {
        let dir = TempDir::new("export-import");
        let mut config = sample_config(true);
        config.ui.theme = crate::config::ThemeMode::Light;
        config.ui.accent = Some([0x5c, 0xa8, 0xf5]);
        config.ui.favorites.insert("taskbar.appearance".to_string());
        let export_path = dir.path().join("nested").join("omnimizo-export.json");

        export_to_path(&export_path, &config).expect("export config");
        let imported = import_from_path(&export_path).expect("import config");

        assert_eq!(imported, config);
    }

    #[test]
    fn parse_import_migrates_legacy_and_rejects_garbage() {
        let migrated = parse_import(
            r#"{"schema_version":1,"features":{"taskbar.appearance":{"enabled":false,"settings":{}}}}"#,
        )
        .expect("migrate import");
        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(migrated.features.contains_key("taskbar.appearance"));

        assert!(parse_import("not json").is_err());
        assert!(parse_import(r#"{"schema_version":999}"#).is_err());
    }
}
