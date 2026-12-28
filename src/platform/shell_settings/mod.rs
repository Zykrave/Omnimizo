//! Per-user Start menu and File Explorer settings engine.
//!
//! These features change native Windows personalisation values through documented per-user
//! `HKCU` registry values and restore the captured original values on disable, failure, and
//! shutdown. The pure state machine lives in [`engine`], settings and presets in [`settings`],
//! and platform calls in the private `win32` (or `unsupported`) backend.

pub mod settings;

mod engine;
#[cfg(not(windows))]
#[path = "unsupported.rs"]
mod win32;
#[cfg(windows)]
mod win32;

pub use engine::{
    AppliedValue, ShellSetting, ShellSettingsBackend, ShellSettingsEngine, ShellSettingsError,
    ShellSettingsSnapshot,
};
pub use settings::{
    AppTheme, ContextMenuThemeSettings, ExplorerDensity, ExplorerSpacingSettings,
    StartTransparencySettings, context_menu_theme_presets, explorer_spacing_presets,
    start_transparency_presets,
};

pub(super) fn default_backend() -> Box<dyn ShellSettingsBackend> {
    Box::new(win32::Win32Backend)
}
