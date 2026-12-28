//! Feature registry and lifecycle orchestration.
//!
//! The registry owns metadata, settings values, runtime backends, and states. It never talks
//! to Windows directly: backends receive a [`FeatureHost`] and are responsible for native
//! operations.

use serde_json::Value;

use super::catalog::planned_features;
use super::lifecycle::{
    Availability, FeatureError, FeatureHost, FeatureMetadata, FeaturePreset, FeatureRuntime,
    FeatureState,
};
use crate::config::{AppConfig, StoredFeatureConfig};

/// A non-fatal problem found while applying persisted configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureIssue {
    /// Feature involved.
    pub feature_id: String,
    /// What happened.
    pub message: String,
}

/// One feature known to the registry.
pub struct FeatureEntry {
    metadata: FeatureMetadata,
    runtime: Option<Box<dyn FeatureRuntime>>,
    state: FeatureState,
    settings: Value,
    default_settings: Value,
    presets: Vec<FeaturePreset>,
}

impl FeatureEntry {
    fn placeholder(metadata: FeatureMetadata) -> Self {
        let default_settings = Value::Object(serde_json::Map::new());
        Self {
            metadata,
            runtime: None,
            state: FeatureState::Disabled,
            settings: default_settings.clone(),
            default_settings,
            presets: Vec::new(),
        }
    }

    fn with_runtime(metadata: FeatureMetadata, runtime: Box<dyn FeatureRuntime>) -> Self {
        let default_settings = runtime.default_settings();
        let presets = runtime.presets();
        Self {
            metadata,
            runtime: Some(runtime),
            state: FeatureState::Disabled,
            settings: default_settings.clone(),
            default_settings,
            presets,
        }
    }

    /// Static metadata.
    pub fn metadata(&self) -> &FeatureMetadata {
        &self.metadata
    }

    /// Current lifecycle state.
    pub fn state(&self) -> &FeatureState {
        &self.state
    }

    /// Canonical current settings.
    pub fn settings(&self) -> &Value {
        &self.settings
    }

    /// Default settings supplied by the backend (empty object for placeholders).
    pub fn default_settings(&self) -> &Value {
        &self.default_settings
    }

    /// Presets advertised by the backend (empty for placeholders).
    pub fn presets(&self) -> &[FeaturePreset] {
        &self.presets
    }

    /// Declared availability.
    pub fn availability(&self) -> &Availability {
        &self.metadata.availability
    }

    /// Whether a backend implementation is attached.
    pub fn has_runtime(&self) -> bool {
        self.runtime.is_some()
    }

    /// Whether the feature can be enabled right now.
    pub fn is_operational(&self) -> bool {
        self.metadata.availability.is_available() && self.runtime.is_some()
    }
}

/// All registered features, in catalog/registration order.
#[derive(Default)]
pub struct FeatureRegistry {
    entries: Vec<FeatureEntry>,
}

impl FeatureRegistry {
    /// Empty registry, mostly useful for tests and incremental registration.
    pub fn empty() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Registry pre-populated with every planned catalog feature marked unavailable.
    pub fn with_catalog() -> Self {
        Self {
            entries: planned_features()
                .into_iter()
                .map(FeatureEntry::placeholder)
                .collect(),
        }
    }

    /// Number of registered features.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no features are registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterate over entries in registration order.
    pub fn iter(&self) -> impl Iterator<Item = &FeatureEntry> {
        self.entries.iter()
    }

    /// Look up an entry by ID.
    pub fn get(&self, id: &str) -> Option<&FeatureEntry> {
        self.entries
            .iter()
            .find(|entry| entry.metadata.id.as_str() == id)
    }

    /// Count of features currently enabled.
    pub fn enabled_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.state.is_enabled())
            .count()
    }

    /// Count of features that have an operational backend.
    pub fn operational_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.is_operational())
            .count()
    }

    /// Count of features declared unsupported.
    pub fn unavailable_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| !entry.metadata.availability.is_available())
            .count()
    }

    /// Attach a backend implementation.
    ///
    /// A placeholder catalog entry with the same ID is upgraded in place. Registering a
    /// second runtime for an ID that already has one is rejected.
    pub fn register(
        &mut self,
        metadata: FeatureMetadata,
        runtime: Box<dyn FeatureRuntime>,
    ) -> Result<(), FeatureError> {
        let id = metadata.id.as_str().to_owned();
        if let Ok(index) = self.index_of(&id) {
            if self.entries[index].runtime.is_some() {
                return Err(FeatureError::DuplicateId(id));
            }
            self.entries[index] = FeatureEntry::with_runtime(metadata, runtime);
        } else {
            self.entries
                .push(FeatureEntry::with_runtime(metadata, runtime));
        }
        Ok(())
    }

    /// Stable IDs of features whose persisted desired state is enabled.
    pub fn active_feature_ids(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| entry.state.desired_enabled())
            .map(|entry| entry.metadata.id.as_str().to_owned())
            .collect()
    }

    /// Attempt to turn a feature on or off.
    ///
    /// Failed enables attempt backend cleanup and never enter the Enabled state. Failed
    /// disables attempt the backend's `restore`; if that also fails the state becomes Error
    /// with the desired state kept as enabled so recovery can retry.
    pub fn set_enabled(
        &mut self,
        id: &str,
        enabled: bool,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), FeatureError> {
        let index = self.index_of(id)?;
        if host.is_safe_mode() {
            return Err(FeatureError::Operation {
                id: id.to_owned(),
                message: "feature changes are disabled while safe mode is active".into(),
            });
        }
        let entry = &mut self.entries[index];

        if enabled {
            if entry.state.is_enabled() {
                return Ok(());
            }

            if let Availability::Unsupported(reason) = &entry.metadata.availability {
                return Err(FeatureError::Unavailable {
                    id: id.to_owned(),
                    reason: reason.clone(),
                });
            }

            let Some(runtime) = entry.runtime.as_mut() else {
                return Err(FeatureError::NoRuntime(id.to_owned()));
            };
            let settings = entry.settings.clone();
            match runtime.enable(&settings, host) {
                Ok(()) => {
                    entry.state = FeatureState::Enabled;
                    Ok(())
                }
                Err(failure) => {
                    let message = match runtime.restore(host) {
                        Ok(()) => failure.to_string(),
                        Err(cleanup) => {
                            format!("{failure}; cleanup also failed: {cleanup}")
                        }
                    };
                    entry.state = FeatureState::Error {
                        message: message.clone(),
                        desired_enabled: false,
                    };
                    Err(FeatureError::Operation {
                        id: id.to_owned(),
                        message,
                    })
                }
            }
        } else {
            if matches!(entry.state, FeatureState::Disabled) {
                return Ok(());
            }

            let Some(runtime) = entry.runtime.as_mut() else {
                entry.state = FeatureState::Disabled;
                return Err(FeatureError::NoRuntime(id.to_owned()));
            };

            match runtime.disable(host) {
                Ok(()) => {
                    entry.state = FeatureState::Disabled;
                    Ok(())
                }
                Err(disable_failure) => match runtime.restore(host) {
                    Ok(()) => {
                        tracing::warn!(
                            feature = id,
                            error = %disable_failure,
                            "disable failed but cleanup restore succeeded"
                        );
                        entry.state = FeatureState::Disabled;
                        Ok(())
                    }
                    Err(restore_failure) => {
                        let message = format!(
                            "disable failed: {disable_failure}; cleanup restore failed: {restore_failure}"
                        );
                        entry.state = FeatureState::Error {
                            message: message.clone(),
                            desired_enabled: true,
                        };
                        Err(FeatureError::Restoration {
                            id: id.to_owned(),
                            message,
                        })
                    }
                },
            }
        }
    }

    /// Validate and store new settings. If the feature is enabled, apply them immediately;
    /// a failed apply rolls back to the previous settings.
    pub fn update_settings(
        &mut self,
        id: &str,
        new_settings: Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), FeatureError> {
        let index = self.index_of(id)?;
        if host.is_safe_mode() {
            return Err(FeatureError::Operation {
                id: id.to_owned(),
                message: "feature settings are read-only while safe mode is active".into(),
            });
        }

        let normalized = {
            let entry = &self.entries[index];
            let runtime = entry
                .runtime
                .as_ref()
                .ok_or_else(|| FeatureError::NoRuntime(id.to_owned()))?;
            runtime
                .validate_settings(&new_settings)
                .map_err(|message| FeatureError::InvalidSettings {
                    id: id.to_owned(),
                    message,
                })?
        };

        let entry = &mut self.entries[index];
        let previous = entry.settings.clone();

        if entry.state.is_enabled() {
            let runtime = entry
                .runtime
                .as_mut()
                .expect("enabled features always have a runtime");

            if let Err(failure) = runtime.apply(&normalized, host) {
                let (message, rollback_failed) = match runtime.apply(&previous, host) {
                    Ok(()) => (failure.to_string(), false),
                    Err(rollback_failure) => (
                        format!("{failure}; rollback failed: {rollback_failure}"),
                        true,
                    ),
                };
                if rollback_failed {
                    entry.state = FeatureState::Error {
                        message: message.clone(),
                        desired_enabled: true,
                    };
                }
                return Err(FeatureError::Operation {
                    id: id.to_owned(),
                    message,
                });
            }
        }

        entry.settings = normalized;
        Ok(())
    }

    /// Restore a feature's settings to its backend defaults.
    pub fn reset_settings(
        &mut self,
        id: &str,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), FeatureError> {
        let index = self.index_of(id)?;
        let default_settings = self.entries[index].default_settings.clone();
        self.update_settings(id, default_settings, host)
    }

    /// Apply persisted configuration to this registry and sanitize the config to match.
    ///
    /// Unknown feature IDs stay untouched. Unsupported features and features with invalid
    /// settings are disabled and recorded as issues. A feature with invalid settings is not
    /// enabled even if the stored file requested it.
    pub fn apply_config(
        &mut self,
        config: &mut AppConfig,
        host: &mut FeatureHost<'_>,
    ) -> Vec<FeatureIssue> {
        let mut issues = Vec::new();
        let ids: Vec<String> = self
            .entries
            .iter()
            .map(|entry| entry.metadata.id.as_str().to_owned())
            .collect();

        for id in ids {
            let Some(stored) = config.features.get(&id).cloned() else {
                continue;
            };

            let (availability, has_runtime) = {
                let entry = self
                    .entries
                    .iter()
                    .find(|entry| entry.metadata.id.as_str() == id)
                    .expect("ID came from the registry");
                (entry.metadata.availability.clone(), entry.runtime.is_some())
            };

            if !availability.is_available() || !has_runtime {
                if stored.enabled {
                    let reason = match availability {
                        Availability::Unsupported(reason) => reason,
                        Availability::Supported | Availability::Experimental => {
                            "no backend implementation is registered".into()
                        }
                    };
                    issues.push(FeatureIssue {
                        feature_id: id.clone(),
                        message: format!("stored enabled state ignored: {reason}"),
                    });
                }
                continue;
            }

            let settings_ok = match self.update_settings(&id, stored.settings.clone(), host) {
                Ok(()) => true,
                Err(error) => {
                    issues.push(FeatureIssue {
                        feature_id: id.clone(),
                        message: error.to_string(),
                    });
                    if let Err(reset_error) = self.reset_settings(&id, host) {
                        issues.push(FeatureIssue {
                            feature_id: id.clone(),
                            message: format!("could not restore default settings: {reset_error}"),
                        });
                    }
                    false
                }
            };

            if settings_ok
                && stored.enabled
                && let Err(error) = self.set_enabled(&id, true, host)
            {
                issues.push(FeatureIssue {
                    feature_id: id.clone(),
                    message: error.to_string(),
                });
            }
        }

        self.sync_config(config);
        issues
    }

    /// Write current states and settings back into a configuration, preserving unknown IDs.
    pub fn sync_config(&self, config: &mut AppConfig) {
        for entry in &self.entries {
            let id = entry.metadata.id.as_str();
            let existing = config.features.contains_key(id);
            let desired = entry.state.desired_enabled();
            let modified = entry.settings != entry.default_settings;

            if existing || desired || entry.state.is_error() || modified {
                config.features.insert(
                    id.to_owned(),
                    StoredFeatureConfig::new(desired, entry.settings.clone()),
                );
            }
        }
    }

    /// Best-effort cleanup of every enabled or errored feature. Used on shutdown and recovery.
    pub fn restore_all(&mut self, host: &mut FeatureHost<'_>) -> Vec<FeatureError> {
        let mut errors = Vec::new();

        for entry in &mut self.entries {
            if matches!(entry.state, FeatureState::Disabled) {
                continue;
            }

            let id = entry.metadata.id.as_str().to_owned();
            let Some(runtime) = entry.runtime.as_mut() else {
                entry.state = FeatureState::Disabled;
                continue;
            };

            match runtime.restore(host) {
                Ok(()) => entry.state = FeatureState::Disabled,
                Err(failure) => {
                    let message = failure.to_string();
                    entry.state = FeatureState::Error {
                        message: message.clone(),
                        desired_enabled: true,
                    };
                    errors.push(FeatureError::Restoration { id, message });
                }
            }
        }

        errors
    }

    fn index_of(&self, id: &str) -> Result<usize, FeatureError> {
        self.entries
            .iter()
            .position(|entry| entry.metadata.id.as_str() == id)
            .ok_or_else(|| FeatureError::NotFound(id.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::lifecycle::{
        Category, FeatureId, FeatureMetadata, FeatureRuntime, Restoration, RuntimeFailure,
    };
    use crate::platform::{CompatibilityReport, WindowsVersion, classify};
    use crate::runtime::AppPaths;
    use serde_json::json;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Default)]
    struct RuntimeLog {
        enable_calls: u32,
        apply_calls: u32,
        disable_calls: u32,
        restore_calls: u32,
        last_settings: Option<Value>,
    }

    struct Failures {
        enable: bool,
        apply_on: Option<Value>,
        disable: bool,
        restore: bool,
        reject_bad: bool,
    }

    impl Default for Failures {
        fn default() -> Self {
            Self {
                enable: false,
                apply_on: None,
                disable: false,
                restore: false,
                reject_bad: true,
            }
        }
    }

    struct TestRuntime {
        log: Arc<Mutex<RuntimeLog>>,
        failures: Failures,
    }

    impl FeatureRuntime for TestRuntime {
        fn default_settings(&self) -> Value {
            json!({ "level": 1 })
        }

        fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
            if self.failures.reject_bad && settings.get("bad").is_some() {
                return Err("the 'bad' key is not allowed".into());
            }
            Ok(settings.clone())
        }

        fn enable(
            &mut self,
            settings: &Value,
            _host: &mut FeatureHost<'_>,
        ) -> Result<(), RuntimeFailure> {
            self.log.lock().expect("log lock").enable_calls += 1;
            if self.failures.enable {
                return Err(RuntimeFailure::new("enable boom"));
            }
            self.log.lock().expect("log lock").last_settings = Some(settings.clone());
            Ok(())
        }

        fn apply(
            &mut self,
            settings: &Value,
            _host: &mut FeatureHost<'_>,
        ) -> Result<(), RuntimeFailure> {
            self.log.lock().expect("log lock").apply_calls += 1;
            if self.failures.apply_on.as_ref() == Some(settings) {
                return Err(RuntimeFailure::new("apply boom"));
            }
            self.log.lock().expect("log lock").last_settings = Some(settings.clone());
            Ok(())
        }

        fn disable(&mut self, _host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
            self.log.lock().expect("log lock").disable_calls += 1;
            if self.failures.disable {
                return Err(RuntimeFailure::new("disable boom"));
            }
            Ok(())
        }

        fn restore(&mut self, _host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
            self.log.lock().expect("log lock").restore_calls += 1;
            if self.failures.restore {
                return Err(RuntimeFailure::new("restore boom"));
            }
            Ok(())
        }
    }

    fn supported_metadata(id: &str) -> FeatureMetadata {
        FeatureMetadata::planned(
            id,
            "Test feature",
            "Runtime used by registry tests.",
            Category::TaskbarAppearance,
            Restoration::Automatic,
        )
        .with_availability(Availability::Supported)
    }

    fn host_parts() -> (AppPaths, CompatibilityReport) {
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
        let compatibility = classify(Some(&version), true, "x86_64");
        (paths, compatibility)
    }

    fn with_host<R>(operation: impl FnOnce(&mut FeatureHost<'_>) -> R) -> R {
        let (paths, compatibility) = host_parts();
        let mut host = FeatureHost::new(&compatibility, &paths);
        operation(&mut host)
    }

    fn registry_with(id: &str, failures: Failures) -> (FeatureRegistry, Arc<Mutex<RuntimeLog>>) {
        let log = Arc::new(Mutex::new(RuntimeLog::default()));
        let runtime = TestRuntime {
            log: Arc::clone(&log),
            failures,
        };
        let mut registry = FeatureRegistry::empty();
        registry
            .register(supported_metadata(id), Box::new(runtime))
            .expect("register test feature");
        (registry, log)
    }

    #[test]
    fn unsupported_catalog_feature_cannot_be_enabled() {
        let mut registry = FeatureRegistry::with_catalog();
        assert!(registry.get("taskbar.scroll_volume").is_some());

        let result = with_host(|host| registry.set_enabled("taskbar.scroll_volume", true, host));

        assert!(matches!(result, Err(FeatureError::Unavailable { .. })));
        let entry = registry
            .get("taskbar.scroll_volume")
            .expect("catalog entry");
        assert_eq!(entry.state(), &FeatureState::Disabled);
        assert!(!entry.state().is_enabled());
    }

    #[test]
    fn enable_then_disable_transitions_state_and_calls_backend() {
        let (mut registry, log) = registry_with("test.feature", Failures::default());

        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");
        assert_eq!(
            registry.get("test.feature").expect("entry").state(),
            &FeatureState::Enabled
        );
        assert_eq!(log.lock().expect("log").enable_calls, 1);
        assert_eq!(
            log.lock().expect("log").last_settings,
            Some(json!({ "level": 1 }))
        );

        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("idempotent");
        assert_eq!(log.lock().expect("log").enable_calls, 1);

        with_host(|host| registry.set_enabled("test.feature", false, host)).expect("disable");
        assert_eq!(
            registry.get("test.feature").expect("entry").state(),
            &FeatureState::Disabled
        );
        assert_eq!(log.lock().expect("log").disable_calls, 1);
    }

    #[test]
    fn failed_enable_reports_error_and_attempts_cleanup() {
        let failures = Failures {
            enable: true,
            ..Failures::default()
        };
        let (mut registry, log) = registry_with("test.feature", failures);

        let result = with_host(|host| registry.set_enabled("test.feature", true, host));

        assert!(matches!(result, Err(FeatureError::Operation { .. })));
        let entry = registry.get("test.feature").expect("entry");
        assert!(!entry.state().is_enabled());
        assert!(entry.state().is_error());
        assert!(!entry.state().desired_enabled());
        assert_eq!(log.lock().expect("log").restore_calls, 1);
    }

    #[test]
    fn failed_update_rolls_back_to_previous_settings() {
        let failures = Failures {
            apply_on: Some(json!({ "level": 2, "fail": true })),
            ..Failures::default()
        };
        let (mut registry, log) = registry_with("test.feature", failures);
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");

        let result = with_host(|host| {
            registry.update_settings("test.feature", json!({ "level": 2, "fail": true }), host)
        });

        assert!(matches!(result, Err(FeatureError::Operation { .. })));
        let entry = registry.get("test.feature").expect("entry");
        assert_eq!(entry.state(), &FeatureState::Enabled);
        assert_eq!(entry.settings(), &json!({ "level": 1 }));
        assert_eq!(
            log.lock().expect("log").last_settings,
            Some(json!({ "level": 1 }))
        );
    }

    #[test]
    fn failed_disable_becomes_error_with_desired_enabled_true() {
        let failures = Failures {
            disable: true,
            restore: true,
            ..Failures::default()
        };
        let (mut registry, _) = registry_with("test.feature", failures);
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");

        let result = with_host(|host| registry.set_enabled("test.feature", false, host));

        assert!(matches!(result, Err(FeatureError::Restoration { .. })));
        let entry = registry.get("test.feature").expect("entry");
        assert!(entry.state().is_error());
        assert!(!entry.state().is_enabled());
        assert!(entry.state().desired_enabled());
    }

    #[test]
    fn successful_cleanup_after_failed_disable_returns_to_disabled() {
        let failures = Failures {
            disable: true,
            restore: false,
            ..Failures::default()
        };
        let (mut registry, log) = registry_with("test.feature", failures);
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");

        with_host(|host| registry.set_enabled("test.feature", false, host)).expect("disable");

        let entry = registry.get("test.feature").expect("entry");
        assert_eq!(entry.state(), &FeatureState::Disabled);
        assert_eq!(log.lock().expect("log").disable_calls, 1);
        assert_eq!(log.lock().expect("log").restore_calls, 1);
    }

    #[test]
    fn invalid_settings_are_rejected_without_applying() {
        let (mut registry, log) = registry_with("test.feature", Failures::default());
        with_host(|host| registry.update_settings("test.feature", json!({ "level": 3 }), host))
            .expect("update while disabled");
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");
        let applies_before = log.lock().expect("log").apply_calls;

        let result = with_host(|host| {
            registry.update_settings("test.feature", json!({ "bad": true }), host)
        });

        assert!(matches!(result, Err(FeatureError::InvalidSettings { .. })));
        let entry = registry.get("test.feature").expect("entry");
        assert_eq!(entry.settings(), &json!({ "level": 3 }));
        assert_eq!(log.lock().expect("log").apply_calls, applies_before);
    }

    #[test]
    fn reset_settings_restores_backend_defaults() {
        let (mut registry, _) = registry_with("test.feature", Failures::default());
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");
        with_host(|host| registry.update_settings("test.feature", json!({ "level": 4 }), host))
            .expect("update");

        with_host(|host| registry.reset_settings("test.feature", host)).expect("reset");

        assert_eq!(
            registry.get("test.feature").expect("entry").settings(),
            &json!({ "level": 1 })
        );
    }

    #[test]
    fn apply_config_rejects_unsupported_enabled_and_preserves_unknown_ids() {
        let mut registry = FeatureRegistry::with_catalog();
        let mut config = AppConfig::default();
        config.features.insert(
            "taskbar.scroll_volume".into(),
            StoredFeatureConfig::new(true, json!({})),
        );
        config.features.insert(
            "legacy.from_the_future".into(),
            StoredFeatureConfig::new(true, json!({ "keep": "me" })),
        );

        let issues = with_host(|host| registry.apply_config(&mut config, host));

        assert!(
            issues
                .iter()
                .any(|issue| issue.feature_id == "taskbar.scroll_volume")
        );
        let stored = config
            .features
            .get("taskbar.scroll_volume")
            .expect("sanitized entry");
        assert!(!stored.enabled);
        assert_eq!(
            registry
                .get("taskbar.scroll_volume")
                .expect("entry")
                .state(),
            &FeatureState::Disabled
        );

        let unknown = config
            .features
            .get("legacy.from_the_future")
            .expect("unknown entry preserved");
        assert!(unknown.enabled);
        assert_eq!(unknown.settings, json!({ "keep": "me" }));
    }

    #[test]
    fn apply_config_enables_supported_feature_with_stored_settings() {
        let (mut registry, log) = registry_with("test.feature", Failures::default());
        let mut config = AppConfig::default();
        config.features.insert(
            "test.feature".into(),
            StoredFeatureConfig::new(true, json!({ "level": 3 })),
        );

        let issues = with_host(|host| registry.apply_config(&mut config, host));

        assert!(issues.is_empty(), "unexpected issues: {issues:?}");
        assert_eq!(
            registry.get("test.feature").expect("entry").state(),
            &FeatureState::Enabled
        );
        assert_eq!(
            log.lock().expect("log").last_settings,
            Some(json!({ "level": 3 }))
        );
        assert!(config.features["test.feature"].enabled);
    }

    #[test]
    fn apply_config_with_invalid_settings_disables_and_resets_feature() {
        let (mut registry, log) = registry_with("test.feature", Failures::default());
        let mut config = AppConfig::default();
        config.features.insert(
            "test.feature".into(),
            StoredFeatureConfig::new(true, json!({ "bad": true })),
        );

        let issues = with_host(|host| registry.apply_config(&mut config, host));

        assert!(!issues.is_empty());
        let entry = registry.get("test.feature").expect("entry");
        assert_eq!(entry.state(), &FeatureState::Disabled);
        assert_eq!(entry.settings(), &json!({ "level": 1 }));
        assert!(!config.features["test.feature"].enabled);
        assert_eq!(
            config.features["test.feature"].settings,
            json!({ "level": 1 })
        );
        assert_eq!(log.lock().expect("log").enable_calls, 0);
    }

    #[test]
    fn restore_all_cleans_enabled_and_errored_features_once() {
        let failures = Failures {
            disable: true,
            restore: true,
            ..Failures::default()
        };
        let (mut registry, log) = registry_with("test.feature", failures);
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");
        with_host(|host| registry.set_enabled("test.feature", false, host))
            .expect_err("disable should fail");

        let errors = with_host(|host| registry.restore_all(host));

        assert_eq!(errors.len(), 1);
        assert!(
            registry
                .get("test.feature")
                .expect("entry")
                .state()
                .is_error()
        );
        let calls = log.lock().expect("log").restore_calls;

        let errors = with_host(|host| registry.restore_all(host));
        assert_eq!(errors.len(), 1);
        assert_eq!(log.lock().expect("log").restore_calls, calls + 1);
    }

    #[test]
    fn restore_all_returns_enabled_feature_to_disabled() {
        let (mut registry, log) = registry_with("test.feature", Failures::default());
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");

        let errors = with_host(|host| registry.restore_all(host));

        assert!(errors.is_empty());
        assert_eq!(
            registry.get("test.feature").expect("entry").state(),
            &FeatureState::Disabled
        );
        assert_eq!(log.lock().expect("log").restore_calls, 1);
    }

    #[test]
    fn duplicate_runtime_registration_is_rejected() {
        let (mut registry, _) = registry_with("test.feature", Failures::default());
        let second = TestRuntime {
            log: Arc::new(Mutex::new(RuntimeLog::default())),
            failures: Failures::default(),
        };

        let result = registry.register(supported_metadata("test.feature"), Box::new(second));

        assert_eq!(
            result,
            Err(FeatureError::DuplicateId("test.feature".into()))
        );
    }

    #[test]
    fn invalid_feature_ids_are_rejected() {
        assert!(FeatureId::new("taskbar.appearance").is_ok());
        assert!(FeatureId::new("").is_err());
        assert!(FeatureId::new("Taskbar.Appearance").is_err());
        assert!(FeatureId::new("taskbar appearance").is_err());
        assert!(FeatureId::new(".taskbar").is_err());
        assert!(FeatureId::new("taskbar.").is_err());
    }

    #[test]
    fn safe_mode_host_blocks_feature_mutations_but_not_restore() {
        let (mut registry, log) = registry_with("test.feature", Failures::default());
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");

        let (paths, compatibility) = host_parts();
        let mut host = FeatureHost::new(&compatibility, &paths).with_safe_mode(true);
        let toggled = registry.set_enabled("test.feature", false, &mut host);
        assert!(matches!(toggled, Err(FeatureError::Operation { .. })));
        let updated = registry.update_settings("test.feature", json!({ "level": 2 }), &mut host);
        assert!(matches!(updated, Err(FeatureError::Operation { .. })));
        assert!(!host.modifications_allowed());
        assert!(host.modification_block_reason().is_some());

        let errors = registry.restore_all(&mut host);
        assert!(errors.is_empty());
        assert_eq!(
            registry.get("test.feature").expect("entry").state(),
            &FeatureState::Disabled
        );
        assert!(registry.active_feature_ids().is_empty());
        assert_eq!(log.lock().expect("log").restore_calls, 1);
    }

    #[test]
    fn sync_config_persists_desired_state_for_failed_disable() {
        let failures = Failures {
            disable: true,
            restore: true,
            ..Failures::default()
        };
        let (mut registry, _) = registry_with("test.feature", failures);
        with_host(|host| registry.set_enabled("test.feature", true, host)).expect("enable");
        with_host(|host| registry.set_enabled("test.feature", false, host))
            .expect_err("disable should fail");

        let mut config = AppConfig::default();
        registry.sync_config(&mut config);

        assert!(config.features["test.feature"].enabled);
    }
}
