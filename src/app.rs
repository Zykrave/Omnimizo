//! Application orchestration and the Phase 1 status window.

use eframe::egui;

use crate::config::{ConfigStore, LoadStatus};
use crate::error::OmnimizoError;
use crate::features::{Category, FeatureHost, FeatureIssue, FeatureRegistry};
use crate::platform::{self, CompatibilityReport};
use crate::runtime::{self, APPLICATION_INSTANCE_NAME, AppPaths, InstanceError, SingleInstance};

/// Everything prepared before the window opens.
struct Startup {
    paths: AppPaths,
    compatibility: CompatibilityReport,
    registry: FeatureRegistry,
    load_status: LoadStatus,
    warnings: Vec<String>,
    issues: Vec<FeatureIssue>,
}

impl Startup {
    /// Load, recover, migrate, and sanitize configuration, then apply it to a fresh catalog
    /// registry. Any unsupported enabled entry is forced off, reported, and written back so
    /// a config file can never keep an unsupported feature marked enabled.
    fn load(paths: AppPaths, compatibility: CompatibilityReport) -> Self {
        let store = ConfigStore::new(paths.config_file());
        let outcome = store.load();
        let mut warnings = outcome.warnings;
        let mut config = outcome.config;

        let mut registry = FeatureRegistry::with_catalog();
        let issues = {
            let mut host = FeatureHost::new(&compatibility, &paths);
            registry.apply_config(&mut config, &mut host)
        };

        if let Some(message) = outcome.status.message() {
            tracing::info!(status = ?outcome.status, %message, "configuration loaded");
        }
        for warning in &warnings {
            tracing::warn!(%warning, "configuration warning");
        }
        for issue in &issues {
            tracing::warn!(
                feature = %issue.feature_id,
                message = %issue.message,
                "feature configuration issue"
            );
        }

        let should_save = outcome.status != LoadStatus::Loaded || !issues.is_empty();
        if should_save {
            if let Err(error) = store.save(&config) {
                let message = format!("Could not save the repaired configuration: {error}");
                tracing::error!(%error, "failed to save configuration");
                warnings.push(message);
            }
        }

        Self {
            paths,
            compatibility,
            registry,
            load_status: outcome.status,
            warnings,
            issues,
        }
    }
}

/// Root application state.
pub struct OmnimizoApp {
    paths: AppPaths,
    compatibility: CompatibilityReport,
    registry: FeatureRegistry,
    load_status: LoadStatus,
    warnings: Vec<String>,
    issues: Vec<FeatureIssue>,
}

impl OmnimizoApp {
    fn new(cc: &eframe::CreationContext<'_>, startup: Startup) -> Self {
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        Self {
            paths: startup.paths,
            compatibility: startup.compatibility,
            registry: startup.registry,
            load_status: startup.load_status,
            warnings: startup.warnings,
            issues: startup.issues,
        }
    }

    fn show_issues(&self, ui: &mut egui::Ui) {
        if self.warnings.is_empty() && self.issues.is_empty() {
            return;
        }

        ui.add_space(8.0);
        ui.heading("Startup notices");
        let notice_color = egui::Color32::from_rgb(240, 190, 100);
        for warning in &self.warnings {
            ui.colored_label(notice_color, format!("• {warning}"));
        }
        for issue in &self.issues {
            ui.colored_label(
                notice_color,
                format!("• {}: {}", issue.feature_id, issue.message),
            );
        }
    }
}

impl eframe::App for OmnimizoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(8.0);
                ui.heading("Omnimizo");
                ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.label("Native Windows 11 taskbar and shell customization");
                ui.add_space(12.0);
                ui.separator();

                ui.heading("System");
                ui.label(format!(
                    "Environment: {}",
                    self.compatibility.environment_label()
                ));
                ui.horizontal(|ui| {
                    ui.label("Compatibility:");
                    let supported = self.compatibility.is_supported();
                    let color = if supported {
                        egui::Color32::from_rgb(110, 210, 140)
                    } else {
                        egui::Color32::from_rgb(240, 120, 120)
                    };
                    ui.label(
                        egui::RichText::new(self.compatibility.tier.label())
                            .strong()
                            .color(color),
                    );
                });
                ui.label(self.compatibility.tier.detail());

                ui.add_space(12.0);
                ui.separator();
                ui.heading("Configuration");
                ui.label(format!("Config file: {}", self.paths.config_file().display()));
                ui.label(format!("Logs: {}", self.paths.log_dir().display()));
                if let Some(message) = self.load_status.message() {
                    ui.colored_label(egui::Color32::from_rgb(240, 190, 100), message);
                } else {
                    ui.label("Configuration loaded normally.");
                }
                self.show_issues(ui);

                ui.add_space(12.0);
                ui.separator();
                ui.heading("Features");
                let total = self.registry.len();
                let enabled = self.registry.enabled_count();
                let operational = self.registry.operational_count();
                let unavailable = self.registry.unavailable_count();
                ui.label(format!(
                    "{total} features in catalog · {enabled} enabled · {operational} available · {unavailable} unavailable"
                ));
                if operational == 0 {
                    ui.label(
                        "This foundation build includes no shell modification backends. Every catalog feature is listed as unavailable and cannot be enabled.",
                    );
                }

                ui.add_space(12.0);
                ui.separator();
                ui.heading("Planned features");
                for category in Category::ALL {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(category.label()).strong());
                    for entry in self
                        .registry
                        .iter()
                        .filter(|entry| entry.metadata().category == category)
                    {
                        let metadata = entry.metadata();
                        ui.label(format!(
                            "{} — {}",
                            metadata.name, metadata.description
                        ));
                        if let Some(reason) = metadata.availability.reason() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "  {} · {}",
                                    metadata.availability.badge_label(),
                                    reason
                                ))
                                .weak()
                                .small(),
                            );
                        }
                    }
                }
                ui.add_space(16.0);
            });
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Every feature that was enabled or left in an error state must be restored before
        // the process exits. The persisted desired state is intentionally left untouched so
        // enabled features start again on the next launch.
        let mut host = FeatureHost::new(&self.compatibility, &self.paths);
        let errors = self.registry.restore_all(&mut host);
        if errors.is_empty() {
            tracing::info!("all features restored during shutdown");
        } else {
            for error in errors {
                tracing::error!(%error, "feature restoration failed during shutdown");
            }
        }
    }
}

/// Launch the Omnimizo desktop window.
pub fn run() -> Result<(), OmnimizoError> {
    let paths = AppPaths::discover()?;
    let _log_guard = runtime::init_logging(&paths)?;
    runtime::install_panic_hook();

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting Omnimizo");

    let _instance = match SingleInstance::acquire(APPLICATION_INSTANCE_NAME) {
        Ok(guard) => guard,
        Err(InstanceError::AlreadyRunning) => {
            tracing::warn!("another Omnimizo instance is already running");
            return Err(OmnimizoError::AlreadyRunning);
        }
        Err(InstanceError::Os(message)) => return Err(OmnimizoError::App(message)),
    };

    let compatibility = platform::detect_compatibility();
    tracing::info!(
        environment = %compatibility.environment_label(),
        tier = compatibility.tier.label(),
        "environment detected"
    );

    let startup = Startup::load(paths, compatibility);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("Omnimizo")
            .with_inner_size([1080.0, 700.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Omnimizo",
        options,
        Box::new(move |cc| Ok(Box::new(OmnimizoApp::new(cc, startup)))),
    )
    .map_err(OmnimizoError::Window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::StoredFeatureConfig;
    use crate::platform::{WindowsVersion, classify};
    use crate::runtime::AppPaths;
    use serde_json::json;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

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
                "omnimizo-app-test-{label}-{}-{nanos}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp dir");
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

    fn paths_for(dir: &Path) -> AppPaths {
        AppPaths::from_bases(&dir.join("Roaming"), &dir.join("Local"))
    }

    fn supported_compatibility() -> CompatibilityReport {
        let version = WindowsVersion {
            major: 10,
            minor: 0,
            build: 26_100,
            revision: Some(1),
            display_version: Some("24H2".into()),
        };
        classify(Some(&version), true, "x86_64")
    }

    #[test]
    fn first_run_creates_default_configuration() {
        let dir = TempDir::new("first-run");
        let paths = paths_for(dir.path());

        let startup = Startup::load(paths.clone(), supported_compatibility());

        assert_eq!(startup.load_status, LoadStatus::DefaultsCreated);
        assert!(startup.warnings.is_empty());
        assert!(paths.config_file().exists());
        assert!(startup.registry.get("taskbar.appearance").is_some());
        assert_eq!(startup.registry.enabled_count(), 0);
    }

    #[test]
    fn unsupported_enabled_entry_is_sanitized_and_persisted() {
        let dir = TempDir::new("sanitize");
        let paths = paths_for(dir.path());
        fs::create_dir_all(paths.roaming_dir()).expect("create roaming dir");
        fs::write(
            paths.config_file(),
            r#"{"schema_version":1,"features":{"taskbar.appearance":{"enabled":true,"settings":{}}}}"#,
        )
        .expect("write config");

        let startup = Startup::load(paths.clone(), supported_compatibility());

        assert_eq!(startup.registry.enabled_count(), 0);
        assert_eq!(
            startup
                .registry
                .get("taskbar.appearance")
                .expect("entry")
                .state(),
            &crate::features::FeatureState::Disabled
        );
        assert!(
            startup
                .issues
                .iter()
                .any(|issue| issue.feature_id == "taskbar.appearance")
        );

        let saved: crate::config::AppConfig = serde_json::from_str(
            &fs::read_to_string(paths.config_file()).expect("read repaired config"),
        )
        .expect("parse repaired config");
        let stored: &StoredFeatureConfig = saved
            .features
            .get("taskbar.appearance")
            .expect("stored feature");
        assert!(!stored.enabled);
        assert_eq!(stored.settings, json!({}));
    }
}
