//! Built-in native feature backends wired into the catalog.
//!
//! Only features with a real, reversible backend are registered here. The taskbar
//! appearance group is Experimental: it acts on native taskbar windows from outside Explorer
//! and may need adjustments on future shell builds. The taskbar behavior group uses documented
//! per-user appbar and registry mechanisms and is also Experimental because Explorer may only
//! apply some values after a refresh. The Start menu and File Explorer settings group uses
//! per-user registry values with capture and restore, and is Experimental because the shell
//! applies some changes asynchronously. Every other catalog entry stays a placeholder with its
//! unsupported reason.

use serde_json::Value;

use super::lifecycle::{Availability, FeatureHost, FeaturePreset, FeatureRuntime, RuntimeFailure};
use super::registry::FeatureRegistry;
use crate::platform::CompatibilityReport;
use crate::platform::shell_settings::{
    ContextMenuThemeSettings, ExplorerSpacingSettings, ShellSettingsEngine, ShellSettingsError,
    StartTransparencySettings, context_menu_theme_presets, explorer_spacing_presets,
    start_transparency_presets,
};
use crate::platform::taskbar::{
    BackgroundStyle, DynamicStyle, FloatingStyle, MonitorOverrides, TaskbarEngine, TaskbarError,
    background_presets, default_monitor_overrides, dynamic_presets, floating_presets,
    monitor_presets,
};
use crate::platform::taskbar_behavior::{
    AlignmentSettings, AutoHideSettings, BehaviorError, SizeSettings, TaskbarBehaviorEngine,
    alignment_presets, auto_hide_presets, size_presets,
};

/// Build the registry used by the application with all real backends attached.
///
/// On environments that do not satisfy the Windows 11 x64 compatibility gate the backends
/// stay attached for inspection but are advertised as unavailable with the compatibility
/// reason, so they can never be enabled.
pub fn build_registry(compatibility: &CompatibilityReport) -> FeatureRegistry {
    let mut registry = FeatureRegistry::with_catalog();
    let availability = if compatibility.is_supported() {
        Availability::Experimental
    } else {
        Availability::Unsupported(format!(
            "Taskbar appearance requires Windows 11 24H2 or newer on x64: {}",
            compatibility.tier.detail()
        ))
    };
    let behavior_availability = if compatibility.is_supported() {
        Availability::Experimental
    } else {
        Availability::Unsupported(format!(
            "Taskbar behavior requires Windows 11 24H2 or newer on x64: {}",
            compatibility.tier.detail()
        ))
    };
    let shell_availability = if compatibility.is_supported() {
        Availability::Experimental
    } else {
        Availability::Unsupported(format!(
            "Start menu and File Explorer settings require Windows 11 24H2 or newer on x64: {}",
            compatibility.tier.detail()
        ))
    };

    let runtimes: [(&str, Availability, Box<dyn FeatureRuntime>); 10] = [
        (
            "taskbar.appearance",
            availability.clone(),
            Box::new(TaskbarBackgroundRuntime),
        ),
        (
            "taskbar.floating",
            availability.clone(),
            Box::new(TaskbarFloatingRuntime),
        ),
        (
            "taskbar.per_monitor",
            availability.clone(),
            Box::new(TaskbarMonitorRuntime),
        ),
        (
            "taskbar.dynamic",
            availability,
            Box::new(TaskbarDynamicRuntime),
        ),
        (
            "taskbar.auto_hide",
            behavior_availability.clone(),
            Box::new(TaskbarAutoHideRuntime),
        ),
        (
            "taskbar.size",
            behavior_availability.clone(),
            Box::new(TaskbarSizeRuntime),
        ),
        (
            "taskbar.alignment",
            behavior_availability,
            Box::new(TaskbarAlignmentRuntime),
        ),
        (
            "start.transparency",
            shell_availability.clone(),
            Box::new(StartTransparencyRuntime),
        ),
        (
            "explorer.context_menu_style",
            shell_availability.clone(),
            Box::new(ExplorerContextMenuThemeRuntime),
        ),
        (
            "explorer.spacing",
            shell_availability,
            Box::new(ExplorerSpacingRuntime),
        ),
    ];

    for (id, availability, runtime) in runtimes {
        let metadata = registry
            .get(id)
            .expect("implemented features are present in the catalog")
            .metadata()
            .clone()
            .with_availability(availability);
        registry
            .register(metadata, runtime)
            .expect("implemented feature IDs are unique");
    }

    registry
}

fn run_taskbar_operation(
    host: &mut FeatureHost<'_>,
    operation: impl FnOnce(&mut TaskbarEngine) -> Result<(), TaskbarError>,
) -> Result<(), RuntimeFailure> {
    if !host.modifications_allowed() {
        return Err(RuntimeFailure::new(format!(
            "this Windows environment is not supported: {}",
            host.compatibility().tier.detail()
        )));
    }
    let engine = host
        .taskbar_mut()
        .ok_or_else(|| RuntimeFailure::new("the taskbar engine is not attached to this host"))?;
    operation(engine).map_err(|error| RuntimeFailure::new(error.to_string()))
}

fn run_behavior_operation(
    host: &mut FeatureHost<'_>,
    operation: impl FnOnce(&mut TaskbarBehaviorEngine) -> Result<(), BehaviorError>,
) -> Result<(), RuntimeFailure> {
    if !host.modifications_allowed() {
        return Err(RuntimeFailure::new(format!(
            "this Windows environment is not supported: {}",
            host.compatibility().tier.detail()
        )));
    }
    let engine = host.behavior_mut().ok_or_else(|| {
        RuntimeFailure::new("the taskbar behavior engine is not attached to this host")
    })?;
    operation(engine).map_err(|error| RuntimeFailure::new(error.to_string()))
}

fn run_shell_operation(
    host: &mut FeatureHost<'_>,
    operation: impl FnOnce(&mut ShellSettingsEngine) -> Result<(), ShellSettingsError>,
) -> Result<(), RuntimeFailure> {
    if !host.modifications_allowed() {
        return Err(RuntimeFailure::new(format!(
            "this Windows environment is not supported: {}",
            host.compatibility().tier.detail()
        )));
    }
    let engine = host.shell_settings_mut().ok_or_else(|| {
        RuntimeFailure::new("the shell settings engine is not attached to this host")
    })?;
    operation(engine).map_err(|error| RuntimeFailure::new(error.to_string()))
}

struct TaskbarBackgroundRuntime;

impl FeatureRuntime for TaskbarBackgroundRuntime {
    fn default_settings(&self) -> Value {
        BackgroundStyle::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(BackgroundStyle::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        background_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let style = BackgroundStyle::from_value(settings).map_err(RuntimeFailure::new)?;
        run_taskbar_operation(host, |engine| engine.set_background(Some(style)))
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_taskbar_operation(host, |engine| engine.set_background(None))
    }
}

struct TaskbarFloatingRuntime;

impl FeatureRuntime for TaskbarFloatingRuntime {
    fn default_settings(&self) -> Value {
        FloatingStyle::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(FloatingStyle::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        floating_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let style = FloatingStyle::from_value(settings).map_err(RuntimeFailure::new)?;
        run_taskbar_operation(host, |engine| engine.set_floating(Some(style)))
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_taskbar_operation(host, |engine| engine.set_floating(None))
    }
}

struct TaskbarMonitorRuntime;

impl FeatureRuntime for TaskbarMonitorRuntime {
    fn default_settings(&self) -> Value {
        default_monitor_overrides().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(MonitorOverrides::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        monitor_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let overrides = MonitorOverrides::from_value(settings).map_err(RuntimeFailure::new)?;
        run_taskbar_operation(host, |engine| engine.set_overrides(Some(overrides)))
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_taskbar_operation(host, |engine| engine.set_overrides(None))
    }
}

struct TaskbarDynamicRuntime;

impl FeatureRuntime for TaskbarDynamicRuntime {
    fn default_settings(&self) -> Value {
        DynamicStyle::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(DynamicStyle::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        dynamic_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let style = DynamicStyle::from_value(settings).map_err(RuntimeFailure::new)?;
        run_taskbar_operation(host, |engine| engine.set_dynamic(Some(style)))
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_taskbar_operation(host, |engine| engine.set_dynamic(None))
    }
}

struct TaskbarAutoHideRuntime;

impl FeatureRuntime for TaskbarAutoHideRuntime {
    fn default_settings(&self) -> Value {
        AutoHideSettings::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(AutoHideSettings::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        auto_hide_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let settings = AutoHideSettings::from_value(settings).map_err(RuntimeFailure::new)?;
        run_behavior_operation(host, |engine| {
            engine.set_auto_hide(Some(settings.auto_hide))
        })
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_behavior_operation(host, |engine| engine.set_auto_hide(None))
    }
}

struct TaskbarSizeRuntime;

impl FeatureRuntime for TaskbarSizeRuntime {
    fn default_settings(&self) -> Value {
        SizeSettings::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(SizeSettings::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        size_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let settings = SizeSettings::from_value(settings).map_err(RuntimeFailure::new)?;
        run_behavior_operation(host, |engine| engine.set_size(Some(settings.size)))
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_behavior_operation(host, |engine| engine.set_size(None))
    }
}

struct TaskbarAlignmentRuntime;

impl FeatureRuntime for TaskbarAlignmentRuntime {
    fn default_settings(&self) -> Value {
        AlignmentSettings::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(AlignmentSettings::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        alignment_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let settings = AlignmentSettings::from_value(settings).map_err(RuntimeFailure::new)?;
        run_behavior_operation(host, |engine| {
            engine.set_alignment(Some(settings.alignment))
        })
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_behavior_operation(host, |engine| engine.set_alignment(None))
    }
}

struct StartTransparencyRuntime;

impl FeatureRuntime for StartTransparencyRuntime {
    fn default_settings(&self) -> Value {
        StartTransparencySettings::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(StartTransparencySettings::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        start_transparency_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let settings =
            StartTransparencySettings::from_value(settings).map_err(RuntimeFailure::new)?;
        run_shell_operation(host, |engine| {
            engine.set_transparency(Some(settings.transparency))
        })
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_shell_operation(host, |engine| engine.set_transparency(None))
    }
}

struct ExplorerContextMenuThemeRuntime;

impl FeatureRuntime for ExplorerContextMenuThemeRuntime {
    fn default_settings(&self) -> Value {
        ContextMenuThemeSettings::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(ContextMenuThemeSettings::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        context_menu_theme_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let settings =
            ContextMenuThemeSettings::from_value(settings).map_err(RuntimeFailure::new)?;
        run_shell_operation(host, |engine| engine.set_app_theme(Some(settings.theme)))
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_shell_operation(host, |engine| engine.set_app_theme(None))
    }
}

struct ExplorerSpacingRuntime;

impl FeatureRuntime for ExplorerSpacingRuntime {
    fn default_settings(&self) -> Value {
        ExplorerSpacingSettings::default().to_value()
    }

    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(ExplorerSpacingSettings::from_value(settings)?.to_value())
    }

    fn presets(&self) -> Vec<FeaturePreset> {
        explorer_spacing_presets()
    }

    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        let settings =
            ExplorerSpacingSettings::from_value(settings).map_err(RuntimeFailure::new)?;
        run_shell_operation(host, |engine| engine.set_density(Some(settings.density)))
    }

    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        run_shell_operation(host, |engine| engine.set_density(None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::FeatureError;
    use crate::platform::{WindowsVersion, classify};
    use crate::runtime::AppPaths;
    use serde_json::json;
    use std::path::Path;

    /// Catalog IDs that have a taskbar backend in this build.
    const TASKBAR_FEATURE_IDS: [&str; 7] = [
        "taskbar.appearance",
        "taskbar.floating",
        "taskbar.per_monitor",
        "taskbar.dynamic",
        "taskbar.auto_hide",
        "taskbar.size",
        "taskbar.alignment",
    ];

    /// Catalog IDs that have a Start menu or File Explorer backend in this build.
    const SHELL_FEATURE_IDS: [&str; 3] = [
        "start.transparency",
        "explorer.context_menu_style",
        "explorer.spacing",
    ];

    fn compatibility(build: u32) -> CompatibilityReport {
        let version = WindowsVersion {
            major: 10,
            minor: 0,
            build,
            revision: Some(1),
            display_version: Some("test".into()),
        };
        classify(Some(&version), true, "x86_64")
    }

    fn test_paths() -> AppPaths {
        AppPaths::from_bases(
            Path::new("C:/tmp/omnimizo-test/roaming"),
            Path::new("C:/tmp/omnimizo-test/local"),
        )
    }

    #[test]
    fn built_registry_exposes_experimental_taskbar_backends() {
        let registry = build_registry(&compatibility(26_100));
        assert_eq!(registry.operational_count(), 10);
        for id in TASKBAR_FEATURE_IDS.into_iter().chain(SHELL_FEATURE_IDS) {
            let entry = registry.get(id).expect("backed feature");
            assert_eq!(entry.availability(), &Availability::Experimental);
            assert!(entry.has_runtime());
            assert!(entry.is_operational());
            assert!(!entry.presets().is_empty(), "{id} should offer presets");
            assert!(entry.default_settings().is_object());
        }
        for id in [
            "taskbar.scroll_volume",
            "start.button_color",
            "explorer.extension_warning",
        ] {
            let unsupported = registry.get(id).expect("catalog feature");
            assert!(!unsupported.is_operational(), "{id} must stay unavailable");
            assert!(!unsupported.availability().is_available(), "{id}");
        }
    }

    #[test]
    fn unsupported_windows_reports_reason_and_blocks_enable() {
        let report = compatibility(22_631);
        let mut registry = build_registry(&report);
        let paths = test_paths();
        let mut host = FeatureHost::new(&report, &paths);

        for id in TASKBAR_FEATURE_IDS.into_iter().chain(SHELL_FEATURE_IDS) {
            let entry = registry.get(id).expect("backed feature");
            assert!(!entry.availability().is_available(), "{id}");
            assert!(entry.availability().reason().is_some(), "{id}");
            assert!(!entry.is_operational(), "{id}");
            let error = registry
                .set_enabled(id, true, &mut host)
                .expect_err("unsupported environment must block enabling");
            assert!(matches!(error, FeatureError::Unavailable { .. }));
        }
    }

    #[test]
    fn runtime_settings_validate_and_reject_invalid_values() {
        let background = TaskbarBackgroundRuntime;
        assert!(background.validate_settings(&json!({})).is_ok());
        assert!(
            background
                .validate_settings(&json!({ "opacity": 3.0 }))
                .is_err()
        );
        let normalized = background
            .validate_settings(&json!({ "opacity": 0.12345 }))
            .expect("normalized settings");
        assert_eq!(normalized["opacity"], json!(0.123));
        assert_eq!(background.presets().len(), 4);

        let floating = TaskbarFloatingRuntime;
        assert!(
            floating
                .validate_settings(&json!({ "margin": 60 }))
                .is_err()
        );
        assert!(
            floating
                .validate_settings(&json!({ "margin": 8, "corner_radius": 20 }))
                .is_ok()
        );
        assert!(!floating.presets().is_empty());

        let monitor = TaskbarMonitorRuntime;
        assert!(monitor.validate_settings(&json!({})).is_err());
        assert!(
            monitor
                .validate_settings(&json!({
                    "secondary": { "mode": "clear", "opacity": 0.0 }
                }))
                .is_ok()
        );
        assert!(!monitor.presets().is_empty());

        let dynamic = TaskbarDynamicRuntime;
        assert!(
            dynamic
                .validate_settings(&json!({ "maximized": null, "start_open": null }))
                .is_err()
        );
        assert!(
            dynamic
                .validate_settings(&json!({
                    "maximized": { "mode": "solid", "opacity": 0.9 }
                }))
                .is_ok()
        );
        assert!(!dynamic.presets().is_empty());

        let auto_hide = TaskbarAutoHideRuntime;
        assert!(
            auto_hide
                .validate_settings(&json!({ "auto_hide": "sometimes" }))
                .is_err()
        );
        assert_eq!(
            auto_hide
                .validate_settings(&json!({}))
                .expect("auto-hide defaults"),
            json!({ "auto_hide": true })
        );
        assert_eq!(auto_hide.presets().len(), 2);

        let size = TaskbarSizeRuntime;
        assert!(size.validate_settings(&json!({ "size": "huge" })).is_err());
        assert_eq!(
            size.validate_settings(&json!({ "size": "large" }))
                .expect("valid size"),
            json!({ "size": "large" })
        );
        assert_eq!(size.presets().len(), 3);

        let alignment = TaskbarAlignmentRuntime;
        assert!(
            alignment
                .validate_settings(&json!({ "alignment": "right" }))
                .is_err()
        );
        assert_eq!(
            alignment
                .validate_settings(&json!({ "alignment": "left" }))
                .expect("valid alignment"),
            json!({ "alignment": "left" })
        );
        assert_eq!(alignment.presets().len(), 2);

        let transparency = StartTransparencyRuntime;
        assert!(
            transparency
                .validate_settings(&json!({ "transparency": "yes" }))
                .is_err()
        );
        assert_eq!(
            transparency
                .validate_settings(&json!({}))
                .expect("transparency defaults"),
            json!({ "transparency": true })
        );
        assert_eq!(transparency.presets().len(), 2);

        let context_theme = ExplorerContextMenuThemeRuntime;
        assert!(
            context_theme
                .validate_settings(&json!({ "theme": "blue" }))
                .is_err()
        );
        assert_eq!(
            context_theme
                .validate_settings(&json!({ "theme": "light" }))
                .expect("valid theme"),
            json!({ "theme": "light" })
        );
        assert_eq!(context_theme.presets().len(), 2);

        let spacing = ExplorerSpacingRuntime;
        assert!(
            spacing
                .validate_settings(&json!({ "density": "tiny" }))
                .is_err()
        );
        assert_eq!(
            spacing
                .validate_settings(&json!({ "density": "compact" }))
                .expect("valid density"),
            json!({ "density": "compact" })
        );
        assert_eq!(spacing.presets().len(), 2);
    }

    #[test]
    fn behavior_operations_fail_without_a_behavior_engine_and_do_not_enable() {
        let report = compatibility(26_100);
        let mut registry = build_registry(&report);
        let paths = test_paths();
        let mut host = FeatureHost::new(&report, &paths);

        for id in ["taskbar.auto_hide", "taskbar.size", "taskbar.alignment"] {
            let error = registry
                .set_enabled(id, true, &mut host)
                .expect_err("a host without the behavior engine cannot apply changes");
            assert!(
                matches!(error, FeatureError::Operation { .. }),
                "{id}: {error}"
            );
            assert!(
                error.to_string().contains("behavior engine"),
                "{id}: {error}"
            );
            let entry = registry.get(id).expect("entry");
            assert!(!entry.state().is_enabled());
            assert!(!entry.state().desired_enabled());
        }
    }

    #[test]
    fn shell_operations_fail_without_a_shell_engine_and_do_not_enable() {
        let report = compatibility(26_100);
        let mut registry = build_registry(&report);
        let paths = test_paths();
        let mut host = FeatureHost::new(&report, &paths);

        for id in SHELL_FEATURE_IDS {
            let error = registry
                .set_enabled(id, true, &mut host)
                .expect_err("a host without the shell settings engine cannot apply changes");
            assert!(
                matches!(error, FeatureError::Operation { .. }),
                "{id}: {error}"
            );
            assert!(
                error.to_string().contains("shell settings engine"),
                "{id}: {error}"
            );
            let entry = registry.get(id).expect("entry");
            assert!(!entry.state().is_enabled());
            assert!(!entry.state().desired_enabled());
        }
    }

    #[test]
    fn shell_operations_fail_on_unsupported_environments() {
        let unsupported = compatibility(22_631);
        let paths = test_paths();
        let mut runtime = StartTransparencyRuntime;
        let settings = runtime.default_settings();
        let mut host = FeatureHost::new(&unsupported, &paths);
        let error = runtime
            .enable(&settings, &mut host)
            .expect_err("unsupported environment must fail before touching the registry");
        assert!(error.0.contains("not supported"));
    }

    #[test]
    fn filter_operations_fail_without_a_taskbar_engine_and_do_not_enable() {
        let report = compatibility(26_100);
        let mut registry = build_registry(&report);
        let paths = test_paths();
        let mut host = FeatureHost::new(&report, &paths);

        let error = registry
            .set_enabled("taskbar.appearance", true, &mut host)
            .expect_err("a host without the taskbar engine cannot apply changes");
        assert!(matches!(error, FeatureError::Operation { .. }));
        assert!(error.to_string().contains("taskbar engine"));

        let entry = registry.get("taskbar.appearance").expect("entry");
        assert!(!entry.state().is_enabled());
        assert!(!entry.state().desired_enabled());
    }

    #[test]
    fn disabled_feature_settings_normalize_and_reject_invalid_values() {
        let report = compatibility(26_100);
        let mut registry = build_registry(&report);
        let paths = test_paths();
        let mut host = FeatureHost::new(&report, &paths);

        registry
            .update_settings(
                "taskbar.appearance",
                json!({ "opacity": 0.12345 }),
                &mut host,
            )
            .expect("disabled features validate and store settings without touching Windows");
        assert_eq!(
            registry
                .get("taskbar.appearance")
                .expect("entry")
                .settings()["opacity"],
            json!(0.123)
        );

        let error = registry
            .update_settings("taskbar.floating", json!({ "margin": 100 }), &mut host)
            .expect_err("out-of-range inset must be rejected");
        assert!(matches!(error, FeatureError::InvalidSettings { .. }));
        assert_eq!(
            registry.get("taskbar.floating").expect("entry").settings(),
            registry
                .get("taskbar.floating")
                .expect("entry")
                .default_settings()
        );
    }

    #[test]
    fn enabling_without_engine_or_supported_environment_fails_cleanly() {
        let paths = test_paths();
        let supported = compatibility(26_100);
        let mut runtime = TaskbarFloatingRuntime;
        let settings = runtime.default_settings();

        let mut host = FeatureHost::new(&supported, &paths);
        let error = runtime
            .enable(&settings, &mut host)
            .expect_err("no engine is attached to this host");
        assert!(error.0.contains("taskbar engine"));

        let unsupported = compatibility(22_631);
        let mut host = FeatureHost::new(&unsupported, &paths);
        let error = runtime
            .enable(&settings, &mut host)
            .expect_err("unsupported environment must fail before touching Windows");
        assert!(error.0.contains("not supported"));
    }
}
