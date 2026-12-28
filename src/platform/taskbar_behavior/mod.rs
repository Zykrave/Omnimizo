//! Native taskbar behavior engine and typed settings.
//!
//! Auto-hide, alignment, and size are applied to the real Windows taskbar through documented
//! per-user mechanisms and restored to the state captured before the feature was enabled. The
//! pure state machine lives in [`engine`], settings and presets in [`settings`], and platform
//! calls in the private `win32` (or `unsupported`) backend.

pub mod settings;

mod engine;
#[cfg(not(windows))]
#[path = "unsupported.rs"]
mod win32;
#[cfg(windows)]
mod win32;

pub use engine::{
    AppliedAutoHide, AppliedRegistry, AutoHideState, BehaviorBackend, BehaviorError,
    BehaviorSnapshot, RegistryValue, TaskbarBehaviorEngine,
};
pub use settings::{
    AlignmentSettings, AutoHideSettings, SizeSettings, TaskbarAlignment, TaskbarSize,
    alignment_presets, auto_hide_presets, size_presets,
};

pub(super) fn default_backend() -> Box<dyn BehaviorBackend> {
    Box::new(win32::Win32Backend)
}
