//! Application orchestration: startup recovery, feature registry, window, and autosave.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::config::{AppConfig, ConfigStore, LoadStatus, ThemeMode};
use crate::error::OmnimizoError;
use crate::features::{FeatureHost, FeatureIssue, FeatureRegistry};
use crate::platform::helper::HelperManager;
use crate::platform::shell_settings::ShellSettingsEngine;
use crate::platform::taskbar::{POLL_INTERVAL, TaskbarEngine};
use crate::platform::taskbar_behavior::TaskbarBehaviorEngine;
use crate::platform::{self, CompatibilityReport};
use crate::profiles;
use crate::runtime::{self, APPLICATION_INSTANCE_NAME, AppPaths, InstanceError, SingleInstance};
use crate::theme::{self, Palette};
use crate::ui::{Action, NoticeKind, Page, UiState, UiView};

/// Debounce interval between the last interface edit and the automatic save.
const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(600);

/// Everything prepared before the window opens.
struct Startup {
    paths: AppPaths,
    compatibility: CompatibilityReport,
    registry: FeatureRegistry,
    taskbar: TaskbarEngine,
    behavior: TaskbarBehaviorEngine,
    shell_settings: ShellSettingsEngine,
    helper: HelperManager,
    state: UiState,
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

        let mut registry = crate::features::builtin::build_registry(&compatibility);
        let mut taskbar = TaskbarEngine::new();
        let mut behavior = TaskbarBehaviorEngine::new();
        let mut shell_settings = ShellSettingsEngine::new();
        let mut helper = HelperManager::new();
        let issues = {
            let mut host = FeatureHost::new(&compatibility, &paths)
                .with_taskbar(&mut taskbar)
                .with_behavior(&mut behavior)
                .with_shell_settings(&mut shell_settings)
                .with_helper(&mut helper);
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
        if should_save && let Err(error) = store.save(&config) {
            let message = format!("Could not save the repaired configuration: {error}");
            tracing::error!(%error, "failed to save configuration");
            warnings.push(message);
        }

        let default_export_path = paths
            .roaming_dir()
            .join("omnimizo-export.json")
            .display()
            .to_string();
        let state = UiState::new(config, default_export_path);

        Self {
            paths,
            compatibility,
            registry,
            taskbar,
            behavior,
            shell_settings,
            helper,
            state,
            load_status: outcome.status,
            warnings,
            issues,
        }
    }
}

/// Root application state.
pub struct OmnimizoApp {
    paths: AppPaths,
    store: ConfigStore,
    compatibility: CompatibilityReport,
    registry: FeatureRegistry,
    taskbar: TaskbarEngine,
    behavior: TaskbarBehaviorEngine,
    shell_settings: ShellSettingsEngine,
    helper: HelperManager,
    state: UiState,
    load_status: LoadStatus,
    warnings: Vec<String>,
    issues: Vec<FeatureIssue>,
    applied_theme: ThemeMode,
    applied_accent: Option<[u8; 3]>,
}

impl OmnimizoApp {
    fn new(cc: &eframe::CreationContext<'_>, startup: Startup) -> Self {
        theme::apply(&cc.egui_ctx, &startup.state.config.ui);
        let store = ConfigStore::new(startup.paths.config_file());
        let applied_theme = startup.state.config.ui.theme;
        let applied_accent = startup.state.config.ui.accent;

        Self {
            paths: startup.paths,
            store,
            compatibility: startup.compatibility,
            registry: startup.registry,
            taskbar: startup.taskbar,
            behavior: startup.behavior,
            shell_settings: startup.shell_settings,
            helper: startup.helper,
            state: startup.state,
            load_status: startup.load_status,
            warnings: startup.warnings,
            issues: startup.issues,
            applied_theme,
            applied_accent,
        }
    }

    /// Reapply the egui theme when the user changes theme or accent preferences.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        let theme_mode = self.state.config.ui.theme;
        let accent = self.state.config.ui.accent;
        if self.applied_theme != theme_mode || self.applied_accent != accent {
            theme::apply(ctx, &self.state.config.ui);
            self.applied_theme = theme_mode;
            self.applied_accent = accent;
            ctx.request_repaint();
        }
    }

    /// Poll the taskbar engine for Explorer restarts, monitor changes, and dynamic rules.
    fn tick_taskbar(&mut self, ctx: &egui::Context) {
        self.taskbar.poll();
        if self.taskbar.needs_poll() {
            ctx.request_repaint_after(POLL_INTERVAL);
        }
    }

    /// Save pending edits once the debounce interval has elapsed.
    fn tick_autosave(&mut self, ctx: &egui::Context) {
        if !self.state.dirty || self.state.save_error.is_some() {
            return;
        }
        let Some(last_edit) = self.state.last_edit else {
            return;
        };
        let elapsed = last_edit.elapsed();
        if elapsed >= AUTOSAVE_DEBOUNCE {
            self.save_pending();
        } else {
            ctx.request_repaint_after(AUTOSAVE_DEBOUNCE - elapsed);
        }
    }

    /// Write the working configuration if it has unsaved edits.
    fn save_pending(&mut self) {
        if !self.state.dirty {
            return;
        }
        self.state.last_edit = None;
        match self.store.save(&self.state.config) {
            Ok(()) => {
                self.state.dirty = false;
                self.state.save_error = None;
                self.state.saved_at = Some(Instant::now());
                tracing::debug!("configuration saved");
            }
            Err(error) => {
                tracing::error!(%error, "failed to save configuration");
                self.state.save_error = Some(format!("Could not save configuration: {error}"));
            }
        }
    }

    fn handle_action(&mut self, action: Action) {
        match action {
            Action::ToggleFeature { id, enabled } => {
                let result = {
                    let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                        .with_taskbar(&mut self.taskbar)
                        .with_behavior(&mut self.behavior)
                        .with_shell_settings(&mut self.shell_settings)
                        .with_helper(&mut self.helper);
                    self.registry.set_enabled(&id, enabled, &mut host)
                };
                self.registry.sync_config(&mut self.state.config);
                self.state.mark_dirty();
                match result {
                    Ok(()) => {
                        let name = self
                            .registry
                            .get(&id)
                            .map(|entry| entry.metadata().name.clone())
                            .unwrap_or(id.clone());
                        let verb = if enabled { "enabled" } else { "disabled" };
                        self.state
                            .set_notice(NoticeKind::Success, format!("{name} {verb}."));
                    }
                    Err(error) => {
                        self.state.set_notice(NoticeKind::Error, error.to_string());
                    }
                }
            }
            Action::ResetFeatureSettings { id } => {
                let result = {
                    let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                        .with_taskbar(&mut self.taskbar)
                        .with_behavior(&mut self.behavior)
                        .with_shell_settings(&mut self.shell_settings)
                        .with_helper(&mut self.helper);
                    self.registry.reset_settings(&id, &mut host)
                };
                self.registry.sync_config(&mut self.state.config);
                self.state.mark_dirty();
                match result {
                    Ok(()) => self
                        .state
                        .set_notice(NoticeKind::Success, "Feature settings reset to defaults."),
                    Err(error) => self.state.set_notice(NoticeKind::Error, error.to_string()),
                }
            }
            Action::UpdateFeatureSettings { id, settings } => {
                let result = {
                    let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                        .with_taskbar(&mut self.taskbar)
                        .with_behavior(&mut self.behavior)
                        .with_shell_settings(&mut self.shell_settings)
                        .with_helper(&mut self.helper);
                    self.registry.update_settings(&id, settings, &mut host)
                };
                self.registry.sync_config(&mut self.state.config);
                self.state.mark_dirty();
                match result {
                    Ok(()) => self
                        .state
                        .set_notice(NoticeKind::Success, "Feature settings updated."),
                    Err(error) => self.state.set_notice(NoticeKind::Error, error.to_string()),
                }
            }
            Action::SaveProfile { name } => {
                match profiles::save_profile(&mut self.state.config, &name, &self.registry) {
                    Ok(()) => {
                        let saved = name.trim().to_owned();
                        self.state.profile_name.clear();
                        self.state.mark_dirty();
                        self.state
                            .set_notice(NoticeKind::Success, format!("Profile \"{saved}\" saved."));
                    }
                    Err(error) => self.state.set_notice(NoticeKind::Error, error.to_string()),
                }
            }
            Action::ApplyProfile { name } => {
                let result = {
                    let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                        .with_taskbar(&mut self.taskbar)
                        .with_behavior(&mut self.behavior)
                        .with_shell_settings(&mut self.shell_settings)
                        .with_helper(&mut self.helper);
                    profiles::apply_profile(
                        &name,
                        &mut self.state.config,
                        &mut self.registry,
                        &mut host,
                    )
                };
                self.registry.sync_config(&mut self.state.config);
                self.state.mark_dirty();
                match result {
                    Ok(outcome) => {
                        let count = outcome.issues.len();
                        self.warnings = outcome
                            .issues
                            .iter()
                            .map(|issue| format!("{}: {}", issue.feature_id, issue.message))
                            .collect();
                        self.issues = outcome.issues;
                        if count == 0 {
                            self.state.set_notice(
                                NoticeKind::Success,
                                format!("Profile \"{}\" applied.", name.trim()),
                            );
                        } else {
                            self.state.set_notice(
                                NoticeKind::Warning,
                                format!(
                                    "Profile \"{}\" applied with {count} issue(s). See diagnostics for details.",
                                    name.trim()
                                ),
                            );
                        }
                    }
                    Err(error) => self.state.set_notice(NoticeKind::Error, error.to_string()),
                }
            }
            Action::DeleteProfile { name } => {
                match profiles::delete_profile(&mut self.state.config, &name) {
                    Ok(()) => {
                        self.state.mark_dirty();
                        self.state.set_notice(
                            NoticeKind::Success,
                            format!("Profile \"{}\" deleted.", name.trim()),
                        );
                    }
                    Err(error) => self.state.set_notice(NoticeKind::Error, error.to_string()),
                }
            }
            Action::ApplyImported(config) => self.apply_imported(config),
            Action::SaveNow => {
                if self.state.dirty {
                    self.save_pending();
                }
                if let Some(error) = self.state.save_error.clone() {
                    self.state
                        .set_notice(NoticeKind::Error, format!("Still could not save: {error}"));
                } else {
                    self.state
                        .set_notice(NoticeKind::Success, "Configuration saved.");
                }
            }
        }
    }

    /// Restore the currently applied features and then apply an imported configuration.
    fn apply_imported(&mut self, mut config: AppConfig) {
        let (restore_errors, issues) = {
            let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                .with_taskbar(&mut self.taskbar)
                .with_behavior(&mut self.behavior)
                .with_shell_settings(&mut self.shell_settings)
                .with_helper(&mut self.helper);
            let restore_errors = self.registry.restore_all(&mut host);
            let issues = self.registry.apply_config(&mut config, &mut host);
            (restore_errors, issues)
        };
        self.registry.sync_config(&mut config);

        self.state.config = config;
        self.state.page = Page::Dashboard;
        self.state.search.clear();
        self.state.notice = None;
        self.state.mark_dirty();

        let mut warnings: Vec<String> = Vec::new();
        for error in &restore_errors {
            warnings.push(format!(
                "Could not restore a feature before import: {error}"
            ));
        }
        for issue in &issues {
            warnings.push(format!("{}: {}", issue.feature_id, issue.message));
        }
        let total_issues = warnings.len();
        self.warnings = warnings;
        self.issues = issues;
        self.load_status = LoadStatus::Loaded;

        if total_issues == 0 {
            self.state.set_notice(
                NoticeKind::Success,
                "Configuration imported. Appearance and feature settings were updated.",
            );
        } else {
            self.state.set_notice(
                NoticeKind::Warning,
                format!(
                    "Configuration imported with {total_issues} issue(s). See the dashboard and diagnostics for details."
                ),
            );
        }
        self.save_pending();
    }
}

impl eframe::App for OmnimizoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.sync_theme(ui.ctx());
        self.tick_autosave(ui.ctx());
        self.tick_taskbar(ui.ctx());

        let palette_theme = ui.ctx().theme();
        let palette = Palette::new(
            palette_theme,
            theme::accent_rgb(self.state.config.ui.accent),
        );

        let action = {
            let view = UiView {
                registry: &self.registry,
                compatibility: &self.compatibility,
                paths: &self.paths,
                load_status: &self.load_status,
                warnings: &self.warnings,
                issues: &self.issues,
            };
            crate::ui::render(ui, &mut self.state, &view, palette)
        };
        if let Some(action) = action {
            self.handle_action(action);
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Flush unsaved interface or feature state before restoring the system so the desired
        // state survives into the next launch.
        if self.state.dirty {
            self.save_pending();
        }

        // Every feature that was enabled or left in an error state must be restored before
        // the process exits. The persisted desired state is intentionally left untouched so
        // enabled features start again on the next launch.
        let (errors, helper_result) = {
            let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                .with_taskbar(&mut self.taskbar)
                .with_behavior(&mut self.behavior)
                .with_shell_settings(&mut self.shell_settings)
                .with_helper(&mut self.helper);
            let errors = self.registry.restore_all(&mut host);
            let helper_result = host.helper_mut().map(HelperManager::unload);
            (errors, helper_result)
        };
        if errors.is_empty() {
            tracing::info!("all features restored during shutdown");
        } else {
            for error in errors {
                tracing::error!(%error, "feature restoration failed during shutdown");
            }
        }
        if let Some(Err(error)) = helper_result {
            tracing::error!(%error, "helper unload failed during shutdown");
        }

        // Safety net: wipe any leftover accent or window region even if a feature reported a
        // failed restore.
        if let Err(error) = self.taskbar.restore() {
            tracing::error!(%error, "taskbar cleanup failed during shutdown");
        }
        if let Err(error) = self.behavior.restore() {
            tracing::error!(%error, "taskbar behavior cleanup failed during shutdown");
        }
        if let Err(error) = self.shell_settings.restore() {
            tracing::error!(%error, "Start menu and File Explorer settings cleanup failed during shutdown");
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
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([780.0, 540.0]),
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
        assert_eq!(startup.state.page, Page::Dashboard);
        assert_eq!(startup.state.config.ui, crate::config::UiConfig::default());
        assert!(!startup.state.dirty);
    }

    #[test]
    fn unsupported_enabled_entry_is_sanitized_and_persisted() {
        let dir = TempDir::new("sanitize");
        let paths = paths_for(dir.path());
        fs::create_dir_all(paths.roaming_dir()).expect("create roaming dir");
        fs::write(
            paths.config_file(),
            r#"{"schema_version":1,"features":{"taskbar.scroll_volume":{"enabled":true,"settings":{}}}}"#,
        )
        .expect("write config");

        let startup = Startup::load(paths.clone(), supported_compatibility());

        assert_eq!(startup.registry.enabled_count(), 0);
        assert_eq!(
            startup
                .registry
                .get("taskbar.scroll_volume")
                .expect("entry")
                .state(),
            &crate::features::FeatureState::Disabled
        );
        assert!(
            startup
                .issues
                .iter()
                .any(|issue| issue.feature_id == "taskbar.scroll_volume")
        );

        let saved: crate::config::AppConfig = serde_json::from_str(
            &fs::read_to_string(paths.config_file()).expect("read repaired config"),
        )
        .expect("parse repaired config");
        let stored: &StoredFeatureConfig = saved
            .features
            .get("taskbar.scroll_volume")
            .expect("stored feature");
        assert!(!stored.enabled);
        assert_eq!(stored.settings, json!({}));
        assert_eq!(saved.schema_version, crate::config::CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn ui_preferences_round_trip_through_startup() {
        let dir = TempDir::new("ui-prefs");
        let paths = paths_for(dir.path());
        fs::create_dir_all(paths.roaming_dir()).expect("create roaming dir");
        fs::write(
            paths.config_file(),
            r#"{"schema_version":3,"ui":{"theme":"light","accent":[92,168,245],"favorites":["taskbar.appearance"]},"features":{}}"#,
        )
        .expect("write config");

        let startup = Startup::load(paths.clone(), supported_compatibility());

        assert_eq!(startup.load_status, LoadStatus::Loaded);
        assert_eq!(startup.state.config.ui.theme, ThemeMode::Light);
        assert_eq!(startup.state.config.ui.accent, Some([92, 168, 245]));
        assert!(
            startup
                .state
                .config
                .ui
                .favorites
                .contains("taskbar.appearance")
        );
    }
}
