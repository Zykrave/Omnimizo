//! Versioned configuration schema and migrations.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::ConfigError;
use crate::features::FeatureId;

/// Schema version written by this build.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Persisted Omnimizo configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    /// Version of the on-disk schema. See [`CURRENT_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Per-feature persisted state, keyed by stable feature ID.
    #[serde(default)]
    pub features: BTreeMap<String, StoredFeatureConfig>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            features: BTreeMap::new(),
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

    for (id, feature) in &config.features {
        FeatureId::new(id).map_err(|error| {
            ConfigError::Validation(format!("invalid feature id '{id}': {error}"))
        })?;
        if !feature.settings.is_object() {
            return Err(ConfigError::Validation(format!(
                "settings for feature '{id}' must be a JSON object"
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

fn migrate_step(mut value: Value, from: u32) -> Result<Value, ConfigError> {
    match from {
        // Version 0 is the pre-versioning layout: it has the same fields but no schema
        // marker. Marking it as version 1 is the complete migration.
        0 => {
            let object = value.as_object_mut().ok_or_else(|| {
                ConfigError::Validation("top-level configuration must be a JSON object".into())
            })?;
            object.insert("schema_version".into(), Value::from(CURRENT_SCHEMA_VERSION));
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
            schema_version: CURRENT_SCHEMA_VERSION,
            features: BTreeMap::from([(
                "taskbar.appearance".to_string(),
                StoredFeatureConfig::new(true, serde_json::json!("nope")),
            )]),
        };
        assert!(matches!(validate(&config), Err(ConfigError::Validation(_))));
    }

    #[test]
    fn corrupted_feature_id_is_rejected() {
        let config = AppConfig {
            schema_version: CURRENT_SCHEMA_VERSION,
            features: BTreeMap::from([("Bad ID!".to_string(), StoredFeatureConfig::default())]),
        };
        assert!(matches!(validate(&config), Err(ConfigError::Validation(_))));
    }
}
