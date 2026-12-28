//! Windows integration boundaries.
//!
//! All OS-specific detection and modification code lives under this module. UI code must
//! not call Win32 APIs directly. Unsafe FFI is confined to this module tree and to
//! `runtime::instance`; every unsafe block carries a safety comment.

#![allow(unsafe_code)]

pub mod compatibility;
pub mod dialogs;
pub mod helper;
pub mod shell_settings;
pub mod startup;
pub mod taskbar;
pub mod taskbar_behavior;
pub mod tray;
pub mod updater;

pub use compatibility::{
    BUILD_24H2, BUILD_25H2, CompatibilityReport, SupportTier, WindowsVersion, classify,
    detect_compatibility,
};
pub use dialogs::show_error;
pub use tray::{TrayEvents, TrayIcon};
pub use updater::{LatestRelease, UpdateState};
