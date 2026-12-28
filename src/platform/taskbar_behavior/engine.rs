//! Native taskbar behavior state machine.
//!
//! Each behavior feature records the original Windows state when it is enabled, applies its
//! requested value, and restores exactly that original state when disabled. Overlapping live
//! updates roll back to the previously applied value when a write fails. The Win32 details
//! live behind [`BehaviorBackend`], which keeps the state machine testable without touching
//! the real registry or taskbar.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::settings::{TaskbarAlignment, TaskbarSize};

/// Accent flag for an auto-hidden taskbar (`ABS_AUTOHIDE`).
pub const AUTO_HIDE_FLAG: u32 = 1;
/// Accent flag for an always visible taskbar (`ABS_ALWAYSONTOP`).
pub const ALWAYS_ON_TOP_FLAG: u32 = 2;

/// Raw appbar state flags returned by `ABM_GETSTATE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AutoHideState(u32);

impl AutoHideState {
    /// Auto-hide enabled.
    pub const AUTO_HIDE: Self = Self(AUTO_HIDE_FLAG);
    /// Taskbar always visible on top.
    pub const ALWAYS_ON_TOP: Self = Self(ALWAYS_ON_TOP_FLAG);

    /// Wrap raw appbar state flags.
    pub const fn from_flags(flags: u32) -> Self {
        Self(flags)
    }

    /// Raw flags to pass back to `ABM_SETSTATE`.
    pub const fn flags(self) -> u32 {
        self.0
    }

    /// Whether the auto-hide flag is set.
    pub const fn auto_hide(self) -> bool {
        self.0 & AUTO_HIDE_FLAG != 0
    }

    /// State requested for an auto-hide boolean setting.
    pub const fn for_auto_hide(enabled: bool) -> Self {
        if enabled {
            Self::AUTO_HIDE
        } else {
            Self::ALWAYS_ON_TOP
        }
    }
}

/// Explorer registry values managed by behavior features.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryValue {
    /// `TaskbarAl`: 0 left, 1 centre.
    Alignment,
    /// `TaskbarSi`: 0 small, 1 medium, 2 large.
    Size,
}

impl RegistryValue {
    /// Human-readable registry value name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Alignment => "TaskbarAl",
            Self::Size => "TaskbarSi",
        }
    }
}

/// Platform operations required by the behavior engine.
pub trait BehaviorBackend {
    /// Read the current appbar state flags.
    fn read_auto_hide(&mut self) -> Result<AutoHideState, String>;
    /// Apply new appbar state flags.
    fn write_auto_hide(&mut self, state: AutoHideState) -> Result<(), String>;
    /// Read a managed per-user Explorer registry value, or `None` when it does not exist.
    fn read_registry(&mut self, value: RegistryValue) -> Result<Option<u32>, String>;
    /// Write or delete (`None`) a managed per-user Explorer registry value.
    fn write_registry(&mut self, value: RegistryValue, data: Option<u32>) -> Result<(), String>;
}

/// Failure reported by the taskbar behavior engine.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct BehaviorError(pub String);

/// Original and applied appbar state for a pending auto-hide change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedAutoHide {
    original: AutoHideState,
    applied: AutoHideState,
}

/// Original and applied registry data for a pending alignment or size change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedRegistry {
    original: Option<u32>,
    applied: u32,
}

/// Serializable capture of pending taskbar behavior changes for crash recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct BehaviorSnapshot {
    /// Pending auto-hide change.
    pub auto_hide: Option<AppliedAutoHide>,
    /// Pending taskbar alignment change.
    pub alignment: Option<AppliedRegistry>,
    /// Pending taskbar size change.
    pub size: Option<AppliedRegistry>,
}

impl BehaviorSnapshot {
    /// Whether there are no recorded changes to restore.
    pub fn is_empty(&self) -> bool {
        self.auto_hide.is_none() && self.alignment.is_none() && self.size.is_none()
    }
}

/// Shared state for the native taskbar behavior features.
pub struct TaskbarBehaviorEngine {
    backend: Box<dyn BehaviorBackend>,
    auto_hide: Option<AppliedAutoHide>,
    alignment: Option<AppliedRegistry>,
    size: Option<AppliedRegistry>,
}

impl Default for TaskbarBehaviorEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskbarBehaviorEngine {
    /// Construct an engine backed by the native Windows behavior backend.
    pub fn new() -> Self {
        Self::with_backend(super::default_backend())
    }

    /// Construct an engine with an explicit backend, used by tests.
    pub fn with_backend(backend: Box<dyn BehaviorBackend>) -> Self {
        Self {
            backend,
            auto_hide: None,
            alignment: None,
            size: None,
        }
    }

    /// Whether any behavior change is currently applied.
    pub fn is_active(&self) -> bool {
        self.auto_hide.is_some() || self.alignment.is_some() || self.size.is_some()
    }

    /// Enable (`Some(true)`), disable (`Some(false)`), or restore (`None`) auto-hide.
    pub fn set_auto_hide(&mut self, desired: Option<bool>) -> Result<(), BehaviorError> {
        match desired {
            Some(enabled) => {
                let target = AutoHideState::for_auto_hide(enabled);
                if let Some(applied) = self.auto_hide {
                    if applied.applied == target {
                        return Ok(());
                    }
                    if let Err(error) = self.backend.write_auto_hide(target) {
                        if let Err(rollback) = self.backend.write_auto_hide(applied.applied) {
                            return Err(BehaviorError(format!(
                                "{error}; restoring the previous auto-hide state also failed: {rollback}"
                            )));
                        }
                        return Err(BehaviorError(error));
                    }
                    self.auto_hide = Some(AppliedAutoHide {
                        applied: target,
                        ..applied
                    });
                    return Ok(());
                }

                let original = self.backend.read_auto_hide().map_err(BehaviorError)?;
                if let Err(error) = self.backend.write_auto_hide(target) {
                    if let Err(rollback) = self.backend.write_auto_hide(original) {
                        return Err(BehaviorError(format!(
                            "{error}; restoring the original auto-hide state also failed: {rollback}"
                        )));
                    }
                    return Err(BehaviorError(error));
                }
                self.auto_hide = Some(AppliedAutoHide {
                    original,
                    applied: target,
                });
                Ok(())
            }
            None => {
                let Some(applied) = self.auto_hide else {
                    return Ok(());
                };
                if let Err(error) = self.backend.write_auto_hide(applied.original) {
                    return Err(BehaviorError(error));
                }
                self.auto_hide = None;
                Ok(())
            }
        }
    }

    /// Enable (`Some(alignment)`) or restore (`None`) the native taskbar alignment.
    pub fn set_alignment(
        &mut self,
        desired: Option<TaskbarAlignment>,
    ) -> Result<(), BehaviorError> {
        let target = desired.map(TaskbarAlignment::registry_value);
        apply_registry(
            self.backend.as_mut(),
            RegistryValue::Alignment,
            &mut self.alignment,
            target,
        )
    }

    /// Enable (`Some(size)`) or restore (`None`) the native taskbar size.
    pub fn set_size(&mut self, desired: Option<TaskbarSize>) -> Result<(), BehaviorError> {
        let target = desired.map(TaskbarSize::registry_value);
        apply_registry(
            self.backend.as_mut(),
            RegistryValue::Size,
            &mut self.size,
            target,
        )
    }

    /// Capture pending behavior changes, including their captured originals, for recovery.
    pub fn recovery_snapshot(&self) -> BehaviorSnapshot {
        BehaviorSnapshot {
            auto_hide: self.auto_hide,
            alignment: self.alignment,
            size: self.size,
        }
    }

    /// Force recorded originals back into Windows from a fresh engine during crash recovery.
    pub fn restore_from_snapshot(
        &mut self,
        snapshot: &BehaviorSnapshot,
    ) -> Result<(), BehaviorError> {
        if self.auto_hide.is_none() {
            self.auto_hide = snapshot.auto_hide;
        }
        if self.alignment.is_none() {
            self.alignment = snapshot.alignment;
        }
        if self.size.is_none() {
            self.size = snapshot.size;
        }

        let mut errors = Vec::new();
        if let Some(applied) = self.auto_hide {
            match self.backend.write_auto_hide(applied.original) {
                Ok(()) => self.auto_hide = None,
                Err(error) => errors.push(format!("auto-hide: {error}")),
            }
        }
        if let Some(applied) = self.alignment {
            match self
                .backend
                .write_registry(RegistryValue::Alignment, applied.original)
            {
                Ok(()) => self.alignment = None,
                Err(error) => errors.push(format!("alignment: {error}")),
            }
        }
        if let Some(applied) = self.size {
            match self
                .backend
                .write_registry(RegistryValue::Size, applied.original)
            {
                Ok(()) => self.size = None,
                Err(error) => errors.push(format!("size: {error}")),
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(BehaviorError(errors.join("; ")))
        }
    }

    /// Restore every applied behavior change. Tries all of them and reports any failures.
    pub fn restore(&mut self) -> Result<(), BehaviorError> {
        let mut errors = Vec::new();
        if let Err(error) = self.set_auto_hide(None) {
            errors.push(format!("auto-hide: {error}"));
        }
        if let Err(error) = self.set_alignment(None) {
            errors.push(format!("alignment: {error}"));
        }
        if let Err(error) = self.set_size(None) {
            errors.push(format!("size: {error}"));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(BehaviorError(errors.join("; ")))
        }
    }
}

fn apply_registry(
    backend: &mut dyn BehaviorBackend,
    value: RegistryValue,
    state: &mut Option<AppliedRegistry>,
    desired: Option<u32>,
) -> Result<(), BehaviorError> {
    match desired {
        Some(target) => {
            if let Some(applied) = *state {
                if applied.applied == target {
                    return Ok(());
                }
                if let Err(error) = backend.write_registry(value, Some(target)) {
                    if let Err(rollback) = backend.write_registry(value, Some(applied.applied)) {
                        return Err(BehaviorError(format!(
                            "{error}; restoring the previous {} value also failed: {rollback}",
                            value.name()
                        )));
                    }
                    return Err(BehaviorError(error));
                }
                *state = Some(AppliedRegistry {
                    applied: target,
                    ..applied
                });
                return Ok(());
            }

            let original = backend.read_registry(value).map_err(BehaviorError)?;
            if let Err(error) = backend.write_registry(value, Some(target)) {
                if let Err(rollback) = backend.write_registry(value, original) {
                    return Err(BehaviorError(format!(
                        "{error}; restoring the original {} value also failed: {rollback}",
                        value.name()
                    )));
                }
                return Err(BehaviorError(error));
            }
            *state = Some(AppliedRegistry {
                original,
                applied: target,
            });
            Ok(())
        }
        None => {
            let Some(applied) = *state else {
                return Ok(());
            };
            if let Err(error) = backend.write_registry(value, applied.original) {
                return Err(BehaviorError(error));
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
        auto_hide: AutoHideState,
        alignment: Option<u32>,
        size: Option<u32>,
        fail_auto_hide_writes: usize,
        fail_registry_writes: usize,
        calls: Vec<String>,
    }

    struct FakeBackend {
        state: Rc<RefCell<FakeState>>,
    }

    impl BehaviorBackend for FakeBackend {
        fn read_auto_hide(&mut self) -> Result<AutoHideState, String> {
            let mut state = self.state.borrow_mut();
            state.calls.push("read-auto-hide".into());
            Ok(state.auto_hide)
        }

        fn write_auto_hide(&mut self, new_state: AutoHideState) -> Result<(), String> {
            let mut state = self.state.borrow_mut();
            state
                .calls
                .push(format!("write-auto-hide:{}", new_state.flags()));
            if state.fail_auto_hide_writes > 0 {
                state.fail_auto_hide_writes -= 1;
                return Err("simulated auto-hide failure".into());
            }
            state.auto_hide = new_state;
            Ok(())
        }

        fn read_registry(&mut self, value: RegistryValue) -> Result<Option<u32>, String> {
            let mut state = self.state.borrow_mut();
            state.calls.push(format!("read:{}", value.name()));
            Ok(match value {
                RegistryValue::Alignment => state.alignment,
                RegistryValue::Size => state.size,
            })
        }

        fn write_registry(
            &mut self,
            value: RegistryValue,
            data: Option<u32>,
        ) -> Result<(), String> {
            let mut state = self.state.borrow_mut();
            state.calls.push(format!("write:{}:{data:?}", value.name()));
            if state.fail_registry_writes > 0 {
                state.fail_registry_writes -= 1;
                return Err("simulated registry failure".into());
            }
            match value {
                RegistryValue::Alignment => state.alignment = data,
                RegistryValue::Size => state.size = data,
            }
            Ok(())
        }
    }

    fn fake_engine() -> (TaskbarBehaviorEngine, Rc<RefCell<FakeState>>) {
        let state = Rc::new(RefCell::new(FakeState {
            auto_hide: AutoHideState::ALWAYS_ON_TOP,
            alignment: Some(1),
            size: None,
            ..FakeState::default()
        }));
        let engine = TaskbarBehaviorEngine::with_backend(Box::new(FakeBackend {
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
    fn applies_and_restores_original_auto_hide_alignment_and_size() {
        let (mut engine, state) = fake_engine();

        engine.set_auto_hide(Some(true)).expect("auto-hide on");
        engine
            .set_alignment(Some(TaskbarAlignment::Left))
            .expect("align left");
        engine
            .set_size(Some(TaskbarSize::Large))
            .expect("size large");

        assert!(engine.is_active());
        {
            let state = state.borrow();
            assert_eq!(state.auto_hide, AutoHideState::AUTO_HIDE);
            assert_eq!(state.alignment, Some(0));
            assert_eq!(state.size, Some(2));
        }

        engine.restore().expect("restore everything");
        assert!(!engine.is_active());
        {
            let state = state.borrow();
            assert_eq!(state.auto_hide, AutoHideState::ALWAYS_ON_TOP);
            assert_eq!(state.alignment, Some(1));
            assert_eq!(state.size, None);
        }
    }

    #[test]
    fn repeated_identical_apply_does_not_write_again() {
        let (mut engine, state) = fake_engine();
        engine
            .set_alignment(Some(TaskbarAlignment::Center))
            .expect("center");
        let writes_after_enable = state
            .borrow()
            .calls
            .iter()
            .filter(|call| call.starts_with("write:TaskbarAl"))
            .count();
        engine
            .set_alignment(Some(TaskbarAlignment::Center))
            .expect("center again");
        let writes_after_repeat = state
            .borrow()
            .calls
            .iter()
            .filter(|call| call.starts_with("write:TaskbarAl"))
            .count();
        assert_eq!(writes_after_enable, writes_after_repeat);
    }

    #[test]
    fn failed_live_update_rolls_back_to_the_previous_value() {
        let (mut engine, state) = fake_engine();
        engine
            .set_alignment(Some(TaskbarAlignment::Left))
            .expect("align left");
        state.borrow_mut().fail_registry_writes = 1;

        let error = engine
            .set_alignment(Some(TaskbarAlignment::Center))
            .expect_err("write failure must surface");
        assert!(error.to_string().contains("simulated registry failure"));
        assert_eq!(state.borrow().alignment, Some(0));
        assert!(engine.is_active());

        engine
            .set_alignment(None)
            .expect("disable restores original");
        assert_eq!(state.borrow().alignment, Some(1));
        assert!(!engine.is_active());
    }

    #[test]
    fn failed_first_apply_attempts_to_restore_the_original_value() {
        let (mut engine, state) = fake_engine();
        state.borrow_mut().fail_registry_writes = 1;

        let error = engine
            .set_size(Some(TaskbarSize::Small))
            .expect_err("first write fails");
        assert!(error.to_string().contains("simulated registry failure"));
        let calls: Vec<String> = state.borrow().calls.clone();
        assert!(calls.contains(&"write:TaskbarSi:Some(0)".to_owned()));
        assert!(calls.contains(&"write:TaskbarSi:None".to_owned()));
        assert_eq!(state.borrow().size, None);
        assert!(!engine.is_active());
    }

    #[test]
    fn failed_disable_keeps_tracking_so_retry_can_restore() {
        let (mut engine, state) = fake_engine();
        engine.set_auto_hide(Some(true)).expect("auto-hide on");
        state.borrow_mut().fail_auto_hide_writes = 1;

        assert!(engine.set_auto_hide(None).is_err());
        assert!(engine.is_active());
        assert_eq!(state.borrow().auto_hide, AutoHideState::AUTO_HIDE);

        engine.set_auto_hide(None).expect("retry restore");
        assert_eq!(state.borrow().auto_hide, AutoHideState::ALWAYS_ON_TOP);
        assert!(!engine.is_active());
    }

    #[test]
    fn restore_attempts_every_section_even_when_one_fails() {
        let (mut engine, state) = fake_engine();
        engine.set_auto_hide(Some(true)).expect("auto-hide on");
        engine
            .set_alignment(Some(TaskbarAlignment::Left))
            .expect("align left");
        state.borrow_mut().fail_auto_hide_writes = 1;

        let error = engine.restore().expect_err("auto-hide restore failure");
        assert!(error.to_string().contains("auto-hide"));
        assert_eq!(state.borrow().alignment, Some(1));
        assert!(state.borrow().auto_hide == AutoHideState::AUTO_HIDE);
        assert!(engine.is_active());

        engine.restore().expect("second restore completes");
        assert!(!engine.is_active());
    }

    #[test]
    fn snapshot_restores_originals_from_a_fresh_engine() {
        let state = Rc::new(RefCell::new(FakeState {
            auto_hide: AutoHideState::ALWAYS_ON_TOP,
            alignment: Some(1),
            size: None,
            ..FakeState::default()
        }));
        let mut engine = TaskbarBehaviorEngine::with_backend(Box::new(FakeBackend {
            state: Rc::clone(&state),
        }));
        engine.set_auto_hide(Some(true)).expect("auto-hide on");
        engine
            .set_alignment(Some(TaskbarAlignment::Left))
            .expect("align left");
        engine
            .set_size(Some(TaskbarSize::Large))
            .expect("size large");

        let snapshot = engine.recovery_snapshot();
        let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
        let restored: BehaviorSnapshot = serde_json::from_str(&json).expect("parse snapshot");
        assert_eq!(restored, snapshot);

        let mut recovered = TaskbarBehaviorEngine::with_backend(Box::new(FakeBackend {
            state: Rc::clone(&state),
        }));
        recovered
            .restore_from_snapshot(&restored)
            .expect("recover originals");
        assert!(!recovered.is_active());
        {
            let state = state.borrow();
            assert_eq!(state.auto_hide, AutoHideState::ALWAYS_ON_TOP);
            assert_eq!(state.alignment, Some(1));
            assert_eq!(state.size, None);
        }
    }

    #[test]
    fn snapshot_restore_keeps_tracking_on_failure() {
        let (mut engine, state) = fake_engine();
        engine.set_auto_hide(Some(true)).expect("auto-hide on");
        let snapshot = engine.recovery_snapshot();
        state.borrow_mut().fail_auto_hide_writes = 1;

        let mut recovered = TaskbarBehaviorEngine::with_backend(Box::new(FakeBackend {
            state: Rc::clone(&state),
        }));
        let error = recovered
            .restore_from_snapshot(&snapshot)
            .expect_err("simulated failure");
        assert!(error.to_string().contains("auto-hide"));
        assert!(recovered.is_active());
        recovered.restore().expect("retry succeeds");
        assert!(!recovered.is_active());
    }
}
