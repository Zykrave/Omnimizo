//! Fallback taskbar backend for non-Windows builds.
//!
//! Shell modifications are only available on Windows, so every operation reports a clear
//! error instead of pretending to work.

use super::engine::{AccentSpec, TaskbarTarget};
use super::style::{DynamicConditions, RoundedRegion};

const UNAVAILABLE: &str = "taskbar appearance requires Windows 11 x64";

pub(super) fn check_available() -> Result<(), String> {
    Err(UNAVAILABLE.to_owned())
}

pub(super) fn list_taskbar_windows() -> Result<Vec<TaskbarTarget>, String> {
    Err(UNAVAILABLE.to_owned())
}

pub(super) fn probe_conditions() -> DynamicConditions {
    DynamicConditions::default()
}

pub(super) fn read_accent(_hwnd: isize) -> Option<AccentSpec> {
    None
}

pub(super) fn apply_accent(_hwnd: isize, _accent: Option<AccentSpec>) -> Result<(), String> {
    Err(UNAVAILABLE.to_owned())
}

pub(super) fn apply_region(_hwnd: isize, _region: Option<RoundedRegion>) -> Result<(), String> {
    Err(UNAVAILABLE.to_owned())
}
