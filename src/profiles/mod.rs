//! Feature-set profiles: save the current feature selection and settings under a name and
//! switch between snapshots later.
//!
//! Applying a profile first restores every currently applied feature, then writes the
//! profile's feature map into the configuration and runs the normal registry
//! [`FeatureRegistry::apply_config`] pipeline. Unsupported features stay disabled with
//! reported issues, failed restores abort the switch before any new feature is enabled, and
//! unknown future feature IDs are preserved.

use std::collections::BTreeMap;

use thiserror::Error;

use crate::config::{AppConfig, ProfileConfig, StoredFeatureConfig, validate_profile_name};
use crate::features::{FeatureHost, FeatureIssue, FeatureRegistry};

/// Failure reported by profile operations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProfileError {
    /// The supplied profile name failed validation.
    #[error("profile name is invalid: {0}")]
    InvalidName(String),
    /// No saved profile has that name.
    #[error("profile '{0}' does not exist")]
    NotFound(String),
    /// Currently applied features could not be restored, so the switch was aborted.
    #[error("could not restore active features before switching profile: {0}")]
    RestoreFailed(String),
}

/// Result of applying a profile successfully.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileApplyOutcome {
    /// Non-fatal issues found while applying the profile's features.
    pub issues: Vec<FeatureIssue>,
}

fn normalized_name(name: &str) -> Result<String, ProfileError> {
    let trimmed = name.trim();
    validate_profile_name(trimmed).map_err(ProfileError::InvalidName)?;
    Ok(trimmed.to_owned())
}

fn snapshot_features(
    config: &AppConfig,
    registry: &FeatureRegistry,
) -> BTreeMap<String, StoredFeatureConfig> {
    let mut features = BTreeMap::new();
    for (id, stored) in &config.features {
        if registry.get(id).is_none() {
            features.insert(id.clone(), stored.clone());
        }
    }
    for entry in registry.iter() {
        features.insert(
            entry.metadata().id.as_str().to_owned(),
            StoredFeatureConfig::new(entry.state().desired_enabled(), entry.settings().clone()),
        );
    }
    features
}

/// Save the current feature states and settings as a profile, replacing any profile with the
/// same name. The saved profile becomes the active profile.
pub fn save_profile(
    config: &mut AppConfig,
    name: &str,
    registry: &FeatureRegistry,
) -> Result<(), ProfileError> {
    let name = normalized_name(name)?;
    let features = snapshot_features(config, registry);
    config
        .profiles
        .insert(name.clone(), ProfileConfig { features });
    config.active_profile = Some(name);
    Ok(())
}

/// Delete a saved profile. If it was the active profile, the active marker is cleared while
/// the currently applied feature states are left untouched.
pub fn delete_profile(config: &mut AppConfig, name: &str) -> Result<(), ProfileError> {
    let name = normalized_name(name)?;
    if config.profiles.remove(&name).is_none() {
        return Err(ProfileError::NotFound(name));
    }
    if config.active_profile.as_deref() == Some(name.as_str()) {
        config.active_profile = None;
    }
    Ok(())
}

/// Restore active features and apply a saved profile to the registry and configuration.
///
/// Known features missing from the profile are reset to disabled with their backend defaults,
/// which keeps profiles forward-compatible when new features are added. Unknown feature IDs
/// already present in the configuration or inside the profile are preserved.
pub fn apply_profile(
    name: &str,
    config: &mut AppConfig,
    registry: &mut FeatureRegistry,
    host: &mut FeatureHost<'_>,
) -> Result<ProfileApplyOutcome, ProfileError> {
    let name = normalized_name(name)?;
    let profile = config
        .profiles
        .get(&name)
        .cloned()
        .ok_or_else(|| ProfileError::NotFound(name.clone()))?;

    let restore_errors = registry.restore_all(host);
    if !restore_errors.is_empty() {
        return Err(ProfileError::RestoreFailed(
            restore_errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }

    let mut features = BTreeMap::new();
    for (id, stored) in &config.features {
        if registry.get(id).is_none() {
            features.insert(id.clone(), stored.clone());
        }
    }
    for entry in registry.iter() {
        let id = entry.metadata().id.as_str();
        let stored =
            profile.features.get(id).cloned().unwrap_or_else(|| {
                StoredFeatureConfig::new(false, entry.default_settings().clone())
            });
        features.insert(id.to_owned(), stored);
    }
    for (id, stored) in &profile.features {
        if registry.get(id).is_none() {
            features.insert(id.clone(), stored.clone());
        }
    }

    config.features = features;
    config.active_profile = Some(name);
    let issues = registry.apply_config(config, host);
    Ok(ProfileApplyOutcome { issues })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{
        Availability, Category, FeatureMetadata, FeatureRuntime, Restoration, RuntimeFailure,
    };
    use crate::platform::{CompatibilityReport, WindowsVersion, classify};
    use crate::runtime::AppPaths;
    use serde_json::{Value, json};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct RuntimeLog {
        enable: Vec<String>,
        restore: Vec<String>,
    }

    struct TestRuntime {
        id: String,
        log: Arc<Mutex<RuntimeLog>>,
        fail_restore: bool,
    }

    impl FeatureRuntime for TestRuntime {
        fn default_settings(&self) -> Value {
            json!({ "level": 1 })
        }

        fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
            if settings.get("level").and_then(Value::as_u64).is_some() {
                Ok(settings.clone())
            } else {
                Err("missing integer 'level'".into())
            }
        }

        fn enable(
            &mut self,
            settings: &Value,
            _host: &mut FeatureHost<'_>,
        ) -> Result<(), RuntimeFailure> {
            self.log
                .lock()
                .expect("log")
                .enable
                .push(format!("{}:{settings}", self.id));
            Ok(())
        }

        fn disable(&mut self, _host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
            Ok(())
        }

        fn restore(&mut self, _host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
            self.log.lock().expect("log").restore.push(self.id.clone());
            if self.fail_restore {
                Err(RuntimeFailure::new(format!(
                    "restore failed for {}",
                    self.id
                )))
            } else {
                Ok(())
            }
        }
    }

    fn metadata(id: &str) -> FeatureMetadata {
        FeatureMetadata::planned(
            id,
            "Test feature",
            "Profile test feature.",
            Category::TaskbarAppearance,
            Restoration::Automatic,
        )
        .with_availability(Availability::Supported)
    }

    fn registry_with(
        ids: &[&str],
        log: &Arc<Mutex<RuntimeLog>>,
        failing_restore: Option<&str>,
    ) -> FeatureRegistry {
        let mut registry = FeatureRegistry::empty();
        for id in ids {
            registry
                .register(
                    metadata(id),
                    Box::new(TestRuntime {
                        id: (*id).to_owned(),
                        log: Arc::clone(log),
                        fail_restore: failing_restore == Some(*id),
                    }),
                )
                .expect("register test feature");
        }
        registry
    }

    fn with_host<R>(operation: impl FnOnce(&mut FeatureHost<'_>) -> R) -> R {
        let paths = AppPaths::from_bases(
            Path::new("C:/tmp/omnimizo-test/roaming"),
            Path::new("C:/tmp/omnimizo-test/local"),
        );
        let version = WindowsVersion {
            major: 10,
            minor: 0,
            build: 26_100,
            revision: Some(1),
            display_version: Some("24H2".into()),
        };
        let compatibility: CompatibilityReport = classify(Some(&version), true, "x86_64");
        let mut host = FeatureHost::new(&compatibility, &paths);
        operation(&mut host)
    }

    #[test]
    fn profile_names_are_trimmed_and_validated() {
        assert_eq!(normalized_name("  Focus  ").expect("trimmed"), "Focus");
        assert!(matches!(
            normalized_name(""),
            Err(ProfileError::InvalidName(_))
        ));
        assert!(matches!(
            normalized_name("bad/name"),
            Err(ProfileError::InvalidName(_))
        ));
        assert!(matches!(
            normalized_name(&"x".repeat(41)),
            Err(ProfileError::InvalidName(_))
        ));
    }

    #[test]
    fn save_profile_captures_features_and_preserves_unknown_ids() {
        let log = Arc::new(Mutex::new(RuntimeLog::default()));
        let mut registry = registry_with(&["test.alpha", "test.beta"], &log, None);
        let mut config = AppConfig::default();
        config.features.insert(
            "future.feature".into(),
            StoredFeatureConfig::new(true, json!({ "x": 1 })),
        );
        with_host(|host| registry.update_settings("test.beta", json!({ "level": 3 }), host))
            .expect("store beta settings");
        with_host(|host| registry.set_enabled("test.alpha", true, host)).expect("enable alpha");

        save_profile(&mut config, "  Work  ", &registry).expect("save profile");

        assert_eq!(config.active_profile.as_deref(), Some("Work"));
        let profile = config.profiles.get("Work").expect("saved profile");
        assert!(profile.features["test.alpha"].enabled);
        assert!(!profile.features["test.beta"].enabled);
        assert_eq!(
            profile.features["test.beta"].settings,
            json!({ "level": 3 })
        );
        assert_eq!(
            profile.features["future.feature"].settings,
            json!({ "x": 1 })
        );

        delete_profile(&mut config, "Work").expect("delete profile");
        assert!(config.profiles.is_empty());
        assert_eq!(config.active_profile, None);
        assert!(matches!(
            delete_profile(&mut config, "Work"),
            Err(ProfileError::NotFound(_))
        ));
    }

    #[test]
    fn apply_profile_restores_current_features_and_enables_profile() {
        let log = Arc::new(Mutex::new(RuntimeLog::default()));
        let mut registry = registry_with(&["test.alpha", "test.beta"], &log, None);
        let mut config = AppConfig::default();
        with_host(|host| registry.set_enabled("test.alpha", true, host)).expect("enable alpha");

        let mut focus = BTreeMap::new();
        focus.insert(
            "test.alpha".into(),
            StoredFeatureConfig::new(false, json!({ "level": 1 })),
        );
        focus.insert(
            "test.beta".into(),
            StoredFeatureConfig::new(true, json!({ "level": 2 })),
        );
        focus.insert(
            "future.feature".into(),
            StoredFeatureConfig::new(true, json!({ "x": 5 })),
        );
        config
            .profiles
            .insert("Focus".into(), ProfileConfig { features: focus });

        let outcome = with_host(|host| apply_profile("Focus", &mut config, &mut registry, host))
            .expect("apply profile");

        assert!(outcome.issues.is_empty());
        assert_eq!(config.active_profile.as_deref(), Some("Focus"));
        assert!(
            !registry
                .get("test.alpha")
                .expect("alpha")
                .state()
                .is_enabled()
        );
        assert!(
            registry
                .get("test.beta")
                .expect("beta")
                .state()
                .is_enabled()
        );
        assert_eq!(
            registry.get("test.beta").expect("beta").settings(),
            &json!({ "level": 2 })
        );
        assert!(config.features.contains_key("future.feature"));
        let log = log.lock().expect("log");
        assert_eq!(log.restore, vec!["test.alpha".to_owned()]);
        assert!(
            log.enable
                .iter()
                .any(|entry| entry == "test.beta:{\"level\":2}")
        );
    }

    #[test]
    fn applying_a_missing_profile_changes_nothing() {
        let log = Arc::new(Mutex::new(RuntimeLog::default()));
        let mut registry = registry_with(&["test.alpha"], &log, None);
        let mut config = AppConfig::default();

        let error = with_host(|host| apply_profile("Nope", &mut config, &mut registry, host))
            .expect_err("missing profile must fail");

        assert!(matches!(error, ProfileError::NotFound(_)));
        assert_eq!(config.active_profile, None);
    }

    #[test]
    fn failed_restore_aborts_the_profile_switch() {
        let log = Arc::new(Mutex::new(RuntimeLog::default()));
        let mut registry = registry_with(&["test.alpha", "test.beta"], &log, Some("test.alpha"));
        let mut config = AppConfig::default();
        with_host(|host| registry.set_enabled("test.alpha", true, host)).expect("enable alpha");
        config.profiles.insert(
            "Focus".into(),
            ProfileConfig {
                features: BTreeMap::from([(
                    "test.beta".into(),
                    StoredFeatureConfig::new(true, json!({ "level": 1 })),
                )]),
            },
        );

        let error = with_host(|host| apply_profile("Focus", &mut config, &mut registry, host))
            .expect_err("restore failure must abort");

        assert!(matches!(error, ProfileError::RestoreFailed(_)));
        assert_eq!(config.active_profile, None);
        assert!(
            !registry
                .get("test.beta")
                .expect("beta")
                .state()
                .is_enabled()
        );
        assert!(
            log.lock()
                .expect("log")
                .enable
                .iter()
                .all(|entry| !entry.starts_with("test.beta:"))
        );
    }
}
