//! Versioned configuration schema and migrations.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::ConfigError;
use crate::features::FeatureId;

/// Schema version written by this build.
pub const CURRENT_SCHEMA_VERSION: u32 = 4;

/// Maximum profile name length in characters.
pub const MAX_PROFILE_NAME_LEN: usize = 40;

/// Validate a user-facing profile name.
///
/// Names are trimmed by callers before validation, contain only ASCII letters, digits,
/// spaces, hyphens, and underscores, and are at most [`MAX_PROFILE_NAME_LEN`] characters.
pub fn validate_profile_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("profile name cannot be empty".into());
    }
    if name.chars().count() > MAX_PROFILE_NAME_LEN {
        return Err(format!(
            "profile name must be at most {MAX_PROFILE_NAME_LEN} characters"
        ));
    }
    if name.trim() != name {
        return Err("profile name cannot start or end with whitespace".into());
    }
    if !name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, ' ' | '-' | '_'))
    {
        return Err("profile name may contain only letters, digits, spaces, '-' and '_'".into());
    }
    Ok(())
}

/// Theme preference persisted in the user's configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// Follow the Windows app theme.
    System,
    /// Always use the light palette.
    Light,
    /// Always use the dark palette.
    #[default]
    Dark,
}

impl ThemeMode {
    /// Every mode in display order.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// Display label used by settings.
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// Interface preferences persisted alongside feature configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UiConfig {
    /// Light, dark, or follow-system theme.
    pub theme: ThemeMode,
    /// Optional custom accent colour as sRGB bytes. `None` uses the default coral.
    pub accent: Option<[u8; 3]>,
    /// Feature IDs marked as favorites.
    pub favorites: BTreeSet<String>,
}

/// Application-level preferences that are not shell feature settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GeneralConfig {
    /// Register Omnimizo to start with the current user's Windows session.
    pub start_with_windows: bool,
    /// Hide the window to the notification area instead of exiting when it is closed.
    pub close_to_tray: bool,
    /// Check the releases page for a newer version shortly after startup.
    pub check_updates_on_startup: bool,
}

/// A named snapshot of feature states and settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ProfileConfig {
    /// Feature states and settings captured in this profile, keyed by feature ID.
    pub features: BTreeMap<String, StoredFeatureConfig>,
}

/// Persisted Omnimizo configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    /// Version of the on-disk schema. See [`CURRENT_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Interface preferences.
    #[serde(default)]
    pub ui: UiConfig,
    /// General application preferences.
    #[serde(default)]
    pub general: GeneralConfig,
    /// Per-feature persisted state, keyed by stable feature ID.
    #[serde(default)]
    pub features: BTreeMap<String, StoredFeatureConfig>,
    /// Named feature-set profiles, keyed by validated profile name.
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileConfig>,
    /// Profile most recently applied or saved.
    #[serde(default)]
    pub active_profile: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            ui: UiConfig::default(),
            general: GeneralConfig::default(),
            features: BTreeMap::new(),
            profiles: BTreeMap::new(),
            active_profile: None,
        }
    }
}

/// Persisted state for one feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredFeatureConfig {
    /// Whether the user wants the feature enabled. Unsupported features are forced to false
    /// when the registry applies the configuration.
    #[serde(default)]
    pub enabled: bool,
    /// Feature-owned settings. Each feature validates and interprets its own object.
    #[serde(default = "empty_settings")]
    pub settings: Value,
}

impl Default for StoredFeatureConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            settings: empty_settings(),
        }
    }
}

impl StoredFeatureConfig {
    /// Create a stored feature entry.
    pub fn new(enabled: bool, settings: Value) -> Self {
        Self { enabled, settings }
    }
}

fn empty_settings() -> Value {
    Value::Object(Map::new())
}

/// Validate schema-level invariants. Feature-owned setting rules are validated by the
/// feature registry.
pub fn validate(config: &AppConfig) -> Result<(), ConfigError> {
    if config.schema_version > CURRENT_SCHEMA_VERSION {
        return Err(ConfigError::UnsupportedVersion {
            found: config.schema_version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    if config.schema_version != CURRENT_SCHEMA_VERSION {
        return Err(ConfigError::Validation(format!(
            "schema_version {} must be migrated to {CURRENT_SCHEMA_VERSION} before saving",
            config.schema_version
        )));
    }

    for id in &config.ui.favorites {
        FeatureId::new(id.as_str()).map_err(|error| {
            ConfigError::Validation(format!("invalid favorite feature id '{id}': {error}"))
        })?;
    }

    validate_feature_map(&config.features, "feature")?;

    for (name, profile) in &config.profiles {
        validate_profile_name(name).map_err(|message| {
            ConfigError::Validation(format!("invalid profile name '{name}': {message}"))
        })?;
        validate_feature_map(&profile.features, "profile feature")?;
    }

    if let Some(active) = &config.active_profile {
        validate_profile_name(active).map_err(|message| {
            ConfigError::Validation(format!("invalid active profile name '{active}': {message}"))
        })?;
        if !config.profiles.contains_key(active) {
            return Err(ConfigError::Validation(format!(
                "active profile '{active}' does not exist"
            )));
        }
    }

    Ok(())
}

fn validate_feature_map(
    features: &BTreeMap<String, StoredFeatureConfig>,
    context: &str,
) -> Result<(), ConfigError> {
    for (id, feature) in features {
        FeatureId::new(id).map_err(|error| {
            ConfigError::Validation(format!("invalid feature id '{id}': {error}"))
        })?;
        if !feature.settings.is_object() {
            return Err(ConfigError::Validation(format!(
                "settings for {context} '{id}' must be a JSON object"
            )));
        }
    }
    Ok(())
}

/// Parse and migrate a JSON value into the current schema.
pub fn from_value(mut value: Value) -> Result<AppConfig, ConfigError> {
    if !value.is_object() {
        return Err(ConfigError::Validation(
            "top-level configuration must be a JSON object".into(),
        ));
    }

    loop {
        let object = value.as_object().ok_or_else(|| {
            ConfigError::Validation("top-level configuration must be a JSON object".into())
        })?;
        let raw_version = object.get("schema_version").ok_or_else(|| {
            ConfigError::Validation("missing required field 'schema_version'".into())
        })?;
        let version_u64 = raw_version.as_u64().ok_or_else(|| {
            ConfigError::Validation("'schema_version' must be a non-negative integer".into())
        })?;
        let version = u32::try_from(version_u64).map_err(|_| ConfigError::UnsupportedVersion {
            found: u32::MAX,
            supported: CURRENT_SCHEMA_VERSION,
        })?;

        if version > CURRENT_SCHEMA_VERSION {
            return Err(ConfigError::UnsupportedVersion {
                found: version,
                supported: CURRENT_SCHEMA_VERSION,
            });
        }
        if version == CURRENT_SCHEMA_VERSION {
            break;
        }

        value = migrate_step(value, version)?;
    }

    let config: AppConfig =
        serde_json::from_value(value).map_err(|error| ConfigError::Parse(error.to_string()))?;
    validate(&config)?;
    Ok(config)
}

fn object_mut(value: &mut Value) -> Result<&mut Map<String, Value>, ConfigError> {
    value.as_object_mut().ok_or_else(|| {
        ConfigError::Validation("top-level configuration must be a JSON object".into())
    })
}

fn migrate_step(mut value: Value, from: u32) -> Result<Value, ConfigError> {
    match from {
        // Version 0 is the pre-versioning layout: it has the same feature fields but no
        // schema marker, so step 0 -> 1 only stamps the version.
        0 => {
            object_mut(&mut value)?.insert("schema_version".into(), Value::from(1));
            Ok(value)
        }
        // Version 1 had no interface preferences. Add the defaults and stamp version 2.
        1 => {
            let object = object_mut(&mut value)?;
            object.insert("schema_version".into(), Value::from(2));
            if !object.contains_key("ui") {
                let ui = serde_json::to_value(UiConfig::default())
                    .map_err(|error| ConfigError::Serialize(error.to_string()))?;
                object.insert("ui".into(), ui);
            }
            Ok(value)
        }
        // Version 2 had no saved profiles. Add empty defaults and stamp version 3.
        2 => {
            let object = object_mut(&mut value)?;
            object.insert("schema_version".into(), Value::from(3));
            if !object.contains_key("profiles") {
                object.insert("profiles".into(), Value::Object(Map::new()));
            }
            if !object.contains_key("active_profile") {
                object.insert("active_profile".into(), Value::Null);
            }
            Ok(value)
        }
        // Version 3 had no general application preferences. Add defaults and stamp version 4.
        3 => {
            let object = object_mut(&mut value)?;
            object.insert("schema_version".into(), Value::from(4));
            if !object.contains_key("general") {
                let general = serde_json::to_value(GeneralConfig::default())
                    .map_err(|error| ConfigError::Serialize(error.to_string()))?;
                object.insert("general".into(), general);
            }
            Ok(value)
        }
        other => Err(ConfigError::Validation(format!(
            "no migration path from schema version {other}"
        ))),
    }
}

/// Serialize a validated configuration as pretty JSON with a trailing newline.
pub fn to_json_string(config: &AppConfig) -> Result<String, ConfigError> {
    validate(config)?;
    let mut text = serde_json::to_string_pretty(config)
        .map_err(|error| ConfigError::Serialize(error.to_string()))?;
    text.push('\n');
    Ok(text)
}

/// Extract the schema version before a full parse, used only for load reporting.
pub(crate) fn detected_migration_source(value: &Value) -> Option<u32> {
    match value.get("schema_version").and_then(Value::as_u64) {
        Some(version) if version < u64::from(CURRENT_SCHEMA_VERSION) => u32::try_from(version).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_zero_config_migrates_to_current() {
        let legacy = serde_json::json!({
            "schema_version": 0,
            "features": {
                "legacy.feature": { "enabled": false, "settings": { "value": 1 } }
            }
        });
        let config = from_value(legacy).expect("version 0 should migrate");
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(config.features.contains_key("legacy.feature"));
        assert_eq!(config.ui, UiConfig::default());
    }

    #[test]
    fn version_one_config_migrates_with_ui_defaults() {
        let legacy = serde_json::json!({
            "schema_version": 1,
            "features": {
                "taskbar.appearance": { "enabled": false, "settings": {} }
            }
        });
        let config = from_value(legacy).expect("version 1 should migrate");
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(config.ui, UiConfig::default());
        assert!(config.features.contains_key("taskbar.appearance"));
    }

    #[test]
    fn version_two_config_migrates_with_empty_profiles() {
        let legacy = serde_json::json!({
            "schema_version": 2,
            "ui": { "theme": "light", "accent": [1, 2, 3], "favorites": [] },
            "features": {}
        });
        let config = from_value(legacy).expect("version 2 should migrate");
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(config.ui.theme, ThemeMode::Light);
        assert!(config.profiles.is_empty());
        assert_eq!(config.active_profile, None);
    }

    #[test]
    fn ui_preferences_round_trip() {
        let mut config = AppConfig::default();
        config.ui.theme = ThemeMode::Light;
        config.ui.accent = Some([0x12, 0x34, 0x56]);
        config.ui.favorites.insert("taskbar.appearance".into());
        config.ui.favorites.insert("explorer.folder_sizes".into());

        let text = to_json_string(&config).expect("serialize");
        let parsed: Value = serde_json::from_str(&text).expect("parse json");
        let restored = from_value(parsed).expect("restore config");

        assert_eq!(restored, config);
        assert!(text.contains("\"schema_version\": 4"));
        assert!(text.contains("\"theme\": \"light\""));
    }

    #[test]
    fn version_three_config_migrates_with_general_defaults() {
        let legacy = serde_json::json!({
            "schema_version": 3,
            "ui": { "theme": "dark", "accent": null, "favorites": [] },
            "features": {},
            "profiles": {},
            "active_profile": null
        });
        let config = from_value(legacy).expect("version 3 should migrate");
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(config.general, GeneralConfig::default());
    }

    #[test]
    fn general_preferences_round_trip() {
        let mut config = AppConfig::default();
        config.general.start_with_windows = true;
        config.general.close_to_tray = true;
        config.general.check_updates_on_startup = true;

        let text = to_json_string(&config).expect("serialize general config");
        let restored =
            from_value(serde_json::from_str(&text).expect("parse json")).expect("restore");
        assert_eq!(restored, config);
    }

    #[test]
    fn profiles_round_trip_and_validate() {
        let mut config = AppConfig::default();
        config.profiles.insert(
            "Focus".into(),
            ProfileConfig {
                features: BTreeMap::from([(
                    "taskbar.appearance".into(),
                    StoredFeatureConfig::new(true, serde_json::json!({ "opacity": 0.8 })),
                )]),
            },
        );
        config.active_profile = Some("Focus".into());

        let text = to_json_string(&config).expect("serialize profile config");
        let restored = from_value(serde_json::from_str(&text).expect("parse json"))
            .expect("restore profile config");
        assert_eq!(restored, config);
    }

    #[test]
    fn invalid_profiles_are_rejected() {
        let mut config = AppConfig::default();
        config
            .profiles
            .insert("Bad/Name".into(), ProfileConfig::default());
        assert!(matches!(validate(&config), Err(ConfigError::Validation(_))));

        let config = AppConfig {
            active_profile: Some("Missing".into()),
            ..AppConfig::default()
        };
        assert!(matches!(validate(&config), Err(ConfigError::Validation(_))));

        let mut config = AppConfig::default();
        config.profiles.insert(
            "Good".into(),
            ProfileConfig {
                features: BTreeMap::from([("Good ID!".into(), StoredFeatureConfig::default())]),
            },
        );
        assert!(matches!(validate(&config), Err(ConfigError::Validation(_))));
    }

    #[test]
    fn missing_ui_section_uses_defaults_in_current_schema() {
        let value = serde_json::json!({
            "schema_version": CURRENT_SCHEMA_VERSION,
            "features": {}
        });
        let config = from_value(value).expect("current config without ui should load");
        assert_eq!(config.ui, UiConfig::default());
    }

    #[test]
    fn invalid_favorite_id_is_rejected() {
        let mut config = AppConfig::default();
        config.ui.favorites.insert("Not A Valid ID!".into());
        assert!(matches!(validate(&config), Err(ConfigError::Validation(_))));
    }

    #[test]
    fn future_schema_version_is_rejected() {
        let future = serde_json::json!({ "schema_version": CURRENT_SCHEMA_VERSION + 1 });
        let error = from_value(future).expect_err("future versions must not load");
        assert!(matches!(error, ConfigError::UnsupportedVersion { .. }));
    }

    #[test]
    fn missing_schema_version_is_rejected() {
        let missing = serde_json::json!({ "features": {} });
        assert!(matches!(
            from_value(missing),
            Err(ConfigError::Validation(_))
        ));
    }

    #[test]
    fn non_object_settings_are_rejected() {
        let config = AppConfig {
            features: BTreeMap::from([(
                "taskbar.appearance".to_string(),
                StoredFeatureConfig::new(true, serde_json::json!("nope")),
            )]),
            ..AppConfig::default()
        };
        assert!(matches!(validate(&config), Err(ConfigError::Validation(_))));
    }

    #[test]
    fn corrupted_feature_id_is_rejected() {
        let config = AppConfig {
            features: BTreeMap::from([("Bad ID!".to_string(), StoredFeatureConfig::default())]),
            ..AppConfig::default()
        };
        assert!(matches!(validate(&config), Err(ConfigError::Validation(_))));
    }
}
