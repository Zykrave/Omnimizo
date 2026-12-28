//! Out-of-process native taskbar appearance engine.
//!
//! Four appearance features share one [`TaskbarEngine`] so their settings combine into a
//! single resolved style per native taskbar window. The pure style rules and presets live in
//! [`style`]; platform calls are confined to the private `win32` (or `unsupported`) backend.

pub mod style;

mod engine;
mod tap_client;
#[cfg(not(windows))]
#[path = "unsupported.rs"]
mod win32;
#[cfg(windows)]
mod win32;

pub use engine::{
    AccentSpec, POLL_INTERVAL, TaskbarAppliedRecord, TaskbarEngine, TaskbarError, TaskbarSnapshot,
};
pub use style::{
    BackgroundMode, BackgroundStyle, DynamicConditions, DynamicStyle, FloatingStyle,
    MonitorOverrides, RoundedRegion, background_presets, default_background, default_dynamic,
    default_floating, default_monitor_overrides, dynamic_presets, floating_presets,
    monitor_presets, resolve_background, rounded_region,
};
pub use tap_client::{TapStatus, TapStatusKind};
