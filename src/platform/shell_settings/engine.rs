//! State machine for Start menu and File Explorer settings backed by per-user registry
//! values.
//!
//! Each feature records the original value (or absence) when it is enabled, writes the
//! requested value, and restores exactly the original state when disabled. Failed live
//! updates roll back to the previously applied value. The Win32 details live behind
//! [`ShellSettingsBackend`], which keeps the state machine testable without touching the real
//! registry.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::settings::{AppTheme, ExplorerDensity};

/// Per-user registry value managed by a Start menu or File Explorer feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellSetting {
    /// `EnableTransparency` under the Personalize key.
    StartTransparency,
    /// `AppsUseLightTheme` under the Personalize key.
    AppTheme,
    /// `UseCompactMode` under the Explorer Advanced key.
    ExplorerDensity,
}

impl ShellSetting {
    /// Human-readable registry value name.
    pub const fn value_name(self) -> &'static str {
        match self {
            Self::StartTransparency => "EnableTransparency",
            Self::AppTheme => "AppsUseLightTheme",
            Self::ExplorerDensity => "UseCompactMode",
        }
    }
}

/// Platform operations required by the shell settings engine.
pub trait ShellSettingsBackend {
    /// Read a managed per-user registry value, or `None` when it does not exist.
    fn read(&mut self, setting: ShellSetting) -> Result<Option<u32>, String>;
    /// Write or delete (`None`) a managed per-user registry value.
    fn write(&mut self, setting: ShellSetting, data: Option<u32>) -> Result<(), String>;
}

/// Failure reported by the shell settings engine.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ShellSettingsError(pub String);

/// Original and applied registry data for a pending shell setting change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedValue {
    original: Option<u32>,
    applied: u32,
}

/// Serializable capture of pending shell settings changes for crash recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ShellSettingsSnapshot {
    /// Pending Start menu transparency change.
    pub transparency: Option<AppliedValue>,
    /// Pending application theme change.
    pub app_theme: Option<AppliedValue>,
    /// Pending File Explorer density change.
    pub density: Option<AppliedValue>,
}

impl ShellSettingsSnapshot {
    /// Whether there are no recorded changes to restore.
    pub fn is_empty(&self) -> bool {
        self.transparency.is_none() && self.app_theme.is_none() && self.density.is_none()
    }
}

/// Shared state for the Start menu and File Explorer features backed by per-user settings.
pub struct ShellSettingsEngine {
    backend: Box<dyn ShellSettingsBackend>,
    transparency: Option<AppliedValue>,
    app_theme: Option<AppliedValue>,
    density: Option<AppliedValue>,
}

impl Default for ShellSettingsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellSettingsEngine {
    /// Construct an engine backed by the native per-user registry backend.
    pub fn new() -> Self {
        Self::with_backend(super::default_backend())
    }

    /// Construct an engine with an explicit backend, used by tests.
    pub fn with_backend(backend: Box<dyn ShellSettingsBackend>) -> Self {
        Self {
            backend,
            transparency: None,
            app_theme: None,
            density: None,
        }
    }

    /// Whether any Start menu or File Explorer setting is currently applied.
    pub fn is_active(&self) -> bool {
        self.transparency.is_some() || self.app_theme.is_some() || self.density.is_some()
    }

    /// Enable (`Some`), change, or restore (`None`) Windows transparency effects.
    pub fn set_transparency(&mut self, desired: Option<bool>) -> Result<(), ShellSettingsError> {
        let target = desired.map(u32::from);
        apply(
            self.backend.as_mut(),
            ShellSetting::StartTransparency,
            &mut self.transparency,
            target,
        )
    }

    /// Enable (`Some`), change, or restore (`None`) the application theme mode.
    pub fn set_app_theme(&mut self, desired: Option<AppTheme>) -> Result<(), ShellSettingsError> {
        let target = desired.map(AppTheme::registry_value);
        apply(
            self.backend.as_mut(),
            ShellSetting::AppTheme,
            &mut self.app_theme,
            target,
        )
    }

    /// Enable (`Some`), change, or restore (`None`) File Explorer compact spacing.
    pub fn set_density(
        &mut self,
        desired: Option<ExplorerDensity>,
    ) -> Result<(), ShellSettingsError> {
        let target = desired.map(ExplorerDensity::registry_value);
        apply(
            self.backend.as_mut(),
            ShellSetting::ExplorerDensity,
            &mut self.density,
            target,
        )
    }

    /// Capture pending shell settings changes, including captured originals, for recovery.
    pub fn recovery_snapshot(&self) -> ShellSettingsSnapshot {
        ShellSettingsSnapshot {
            transparency: self.transparency,
            app_theme: self.app_theme,
            density: self.density,
        }
    }

    /// Force recorded originals back into Windows from a fresh engine during crash recovery.
    pub fn restore_from_snapshot(
        &mut self,
        snapshot: &ShellSettingsSnapshot,
    ) -> Result<(), ShellSettingsError> {
        if self.transparency.is_none() {
            self.transparency = snapshot.transparency;
        }
        if self.app_theme.is_none() {
            self.app_theme = snapshot.app_theme;
        }
        if self.density.is_none() {
            self.density = snapshot.density;
        }

        let mut errors = Vec::new();
        if let Some(applied) = self.transparency {
            match self
                .backend
                .write(ShellSetting::StartTransparency, applied.original)
            {
                Ok(()) => self.transparency = None,
                Err(error) => errors.push(format!("Start transparency: {error}")),
            }
        }
        if let Some(applied) = self.app_theme {
            match self.backend.write(ShellSetting::AppTheme, applied.original) {
                Ok(()) => self.app_theme = None,
                Err(error) => errors.push(format!("context menu theme: {error}")),
            }
        }
        if let Some(applied) = self.density {
            match self
                .backend
                .write(ShellSetting::ExplorerDensity, applied.original)
            {
                Ok(()) => self.density = None,
                Err(error) => errors.push(format!("Explorer spacing: {error}")),
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(ShellSettingsError(errors.join("; ")))
        }
    }

    /// Restore every applied setting. Tries all of them and reports any failures.
    pub fn restore(&mut self) -> Result<(), ShellSettingsError> {
        let mut errors = Vec::new();
        if let Err(error) = self.set_transparency(None) {
            errors.push(format!("Start transparency: {error}"));
        }
        if let Err(error) = self.set_app_theme(None) {
            errors.push(format!("context menu theme: {error}"));
        }
        if let Err(error) = self.set_density(None) {
            errors.push(format!("Explorer spacing: {error}"));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(ShellSettingsError(errors.join("; ")))
        }
    }
}

fn apply(
    backend: &mut dyn ShellSettingsBackend,
    setting: ShellSetting,
    state: &mut Option<AppliedValue>,
    desired: Option<u32>,
) -> Result<(), ShellSettingsError> {
    match desired {
        Some(target) => {
            if let Some(applied) = *state {
                if applied.applied == target {
                    return Ok(());
                }
                if let Err(error) = backend.write(setting, Some(target)) {
                    if let Err(rollback) = backend.write(setting, Some(applied.applied)) {
                        return Err(ShellSettingsError(format!(
                            "{error}; restoring the previous {} value also failed: {rollback}",
                            setting.value_name()
                        )));
                    }
                    return Err(ShellSettingsError(error));
                }
                *state = Some(AppliedValue {
                    applied: target,
                    ..applied
                });
                return Ok(());
            }

            let original = backend.read(setting).map_err(ShellSettingsError)?;
            if let Err(error) = backend.write(setting, Some(target)) {
                if let Err(rollback) = backend.write(setting, original) {
                    return Err(ShellSettingsError(format!(
                        "{error}; restoring the original {} value also failed: {rollback}",
                        setting.value_name()
                    )));
                }
                return Err(ShellSettingsError(error));
            }
            *state = Some(AppliedValue {
                original,
                applied: target,
            });
            Ok(())
        }
        None => {
            let Some(applied) = *state else {
                return Ok(());
            };
            if let Err(error) = backend.write(setting, applied.original) {
                return Err(ShellSettingsError(error));
            }
            *state = None;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct FakeState {
        transparency: Option<u32>,
        app_theme: Option<u32>,
        density: Option<u32>,
        fail_writes: usize,
        calls: Vec<String>,
    }

    struct FakeBackend {
        state: Rc<RefCell<FakeState>>,
    }

    impl ShellSettingsBackend for FakeBackend {
        fn read(&mut self, setting: ShellSetting) -> Result<Option<u32>, String> {
            let mut state = self.state.borrow_mut();
            state.calls.push(format!("read:{}", setting.value_name()));
            Ok(match setting {
                ShellSetting::StartTransparency => state.transparency,
                ShellSetting::AppTheme => state.app_theme,
                ShellSetting::ExplorerDensity => state.density,
            })
        }

        fn write(&mut self, setting: ShellSetting, data: Option<u32>) -> Result<(), String> {
            let mut state = self.state.borrow_mut();
            state
                .calls
                .push(format!("write:{}:{data:?}", setting.value_name()));
            if state.fail_writes > 0 {
                state.fail_writes -= 1;
                return Err("simulated registry failure".into());
            }
            match setting {
                ShellSetting::StartTransparency => state.transparency = data,
                ShellSetting::AppTheme => state.app_theme = data,
                ShellSetting::ExplorerDensity => state.density = data,
            }
            Ok(())
        }
    }

    fn fake_engine() -> (ShellSettingsEngine, Rc<RefCell<FakeState>>) {
        let state = Rc::new(RefCell::new(FakeState {
            transparency: Some(1),
            app_theme: Some(1),
            density: None,
            ..FakeState::default()
        }));
        let engine = ShellSettingsEngine::with_backend(Box::new(FakeBackend {
            state: Rc::clone(&state),
        }));
        (engine, state)
    }

    #[test]
    fn fresh_engine_is_inactive_and_restore_is_a_noop() {
        let (mut engine, state) = fake_engine();
        assert!(!engine.is_active());
        engine.restore().expect("idle restore succeeds");
        assert!(state.borrow().calls.is_empty());
    }

    #[test]
    fn applies_and_restores_original_values() {
        let (mut engine, state) = fake_engine();

        engine.set_transparency(Some(false)).expect("opaque");
        engine.set_app_theme(Some(AppTheme::Dark)).expect("dark");
        engine
            .set_density(Some(ExplorerDensity::Compact))
            .expect("compact");

        assert!(engine.is_active());
        {
            let state = state.borrow();
            assert_eq!(state.transparency, Some(0));
            assert_eq!(state.app_theme, Some(0));
            assert_eq!(state.density, Some(1));
        }

        engine.restore().expect("restore everything");
        assert!(!engine.is_active());
        {
            let state = state.borrow();
            assert_eq!(state.transparency, Some(1));
            assert_eq!(state.app_theme, Some(1));
            assert_eq!(state.density, None);
        }
    }

    #[test]
    fn repeated_identical_apply_does_not_write_again() {
        let (mut engine, state) = fake_engine();
        engine.set_app_theme(Some(AppTheme::Light)).expect("light");
        let writes_after_enable = state
            .borrow()
            .calls
            .iter()
            .filter(|call| call.starts_with("write:AppsUseLightTheme"))
            .count();
        engine
            .set_app_theme(Some(AppTheme::Light))
            .expect("light again");
        let writes_after_repeat = state
            .borrow()
            .calls
            .iter()
            .filter(|call| call.starts_with("write:AppsUseLightTheme"))
            .count();
        assert_eq!(writes_after_enable, writes_after_repeat);
    }

    #[test]
    fn failed_live_update_rolls_back_to_the_previous_value() {
        let (mut engine, state) = fake_engine();
        engine
            .set_density(Some(ExplorerDensity::Compact))
            .expect("compact");
        state.borrow_mut().fail_writes = 1;

        let error = engine
            .set_density(Some(ExplorerDensity::Comfortable))
            .expect_err("write failure must surface");
        assert!(error.to_string().contains("simulated registry failure"));
        assert_eq!(state.borrow().density, Some(1));
        assert!(engine.is_active());

        engine.set_density(None).expect("disable restores original");
        assert_eq!(state.borrow().density, None);
        assert!(!engine.is_active());
    }

    #[test]
    fn failed_first_apply_attempts_to_restore_the_original_value() {
        let (mut engine, state) = fake_engine();
        state.borrow_mut().fail_writes = 1;

        let error = engine
            .set_app_theme(Some(AppTheme::Dark))
            .expect_err("first write fails");
        assert!(error.to_string().contains("simulated registry failure"));
        let calls: Vec<String> = state.borrow().calls.clone();
        assert!(calls.contains(&"write:AppsUseLightTheme:Some(0)".to_owned()));
        assert!(calls.contains(&"write:AppsUseLightTheme:Some(1)".to_owned()));
        assert_eq!(state.borrow().app_theme, Some(1));
        assert!(!engine.is_active());
    }

    #[test]
    fn failed_disable_keeps_tracking_so_retry_can_restore() {
        let (mut engine, state) = fake_engine();
        engine.set_transparency(Some(false)).expect("opaque");
        state.borrow_mut().fail_writes = 1;

        assert!(engine.set_transparency(None).is_err());
        assert!(engine.is_active());
        assert_eq!(state.borrow().transparency, Some(0));

        engine.set_transparency(None).expect("retry restore");
        assert_eq!(state.borrow().transparency, Some(1));
        assert!(!engine.is_active());
    }

    #[test]
    fn restore_attempts_every_section_even_when_one_fails() {
        let (mut engine, state) = fake_engine();
        engine.set_transparency(Some(false)).expect("opaque");
        engine.set_app_theme(Some(AppTheme::Dark)).expect("dark");
        state.borrow_mut().fail_writes = 1;

        let error = engine.restore().expect_err("transparency restore failure");
        assert!(error.to_string().contains("Start transparency"));
        assert_eq!(state.borrow().app_theme, Some(1));
        assert_eq!(state.borrow().transparency, Some(0));
        assert!(engine.is_active());

        engine.restore().expect("second restore completes");
        assert!(!engine.is_active());
    }

    #[test]
    fn snapshot_restores_originals_from_a_fresh_engine() {
        let state = Rc::new(RefCell::new(FakeState {
            transparency: Some(1),
            app_theme: Some(1),
            density: None,
            ..FakeState::default()
        }));
        let mut engine = ShellSettingsEngine::with_backend(Box::new(FakeBackend {
            state: Rc::clone(&state),
        }));
        engine.set_transparency(Some(false)).expect("opaque");
        engine.set_app_theme(Some(AppTheme::Dark)).expect("dark");
        engine
            .set_density(Some(ExplorerDensity::Compact))
            .expect("compact");

        let snapshot = engine.recovery_snapshot();
        let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
        let restored: ShellSettingsSnapshot = serde_json::from_str(&json).expect("parse snapshot");
        assert_eq!(restored, snapshot);

        let mut recovered = ShellSettingsEngine::with_backend(Box::new(FakeBackend {
            state: Rc::clone(&state),
        }));
        recovered
            .restore_from_snapshot(&restored)
            .expect("recover originals");
        assert!(!recovered.is_active());
        {
            let state = state.borrow();
            assert_eq!(state.transparency, Some(1));
            assert_eq!(state.app_theme, Some(1));
            assert_eq!(state.density, None);
        }
    }

    #[test]
    fn snapshot_restore_keeps_tracking_on_failure() {
        let (mut engine, state) = fake_engine();
        engine.set_transparency(Some(false)).expect("opaque");
        let snapshot = engine.recovery_snapshot();

        let mut recovered = ShellSettingsEngine::with_backend(Box::new(FakeBackend {
            state: Rc::clone(&state),
        }));
        state.borrow_mut().fail_writes = 1;
        let error = recovered
            .restore_from_snapshot(&snapshot)
            .expect_err("simulated failure");
        assert!(error.to_string().contains("Start transparency"));
        assert!(recovered.is_active());

        recovered.restore().expect("retry succeeds");
        assert!(!recovered.is_active());
        assert_eq!(state.borrow().transparency, Some(1));
    }
}
