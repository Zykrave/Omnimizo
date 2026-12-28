//! Shared memory layout between Omnimizo and the in-process XAML taskbar TAP.
//!
//! This module is intentionally dependency-free and `#[repr(C)]` so both crates agree on the
//! exact layout of the named file mapping `Local\OmnimizoTaskbarTapState`.

use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64};

/// Magic bytes identifying an initialized Omnimizo TAP shared state block (`"OMTP"`).
pub const TAP_STATE_MAGIC: u32 = 0x4F4D_5450;

/// Version of the shared memory layout.
pub const TAP_STATE_VERSION: u32 = 1;

/// Named file mapping used for host <-> helper state synchronization.
pub const TAP_STATE_MAPPING_NAME: &str = "Local\\OmnimizoTaskbarTapState";

/// Named auto-reset event signaled when the host updates desired TAP state.
pub const TAP_STATE_EVENT_NAME: &str = "Local\\OmnimizoTaskbarTapEvent";

/// Status reported by the helper inside Explorer.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapStatusCode {
    /// Helper TAP has not been started.
    Idle = 0,
    /// `InitializeXamlDiagnosticsEx` is running or waiting for the visual tree.
    Initializing = 1,
    /// Attached to XAML Diagnostics and watching the taskbar visual tree.
    Active = 2,
    /// Attachment or visual-tree operation failed; see `last_hresult`.
    Error = 3,
}

impl TapStatusCode {
    /// Convert a raw atomic integer into a typed status code.
    pub fn from_raw(value: u32) -> Self {
        match value {
            1 => Self::Initializing,
            2 => Self::Active,
            3 => Self::Error,
            _ => Self::Idle,
        }
    }
}

/// Lock-free shared control block mapped by both Omnimizo and `omnimizo_helper.dll`.
#[repr(C)]
pub struct TapSharedState {
    /// Must equal [`TAP_STATE_MAGIC`].
    pub magic: AtomicU32,
    /// Must equal [`TAP_STATE_VERSION`].
    pub version: AtomicU32,
    /// Written by host: `1` hides XAML taskbar background fill; `0` restores originals.
    pub enabled: AtomicU32,
    /// Written by host: `1` hides the 1px top border (`BackgroundStroke`); `0` restores it.
    pub hide_stroke: AtomicU32,
    /// Written by host: `1` asks the TAP watcher to restore originals and stop.
    pub shutdown: AtomicU32,
    /// Written by host: Omnimizo process ID so the helper auto-restores if the host dies.
    pub host_pid: AtomicU32,
    /// Written by helper: [`TapStatusCode`] as `u32`.
    pub status: AtomicU32,
    /// Written by helper: number of tracked taskbar background/stroke elements.
    pub elements_found: AtomicU32,
    /// Written by helper: last HRESULT returned by XAML Diagnostics or UIElement calls.
    pub last_hresult: AtomicI32,
    /// Reserved for future flags.
    pub reserved: AtomicU32,
    /// Written by host: monotonically increasing revision bumped on every state change.
    pub revision: AtomicU64,
    /// Written by helper: latest revision applied on the XAML UI thread.
    pub applied_revision: AtomicU64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_state_layout_is_aligned_and_compact() {
        assert_eq!(core::mem::align_of::<TapSharedState>(), 8);
        assert_eq!(core::mem::size_of::<TapSharedState>(), 56);
    }

    #[test]
    fn status_code_round_trips() {
        assert_eq!(TapStatusCode::from_raw(0), TapStatusCode::Idle);
        assert_eq!(TapStatusCode::from_raw(1), TapStatusCode::Initializing);
        assert_eq!(TapStatusCode::from_raw(2), TapStatusCode::Active);
        assert_eq!(TapStatusCode::from_raw(3), TapStatusCode::Error);
        assert_eq!(TapStatusCode::from_raw(99), TapStatusCode::Idle);
    }
}
