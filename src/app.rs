//! Application orchestration: startup recovery, feature registry, window, and autosave.

use std::ffi::OsString;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::config::{AppConfig, ConfigStore, LoadStatus, ThemeMode};
use crate::error::OmnimizoError;
use crate::features::{FeatureHost, FeatureIssue, FeatureRegistry};
use crate::platform::helper::HelperManager;
use crate::platform::shell_settings::ShellSettingsEngine;
use crate::platform::taskbar::{POLL_INTERVAL, TaskbarEngine};
use crate::platform::taskbar_behavior::TaskbarBehaviorEngine;
use crate::platform::{self, CompatibilityReport, TrayIcon, UpdateState};
use crate::profiles;
use crate::runtime::{
    self, APPLICATION_INSTANCE_NAME, AppPaths, EngineSnapshots, InstanceError, RecoveryJournal,
    RecoveryJournalStore, SafeModeInfo, SingleInstance,
};
use crate::theme::{self, Palette};
use crate::ui::{Action, NoticeKind, Page, UiState, UiView};

/// Debounce interval between the last interface edit and the automatic save.
const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(600);
/// How often the tray message window, hidden window, and update worker are polled.
const BACKGROUND_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Options parsed from the command line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LaunchOptions {
    safe_mode: bool,
}

fn parse_launch_options<I>(args: I) -> LaunchOptions
where
    I: IntoIterator<Item = OsString>,
{
    let safe_mode = args
        .into_iter()
        .skip(1)
        .any(|arg| arg.to_str() == Some("--safe-mode"));
    LaunchOptions { safe_mode }
}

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
    journal_store: RecoveryJournalStore,
    journal: RecoveryJournal,
    safe_mode: Option<SafeModeInfo>,
}

impl Startup {
    /// Load, recover, migrate, and sanitize configuration, then apply it to a fresh catalog
    /// registry unless safe mode is active. Any unsupported enabled entry is forced off,
    /// reported, and written back so a config file can never keep an unsupported feature
    /// marked enabled.
    fn load(paths: AppPaths, compatibility: CompatibilityReport, launch_safe_mode: bool) -> Self {
        let store = ConfigStore::new(paths.config_file());
        let outcome = store.load();
        let mut warnings = outcome.warnings;
        let mut config = outcome.config;

        let mut registry = crate::features::builtin::build_registry(&compatibility);
        let mut taskbar = TaskbarEngine::new();
        let mut behavior = TaskbarBehaviorEngine::new();
        let mut shell_settings = ShellSettingsEngine::new();
        let mut helper = HelperManager::new();

        let journal_store = RecoveryJournalStore::new(paths.recovery_journal_file());
        let mut crash_recovery = false;
        let mut recovered_features = Vec::new();
        match journal_store.load() {
            Ok(Some(journal)) if !journal.clean_shutdown => {
                crash_recovery = true;
                tracing::warn!(
                    active = ?journal.active_features,
                    "previous session ended without a clean shutdown"
                );

                for id in &journal.active_features {
                    if !recovered_features.contains(id) {
                        recovered_features.push(id.clone());
                    }
                }
                for (id, stored) in config.features.iter_mut() {
                    if stored.enabled {
                        stored.enabled = false;
                        if !recovered_features.contains(id) {
                            recovered_features.push(id.clone());
                        }
                    }
                }
                for id in &journal.active_features {
                    if let Some(stored) = config.features.get_mut(id) {
                        stored.enabled = false;
                    }
                }
                recovered_features.sort();
                recovered_features.dedup();

                if let Err(error) = taskbar.restore_from_snapshot(&journal.engines.taskbar) {
                    let message =
                        format!("Crash recovery could not reset the taskbar appearance: {error}");
                    tracing::error!(%error, "crash recovery taskbar restore failed");
                    warnings.push(message);
                }
                if let Err(error) = behavior.restore_from_snapshot(&journal.engines.behavior) {
                    let message =
                        format!("Crash recovery could not reset taskbar behavior: {error}");
                    tracing::error!(%error, "crash recovery behavior restore failed");
                    warnings.push(message);
                }
                if let Err(error) =
                    shell_settings.restore_from_snapshot(&journal.engines.shell_settings)
                {
                    let message = format!(
                        "Crash recovery could not reset Start menu and File Explorer settings: {error}"
                    );
                    tracing::error!(%error, "crash recovery shell settings restore failed");
                    warnings.push(message);
                }
            }
            Ok(Some(_)) | Ok(None) => {}
            Err(error) => {
                let message =
                    format!("Recovery journal could not be read and was ignored: {error}");
                tracing::warn!(%error, "recovery journal could not be read");
                warnings.push(message);
            }
        }

        let safe_mode = if crash_recovery {
            Some(SafeModeInfo::crash_recovery(recovered_features))
        } else if launch_safe_mode {
            Some(SafeModeInfo::command_line())
        } else {
            None
        };

        let issues = if safe_mode.is_some() {
            Vec::new()
        } else {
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
        if let Some(info) = &safe_mode {
            tracing::warn!(%info.message, "safe mode active");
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

        let should_save =
            crash_recovery || outcome.status != LoadStatus::Loaded || !issues.is_empty();
        if should_save && let Err(error) = store.save(&config) {
            let message = format!("Could not save the repaired configuration: {error}");
            tracing::error!(%error, "failed to save configuration");
            warnings.push(message);
        }

        let journal = RecoveryJournal::begin_session(
            registry.active_feature_ids(),
            EngineSnapshots {
                taskbar: taskbar.recovery_snapshot(),
                behavior: behavior.recovery_snapshot(),
                shell_settings: shell_settings.recovery_snapshot(),
            },
        );
        if let Err(error) = journal_store.write(&journal) {
            let message = format!("Could not write the recovery journal: {error}");
            tracing::error!(%error, "failed to write recovery journal");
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
            journal_store,
            journal,
            safe_mode,
        }
    }

    /// Synchronize the per-user startup registration with the loaded configuration.
    fn sync_startup_registration(&mut self) {
        let enabled = self.state.config.general.start_with_windows;
        if let Err(error) = platform::startup::sync(enabled) {
            tracing::error!(%error, "failed to synchronize the startup registration");
            let message = format!("Could not update the Start with Windows registration: {error}");
            if !self.warnings.contains(&message) {
                self.warnings.push(message);
            }
            if enabled {
                self.state.config.general.start_with_windows = false;
                let store = ConfigStore::new(self.paths.config_file());
                if let Err(save_error) = store.save(&self.state.config) {
                    let message = format!(
                        "Could not save the reverted Start with Windows setting: {save_error}"
                    );
                    tracing::error!(%save_error, "failed to save reverted configuration");
                    self.warnings.push(message);
                }
            }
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
    journal_store: RecoveryJournalStore,
    journal: RecoveryJournal,
    safe_mode: Option<SafeModeInfo>,
    tray: Option<TrayIcon>,
    window_hidden: bool,
    exit_requested: bool,
    update_state: UpdateState,
    update_receiver: Option<Receiver<Result<platform::LatestRelease, String>>>,
    tap_retry_after: Option<Instant>,
    tap_status: platform::taskbar::TapStatus,
}

impl OmnimizoApp {
    fn new(cc: &eframe::CreationContext<'_>, startup: Startup) -> Self {
        theme::apply(&cc.egui_ctx, &startup.state.config.ui);
        let store = ConfigStore::new(startup.paths.config_file());
        let applied_theme = startup.state.config.ui.theme;
        let applied_accent = startup.state.config.ui.accent;
        let mut warnings = startup.warnings;
        let tray = match TrayIcon::install() {
            Ok(tray) => Some(tray),
            Err(error) => {
                tracing::warn!(%error, "notification-area icon unavailable");
                warnings.push(format!(
                    "Could not create the notification-area icon: {error}"
                ));
                None
            }
        };
        let check_updates = startup.state.config.general.check_updates_on_startup;

        let mut app = Self {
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
            warnings,
            issues: startup.issues,
            applied_theme,
            applied_accent,
            journal_store: startup.journal_store,
            journal: startup.journal,
            safe_mode: startup.safe_mode,
            tray,
            window_hidden: false,
            exit_requested: false,
            update_state: UpdateState::Idle,
            update_receiver: None,
            tap_retry_after: None,
            tap_status: platform::taskbar::TapStatus::default(),
        };
        app.sync_xaml_tap();
        if check_updates {
            app.start_update_check();
        }
        app
    }

    fn start_update_check(&mut self) {
        if self.update_state.is_checking() {
            return;
        }
        tracing::info!("starting update check");
        self.update_state = UpdateState::Checking;
        self.update_receiver = Some(platform::updater::check_in_background());
    }

    fn tick_updates(&mut self, ctx: &egui::Context) {
        if self.update_receiver.is_none() {
            return;
        }
        let polled = self.update_receiver.as_ref().map(Receiver::try_recv);
        match polled {
            Some(Ok(result)) => {
                self.update_receiver = None;
                self.update_state = match result {
                    Ok(release) => UpdateState::from_release(env!("CARGO_PKG_VERSION"), release),
                    Err(message) => UpdateState::Failed { message },
                };
                tracing::info!(state = ?self.update_state, "update check completed");
                ctx.request_repaint();
            }
            Some(Err(TryRecvError::Empty)) => {
                ctx.request_repaint_after(BACKGROUND_POLL_INTERVAL);
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.update_receiver = None;
                self.update_state = UpdateState::Failed {
                    message: "the update check stopped before returning a result".into(),
                };
                ctx.request_repaint();
            }
            None => {}
        }
    }

    fn engine_snapshots(&self) -> EngineSnapshots {
        EngineSnapshots {
            taskbar: self.taskbar.recovery_snapshot(),
            behavior: self.behavior.recovery_snapshot(),
            shell_settings: self.shell_settings.recovery_snapshot(),
        }
    }

    fn persist_journal(&mut self) {
        self.journal
            .update(self.registry.active_feature_ids(), self.engine_snapshots());
        if let Err(error) = self.journal_store.write(&self.journal) {
            tracing::error!(%error, "failed to write recovery journal");
            let message = format!("Could not write the recovery journal: {error}");
            if !self.warnings.contains(&message) {
                self.warnings.push(message);
            }
        }
    }

    fn blocked_in_safe_mode(&mut self) -> bool {
        if self.safe_mode.is_some() {
            self.state.set_notice(
                NoticeKind::Error,
                "Safe mode is active. Leave safe mode before changing features.",
            );
            true
        } else {
            false
        }
    }

    fn tick_tray(&mut self, ctx: &egui::Context) {
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        let events = tray.poll();
        if events.open {
            if self.window_hidden {
                self.window_hidden = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.request_repaint();
        }
        if events.exit {
            self.exit_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(BACKGROUND_POLL_INTERVAL);
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if !close_requested {
            return;
        }
        if self.state.config.general.close_to_tray && self.tray.is_some() && !self.exit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.window_hidden = true;
            ctx.request_repaint_after(BACKGROUND_POLL_INTERVAL);
            tracing::info!("main window hidden to the notification area");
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

    /// Keep Explorer's in-process XAML taskbar hook in sync with active taskbar features.
    fn sync_xaml_tap(&mut self) {
        if self.safe_mode.is_some()
            || !self.compatibility.is_supported()
            || !self.taskbar.wants_xaml_tap()
        {
            self.tap_retry_after = None;
            self.tap_status = self.taskbar.tap_status();
            return;
        }
        if self
            .tap_retry_after
            .is_some_and(|retry| Instant::now() < retry)
        {
            self.tap_status = self.taskbar.tap_status();
            return;
        }
        if let Err(error) = self.taskbar.ensure_tap_channel() {
            tracing::warn!(%error, "could not prepare XAML taskbar shared state");
            self.taskbar.set_tap_error(Some(error));
            self.tap_retry_after = Some(Instant::now() + Duration::from_secs(5));
            self.tap_status = self.taskbar.tap_status();
            return;
        }
        match self.helper.ensure_xaml_tap(&self.paths) {
            Ok(()) => {
                self.taskbar.set_tap_error(None);
                self.tap_retry_after = None;
            }
            Err(error) => {
                let message = error.to_string();
                tracing::warn!(%message, "could not attach XAML taskbar hook to Explorer");
                self.taskbar.set_tap_error(Some(message));
                self.tap_retry_after = Some(Instant::now() + Duration::from_secs(5));
            }
        }
        self.tap_status = self.taskbar.tap_status();
    }

    /// Poll the taskbar engine for Explorer restarts, monitor changes, and dynamic rules.
    fn tick_taskbar(&mut self, ctx: &egui::Context) {
        self.taskbar.poll();
        self.sync_xaml_tap();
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
        let safe_mode = self.safe_mode.is_some();
        match action {
            Action::ToggleFeature { id, enabled } => {
                if self.blocked_in_safe_mode() {
                    return;
                }
                self.persist_journal();
                let result = {
                    let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                        .with_safe_mode(safe_mode)
                        .with_taskbar(&mut self.taskbar)
                        .with_behavior(&mut self.behavior)
                        .with_shell_settings(&mut self.shell_settings)
                        .with_helper(&mut self.helper);
                    self.registry.set_enabled(&id, enabled, &mut host)
                };
                self.registry.sync_config(&mut self.state.config);
                self.state.mark_dirty();
                self.persist_journal();
                self.tap_retry_after = None;
                self.sync_xaml_tap();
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
                if self.blocked_in_safe_mode() {
                    return;
                }
                self.persist_journal();
                let result = {
                    let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                        .with_safe_mode(safe_mode)
                        .with_taskbar(&mut self.taskbar)
                        .with_behavior(&mut self.behavior)
                        .with_shell_settings(&mut self.shell_settings)
                        .with_helper(&mut self.helper);
                    self.registry.reset_settings(&id, &mut host)
                };
                self.registry.sync_config(&mut self.state.config);
                self.state.mark_dirty();
                self.persist_journal();
                self.tap_retry_after = None;
                self.sync_xaml_tap();
                match result {
                    Ok(()) => self
                        .state
                        .set_notice(NoticeKind::Success, "Feature settings reset to defaults."),
                    Err(error) => self.state.set_notice(NoticeKind::Error, error.to_string()),
                }
            }
            Action::UpdateFeatureSettings { id, settings } => {
                if self.blocked_in_safe_mode() {
                    return;
                }
                self.persist_journal();
                let result = {
                    let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                        .with_safe_mode(safe_mode)
                        .with_taskbar(&mut self.taskbar)
                        .with_behavior(&mut self.behavior)
                        .with_shell_settings(&mut self.shell_settings)
                        .with_helper(&mut self.helper);
                    self.registry.update_settings(&id, settings, &mut host)
                };
                self.registry.sync_config(&mut self.state.config);
                self.state.mark_dirty();
                self.persist_journal();
                self.tap_retry_after = None;
                self.sync_xaml_tap();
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
                if self.blocked_in_safe_mode() {
                    return;
                }
                self.persist_journal();
                let result = {
                    let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                        .with_safe_mode(safe_mode)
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
                self.persist_journal();
                self.tap_retry_after = None;
                self.sync_xaml_tap();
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
            Action::LeaveSafeMode => self.leave_safe_mode(),
            Action::CheckForUpdates => {
                if self.update_state.is_checking() {
                    self.state
                        .set_notice(NoticeKind::Info, "An update check is already running.");
                } else {
                    self.start_update_check();
                    self.state.set_notice(
                        NoticeKind::Info,
                        "Checking GitHub for the latest release...",
                    );
                }
            }
            Action::SetStartWithWindows { enabled } => match platform::startup::sync(enabled) {
                Ok(()) => {
                    if self.state.config.general.start_with_windows != enabled {
                        self.state.config.general.start_with_windows = enabled;
                        self.state.mark_dirty();
                    }
                    let message = if enabled {
                        "Omnimizo will start with Windows."
                    } else {
                        "Omnimizo will no longer start with Windows."
                    };
                    self.state.set_notice(NoticeKind::Success, message);
                }
                Err(error) => {
                    let message = format!(
                        "Could not update the Start with Windows registration: {error}. The setting was not changed."
                    );
                    tracing::error!(%error, "startup registration update failed");
                    if !self.warnings.contains(&message) {
                        self.warnings.push(message.clone());
                    }
                    self.state.set_notice(NoticeKind::Error, message);
                }
            },
        }
    }

    /// Leave safe mode and apply the stored configuration through the normal registry pipeline.
    fn leave_safe_mode(&mut self) {
        if self.safe_mode.is_none() {
            return;
        }
        self.safe_mode = None;
        tracing::info!("leaving safe mode");
        self.persist_journal();
        let issues = {
            let mut host = FeatureHost::new(&self.compatibility, &self.paths)
                .with_taskbar(&mut self.taskbar)
                .with_behavior(&mut self.behavior)
                .with_shell_settings(&mut self.shell_settings)
                .with_helper(&mut self.helper);
            let issues = self
                .registry
                .apply_config(&mut self.state.config, &mut host);
            self.registry.sync_config(&mut self.state.config);
            issues
        };
        let count = issues.len();
        for issue in &issues {
            tracing::warn!(
                feature = %issue.feature_id,
                message = %issue.message,
                "feature configuration issue"
            );
        }
        self.issues = issues;
        if count == 0 {
            self.state.set_notice(
                NoticeKind::Success,
                "Safe mode ended. Stored configuration was applied.",
            );
        } else {
            self.state.set_notice(
                NoticeKind::Warning,
                format!("Left safe mode with {count} issue(s). See diagnostics for details."),
            );
        }
        self.state.mark_dirty();
        self.persist_journal();
        self.tap_retry_after = None;
        self.sync_xaml_tap();
        self.save_pending();
    }

    /// Restore the currently applied features and then apply an imported configuration.
    fn apply_imported(&mut self, mut config: AppConfig) {
        if self.blocked_in_safe_mode() {
            return;
        }
        self.persist_journal();
        let previous_start = self.state.config.general.start_with_windows;
        let startup_sync_error = if config.general.start_with_windows != previous_start {
            match platform::startup::sync(config.general.start_with_windows) {
                Ok(()) => None,
                Err(error) => {
                    config.general.start_with_windows = previous_start;
                    Some(format!(
                        "Could not update the Start with Windows registration: {error}. The imported setting was reverted."
                    ))
                }
            }
        } else {
            None
        };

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
        if let Some(error) = startup_sync_error {
            warnings.push(error);
        }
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
        self.persist_journal();
        self.tap_retry_after = None;
        self.sync_xaml_tap();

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
        let ctx = ui.ctx().clone();
        self.sync_theme(&ctx);
        self.tick_autosave(&ctx);
        self.tick_taskbar(&ctx);
        self.tick_updates(&ctx);
        self.tick_tray(&ctx);
        self.handle_close_request(&ctx);

        let palette_theme = ctx.theme();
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
                safe_mode: self.safe_mode.as_ref(),
                update_state: &self.update_state,
                tap_status: &self.tap_status,
            };
            crate::ui::render(ui, &mut self.state, &view, palette)
        };
        if let Some(action) = action {
            self.handle_action(action);
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Flush unsaved interface or feature state before restoring the system so the desired
        // state survives into the next launch.
        if self.state.dirty {
            self.save_pending();
        }

        // Ask the XAML taskbar hook to restore original opacities before shutting down.
        self.taskbar.shutdown_tap();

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
        let mut clean = errors.is_empty();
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
            clean = false;
        }
        if let Err(error) = self.behavior.restore() {
            tracing::error!(%error, "taskbar behavior cleanup failed during shutdown");
            clean = false;
        }
        if let Err(error) = self.shell_settings.restore() {
            tracing::error!(%error, "Start menu and File Explorer settings cleanup failed during shutdown");
            clean = false;
        }

        self.journal
            .update(self.registry.active_feature_ids(), self.engine_snapshots());
        if clean {
            self.journal.mark_clean();
        } else {
            tracing::error!(
                "shutdown finished with unrestored shell modifications; recovery journal left unclean"
            );
        }
        if let Err(error) = self.journal_store.write(&self.journal) {
            tracing::error!(%error, "failed to write recovery journal during shutdown");
        }
    }
}

/// Launch the Omnimizo desktop window.
pub fn run() -> Result<(), OmnimizoError> {
    let options = parse_launch_options(std::env::args_os());
    let paths = AppPaths::discover()?;
    let _log_guard = runtime::init_logging(&paths)?;
    runtime::install_panic_hook();

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        safe_mode = options.safe_mode,
        "starting Omnimizo"
    );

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

    let mut startup = Startup::load(paths, compatibility, options.safe_mode);
    startup.sync_startup_registration();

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
    use crate::runtime::{AppPaths, SafeModeOrigin};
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

        let startup = Startup::load(paths.clone(), supported_compatibility(), false);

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

        let startup = Startup::load(paths.clone(), supported_compatibility(), false);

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

        let startup = Startup::load(paths.clone(), supported_compatibility(), false);

        assert_eq!(startup.load_status, LoadStatus::Migrated { from: 3 });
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

    #[test]
    fn launch_options_parse_safe_mode_flag() {
        let none = parse_launch_options([OsString::from("omnimizo.exe")]);
        assert!(!none.safe_mode);

        let safe = parse_launch_options([
            OsString::from(r"C:\Program Files\Omnimizo\omnimizo.exe"),
            OsString::from("--safe-mode"),
        ]);
        assert!(safe.safe_mode);

        let other = parse_launch_options([
            OsString::from("omnimizo.exe"),
            OsString::from("--unrelated"),
        ]);
        assert!(!other.safe_mode);
    }

    #[test]
    fn normal_startup_writes_session_journal() {
        let dir = TempDir::new("journal-normal");
        let paths = paths_for(dir.path());

        let startup = Startup::load(paths.clone(), supported_compatibility(), false);

        assert!(startup.safe_mode.is_none());
        let journal = RecoveryJournalStore::new(paths.recovery_journal_file())
            .load()
            .expect("load journal")
            .expect("journal exists");
        assert!(!journal.clean_shutdown);
        assert_eq!(journal.session.pid, std::process::id());
        assert!(journal.active_features.is_empty());
        assert!(journal.engines.is_empty());
    }

    #[test]
    fn unclean_journal_enters_safe_mode_and_disables_features() {
        let dir = TempDir::new("crash-recovery");
        let paths = paths_for(dir.path());
        fs::create_dir_all(paths.roaming_dir()).expect("create roaming dir");
        fs::write(
            paths.config_file(),
            json!({
                "schema_version": 4,
                "features": {
                    "taskbar.appearance": { "enabled": true, "settings": {} },
                    "explorer.spacing": { "enabled": true, "settings": {} }
                }
            })
            .to_string(),
        )
        .expect("write config");
        let store = RecoveryJournalStore::new(paths.recovery_journal_file());
        let journal = RecoveryJournal::begin_session(
            vec!["taskbar.appearance".into(), "explorer.spacing".into()],
            EngineSnapshots::default(),
        );
        store.write(&journal).expect("write unclean journal");

        let startup = Startup::load(paths.clone(), supported_compatibility(), false);

        let safe = startup.safe_mode.as_ref().expect("safe mode active");
        assert_eq!(safe.origin, SafeModeOrigin::CrashRecovery);
        assert!(
            safe.recovered_features
                .contains(&"taskbar.appearance".into())
        );
        assert!(safe.recovered_features.contains(&"explorer.spacing".into()));
        assert_eq!(startup.registry.enabled_count(), 0);
        assert!(!startup.state.config.features["taskbar.appearance"].enabled);
        assert!(!startup.state.config.features["explorer.spacing"].enabled);

        let saved: AppConfig = serde_json::from_str(
            &fs::read_to_string(paths.config_file()).expect("read saved config"),
        )
        .expect("parse saved config");
        assert!(!saved.features["taskbar.appearance"].enabled);
        assert!(!saved.features["explorer.spacing"].enabled);

        let fresh = store.load().expect("load journal").expect("journal exists");
        assert!(!fresh.clean_shutdown);
        assert_eq!(fresh.session.pid, std::process::id());
        assert!(fresh.engines.is_empty());
    }

    #[test]
    fn command_line_safe_mode_skips_applying_configuration() {
        let dir = TempDir::new("safe-mode");
        let paths = paths_for(dir.path());
        fs::create_dir_all(paths.roaming_dir()).expect("create roaming dir");
        fs::write(
            paths.config_file(),
            r#"{"schema_version":4,"features":{"explorer.spacing":{"enabled":true,"settings":{}}}}"#,
        )
        .expect("write config");

        let startup = Startup::load(paths.clone(), supported_compatibility(), true);

        let safe = startup.safe_mode.as_ref().expect("safe mode active");
        assert_eq!(safe.origin, SafeModeOrigin::CommandLine);
        assert_eq!(startup.registry.enabled_count(), 0);
        assert!(startup.state.config.features["explorer.spacing"].enabled);
        assert!(startup.issues.is_empty());
    }

    #[test]
    fn clean_journal_does_not_enter_safe_mode() {
        let dir = TempDir::new("journal-clean");
        let paths = paths_for(dir.path());
        let store = RecoveryJournalStore::new(paths.recovery_journal_file());
        let mut journal = RecoveryJournal::begin_session(
            vec!["taskbar.appearance".into()],
            EngineSnapshots::default(),
        );
        journal.mark_clean();
        store.write(&journal).expect("write clean journal");

        let startup = Startup::load(paths.clone(), supported_compatibility(), false);

        assert!(startup.safe_mode.is_none());
        let fresh = store.load().expect("load journal").expect("journal exists");
        assert!(!fresh.clean_shutdown);
        assert_eq!(fresh.session.pid, std::process::id());
    }
}
