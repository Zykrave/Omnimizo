//! Shared taskbar appearance state and reconciliation loop.
//!
//! Feature runtimes mutate components here; the engine resolves overlapping settings into
//! one concrete accent policy and window region per native taskbar window and only calls the
//! backend when a window's desired visual state changes.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::style::{
    BackgroundStyle, DynamicConditions, DynamicStyle, FloatingStyle, MonitorOverrides,
    RoundedRegion, resolve_background, rounded_region,
};
use super::tap_client::{TapClient, TapStatus};
use super::win32 as backend;

/// Minimum delay between background polling passes while a feature is active or a
/// restoration is pending.
pub const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Accent flag that enables the gradient colour used by the taskbar background styles.
const ACCENT_FLAG_ENABLE_GRADIENT_COLOR: u32 = 2;

/// Failure reported by the taskbar engine.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TaskbarError {
    /// The native taskbar backend is unavailable or an operating system call failed.
    #[error("taskbar change failed: {0}")]
    Backend(String),
}

/// Concrete accent policy applied to one taskbar window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccentSpec {
    pub(super) state: i32,
    pub(super) flags: u32,
    pub(super) color: u32,
}

impl AccentSpec {
    fn from_style(style: &BackgroundStyle) -> Self {
        Self {
            state: style.accent_state(),
            flags: ACCENT_FLAG_ENABLE_GRADIENT_COLOR,
            color: style.gradient_color(),
        }
    }
}

/// Description of one native taskbar window gathered from the operating system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TaskbarTarget {
    pub(super) hwnd: isize,
    pub(super) pid: u32,
    pub(super) device: String,
    pub(super) primary: bool,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) dpi: u32,
}

/// Identity of a taskbar window, including its owning process so a recycled window handle
/// after an Explorer restart is treated as a new taskbar.
type WindowKey = (isize, u32);

fn window_key(target: &TaskbarTarget) -> WindowKey {
    (target.hwnd, target.pid)
}

/// Last visual state the engine applied to one taskbar window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct AppliedState {
    accent: Option<AccentSpec>,
    region: Option<RoundedRegion>,
}

/// Serialized record of one modified taskbar window for the recovery journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskbarAppliedRecord {
    /// Native taskbar window handle.
    pub hwnd: isize,
    /// Owning process identifier.
    pub pid: u32,
    /// Applied accent policy, if any.
    pub accent: Option<AccentSpec>,
    /// Applied window region, if any.
    pub region: Option<RoundedRegion>,
}

/// Serializable capture of outstanding taskbar appearance changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TaskbarSnapshot {
    /// Windows whose appearance was modified by this session.
    pub applied: Vec<TaskbarAppliedRecord>,
}

impl TaskbarSnapshot {
    /// Whether there are no recorded modifications to restore.
    pub fn is_empty(&self) -> bool {
        self.applied.is_empty()
    }
}

/// Owns the enabled taskbar appearance components and keeps native taskbar windows in sync.
pub struct TaskbarEngine {
    background: Option<BackgroundStyle>,
    floating: Option<FloatingStyle>,
    overrides: Option<MonitorOverrides>,
    dynamic: Option<DynamicStyle>,
    applied: BTreeMap<WindowKey, AppliedState>,
    next_poll: Option<Instant>,
    last_error: Option<String>,
    tap: TapClient,
}

impl Default for TaskbarEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskbarEngine {
    /// Create an idle engine that has not modified any taskbar.
    pub fn new() -> Self {
        Self {
            background: None,
            floating: None,
            overrides: None,
            dynamic: None,
            applied: BTreeMap::new(),
            next_poll: None,
            last_error: None,
            tap: TapClient::new(),
        }
    }

    /// Whether any appearance component is currently active.
    pub fn is_active(&self) -> bool {
        self.background.is_some()
            || self.floating.is_some()
            || self.overrides.is_some()
            || self.dynamic.is_some()
    }

    /// Whether the in-process XAML taskbar TAP should hide Explorer's taskbar background.
    pub fn wants_xaml_tap(&self) -> bool {
        self.background.is_some() || self.overrides.is_some() || self.dynamic.is_some()
    }

    /// Create the shared memory channel used to communicate with the XAML TAP in Explorer.
    pub fn ensure_tap_channel(&mut self) -> Result<(), String> {
        self.tap.ensure_channel()
    }

    /// Record a host-side XAML TAP attach/start error for UI and diagnostics.
    pub fn set_tap_error(&mut self, error: Option<String>) {
        self.tap.set_error(error);
    }

    /// Read live status from the in-process XAML taskbar TAP.
    pub fn tap_status(&self) -> TapStatus {
        self.tap.status()
    }

    /// Ask the XAML TAP to restore original opacities and stop its watcher thread.
    pub fn shutdown_tap(&mut self) {
        self.tap.request_shutdown();
    }

    /// Whether the engine needs periodic polling to recover taskbars or finish a restore.
    pub fn needs_poll(&self) -> bool {
        self.is_active() || !self.applied.is_empty()
    }

    /// Last error reported by a refresh pass, if one is still outstanding.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Set or clear the base background appearance.
    pub fn set_background(&mut self, style: Option<BackgroundStyle>) -> Result<(), TaskbarError> {
        let previous = std::mem::replace(&mut self.background, style);
        self.commit(|engine| engine.background = previous)
    }

    /// Set or clear the floating taskbar shape.
    pub fn set_floating(&mut self, style: Option<FloatingStyle>) -> Result<(), TaskbarError> {
        let previous = std::mem::replace(&mut self.floating, style);
        self.commit(|engine| engine.floating = previous)
    }

    /// Set or clear per-monitor appearance overrides.
    pub fn set_overrides(
        &mut self,
        overrides: Option<MonitorOverrides>,
    ) -> Result<(), TaskbarError> {
        let previous = std::mem::replace(&mut self.overrides, overrides);
        self.commit(|engine| engine.overrides = previous)
    }

    /// Set or clear dynamic appearance rules.
    pub fn set_dynamic(&mut self, style: Option<DynamicStyle>) -> Result<(), TaskbarError> {
        let previous = std::mem::replace(&mut self.dynamic, style);
        self.commit(|engine| engine.dynamic = previous)
    }

    /// Clear every component and restore all taskbars to their original state.
    ///
    /// Used as a shutdown safety net after the feature registry has restored its features.
    pub fn restore(&mut self) -> Result<(), TaskbarError> {
        self.background = None;
        self.floating = None;
        self.overrides = None;
        self.dynamic = None;
        self.tap.set_state(false, false);
        self.refresh(true)
    }

    /// Capture the currently applied appearance changes for crash recovery.
    pub fn recovery_snapshot(&self) -> TaskbarSnapshot {
        TaskbarSnapshot {
            applied: self
                .applied
                .iter()
                .map(|(&(hwnd, pid), state)| TaskbarAppliedRecord {
                    hwnd,
                    pid,
                    accent: state.accent,
                    region: state.region,
                })
                .collect(),
        }
    }

    /// Force previously recorded appearance changes back to the default Windows state.
    ///
    /// Unlike [`Self::restore`], this works on a fresh engine whose in-memory applied map is
    /// empty, so it can be used during crash recovery from the recovery journal.
    pub fn restore_from_snapshot(
        &mut self,
        snapshot: &TaskbarSnapshot,
    ) -> Result<(), TaskbarError> {
        self.background = None;
        self.floating = None;
        self.overrides = None;
        self.dynamic = None;
        self.applied.clear();
        self.next_poll = None;
        if snapshot.is_empty() {
            self.last_error = None;
            return Ok(());
        }

        if let Err(message) = backend::check_available() {
            return Err(self.fail(&message));
        }
        let targets = match backend::list_taskbar_windows() {
            Ok(targets) => targets,
            Err(message) => return Err(self.fail(&message)),
        };
        if targets.is_empty() {
            self.last_error = None;
            return Ok(());
        }

        let mut errors = Vec::new();
        for target in &targets {
            if let Err(error) = backend::apply_accent(target.hwnd, None) {
                errors.push(format!("accent on {}: {error}", target_name(target)));
            }
            if let Err(error) = backend::apply_region(target.hwnd, None) {
                errors.push(format!("shape on {}: {error}", target_name(target)));
            }
        }

        if errors.is_empty() {
            self.last_error = None;
            Ok(())
        } else {
            // Keep the recorded entries so the polling loop keeps retrying the restore.
            self.applied = snapshot
                .applied
                .iter()
                .map(|record| {
                    (
                        (record.hwnd, record.pid),
                        AppliedState {
                            accent: record.accent,
                            region: record.region,
                        },
                    )
                })
                .collect();
            let message = errors.join("; ");
            self.last_error = Some(message.clone());
            Err(TaskbarError::Backend(message))
        }
    }

    /// Periodic maintenance: reapplies after Explorer restarts, monitor changes, and dynamic
    /// condition changes, and retries pending restorations.
    pub fn poll(&mut self) {
        if !self.needs_poll() {
            return;
        }
        let now = Instant::now();
        if self.next_poll.is_some_and(|next_poll| now < next_poll) {
            return;
        }
        let previous_error = self.last_error.clone();
        if let Err(error) = self.refresh(false) {
            let message = error.to_string();
            if previous_error.as_deref() != Some(message.as_str()) {
                tracing::warn!(%message, "taskbar appearance refresh failed");
            } else {
                tracing::debug!(%message, "taskbar appearance refresh still failing");
            }
        }
    }

    fn commit(&mut self, rollback: impl FnOnce(&mut Self)) -> Result<(), TaskbarError> {
        match self.refresh(true) {
            Ok(()) => Ok(()),
            Err(error) => {
                rollback(self);
                match self.refresh(true) {
                    Ok(()) => Err(error),
                    Err(rollback_error) => Err(TaskbarError::Backend(format!(
                        "{error}; restoring the previous taskbar state also failed: {rollback_error}"
                    ))),
                }
            }
        }
    }

    fn refresh(&mut self, require_targets: bool) -> Result<(), TaskbarError> {
        let active = self.is_active();
        let wants_tap = self.wants_xaml_tap();
        self.tap.set_state(wants_tap, wants_tap);
        if !active && self.applied.is_empty() {
            self.last_error = None;
            return Ok(());
        }
        self.next_poll = Some(Instant::now() + POLL_INTERVAL);

        if let Err(message) = backend::check_available() {
            return Err(self.fail(&message));
        }
        let targets = match backend::list_taskbar_windows() {
            Ok(targets) => targets,
            Err(message) => return Err(self.fail(&message)),
        };
        if targets.is_empty() {
            if active && require_targets {
                return Err(self.fail("Windows did not report any taskbar windows to modify"));
            }
            if !active {
                // Every previously touched taskbar is gone, so Windows is already back to its
                // default appearance.
                self.applied.clear();
                self.last_error = None;
            }
            return Ok(());
        }

        let conditions = if active && self.dynamic.is_some() {
            backend::probe_conditions()
        } else {
            DynamicConditions::default()
        };

        let mut next_applied = BTreeMap::new();
        let mut errors = Vec::new();
        for target in &targets {
            let key = window_key(target);
            let previous = self.applied.get(&key).copied().unwrap_or_default();

            let (desired_accent, desired_region) = if active {
                let background = resolve_background(
                    self.background.as_ref(),
                    self.overrides.as_ref(),
                    self.dynamic.as_ref(),
                    &conditions,
                    &target.device,
                    target.primary,
                );
                let accent = background.as_ref().map(AccentSpec::from_style);
                let region = self.floating.as_ref().and_then(|floating| {
                    rounded_region(target.width, target.height, target.dpi, floating)
                });
                (accent, region)
            } else {
                (None, None)
            };

            let mut state = previous;
            let current_accent = if active {
                backend::read_accent(target.hwnd).or(previous.accent)
            } else {
                previous.accent
            };
            if desired_accent != current_accent || desired_accent != previous.accent {
                match backend::apply_accent(target.hwnd, desired_accent) {
                    Ok(()) => state.accent = desired_accent,
                    Err(error) => {
                        errors.push(format!("accent on {}: {error}", target_name(target)));
                    }
                }
            }
            if desired_region != previous.region {
                match backend::apply_region(target.hwnd, desired_region) {
                    Ok(()) => state.region = desired_region,
                    Err(error) => {
                        errors.push(format!("shape on {}: {error}", target_name(target)));
                    }
                }
            }
            next_applied.insert(key, state);
        }
        self.applied = next_applied;

        if errors.is_empty() {
            if !active {
                // All touched taskbars returned to their original appearance; forgetting the
                // clean entries lets the next activation start from a fresh baseline.
                self.applied.clear();
            }
            self.last_error = None;
            Ok(())
        } else {
            let message = errors.join("; ");
            self.last_error = Some(message.clone());
            Err(TaskbarError::Backend(message))
        }
    }

    fn fail(&mut self, message: &str) -> TaskbarError {
        self.last_error = Some(message.to_owned());
        TaskbarError::Backend(message.to_owned())
    }
}

fn target_name(target: &TaskbarTarget) -> String {
    if target.device.is_empty() {
        format!("taskbar 0x{:X}", target.hwnd as usize)
    } else {
        format!("taskbar on {}", target.device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_engine_is_idle_and_poll_is_a_noop() {
        let mut engine = TaskbarEngine::new();
        assert!(!engine.is_active());
        assert!(!engine.needs_poll());
        assert!(engine.last_error().is_none());

        engine.poll();

        assert!(!engine.is_active());
        assert!(!engine.needs_poll());
        assert!(engine.last_error().is_none());
    }

    #[test]
    fn restoring_an_idle_engine_does_not_touch_the_taskbar() {
        let mut engine = TaskbarEngine::default();
        assert!(engine.restore().is_ok());
        assert!(!engine.needs_poll());
        assert!(engine.last_error().is_none());
    }

    #[test]
    fn recovery_snapshot_round_trips_through_json() {
        let mut engine = TaskbarEngine::new();
        engine.applied.insert(
            (0x1234, 99),
            AppliedState {
                accent: Some(AccentSpec {
                    state: 3,
                    flags: 2,
                    color: 0x112233,
                }),
                region: Some(RoundedRegion {
                    left: 4,
                    top: 4,
                    right: 100,
                    bottom: 40,
                    ellipse_width: 16,
                    ellipse_height: 16,
                }),
            },
        );

        let snapshot = engine.recovery_snapshot();
        assert!(!snapshot.is_empty());
        let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
        let restored: TaskbarSnapshot = serde_json::from_str(&json).expect("deserialize snapshot");
        assert_eq!(restored, snapshot);
    }

    #[test]
    fn restoring_an_empty_snapshot_is_a_noop() {
        let mut engine = TaskbarEngine::new();
        engine
            .restore_from_snapshot(&TaskbarSnapshot::default())
            .expect("empty restore");
        assert!(!engine.is_active());
        assert!(!engine.needs_poll());
    }
}
