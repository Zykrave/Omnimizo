//! Host-side shared memory client for Omnimizo's in-process XAML taskbar TAP.
//!
//! Matches the `#[repr(C)]` layout in `crates/omnimizo-helper/src/tap_ipc.rs`.

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64};

/// Magic value identifying an initialized Omnimizo TAP shared state block (`"OMTP"`).
pub const TAP_STATE_MAGIC: u32 = 0x4F4D_5450;

/// Layout version of the shared state block.
pub const TAP_STATE_VERSION: u32 = 1;

/// High-level state of the in-process XAML taskbar hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TapStatusKind {
    /// Not attached (no taskbar background feature active, or not supported).
    #[default]
    Idle,
    /// Attaching to Explorer's XAML visual tree.
    Initializing,
    /// Attached and actively updating `BackgroundFill` / `BackgroundStroke`.
    Active,
    /// Attachment or visual-tree operation failed.
    Error,
}

impl TapStatusKind {
    /// Short display label for the UI and diagnostics.
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Initializing => "Initializing",
            Self::Active => "Active",
            Self::Error => "Error",
        }
    }

    #[cfg(windows)]
    fn from_raw(value: u32) -> Self {
        match value {
            1 => Self::Initializing,
            2 => Self::Active,
            3 => Self::Error,
            _ => Self::Idle,
        }
    }
}

/// Live telemetry snapshot for the in-process XAML taskbar TAP.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TapStatus {
    /// Current state of the XAML hook.
    pub kind: TapStatusKind,
    /// Number of tracked taskbar background/border elements inside Explorer.
    pub elements_found: u32,
    /// Last HRESULT recorded by the helper inside Explorer.
    pub last_hresult: i32,
    /// Optional host-side error message (e.g. injection failed).
    pub error: Option<String>,
}

/// Exact mirror of `omnimizo_helper::tap_ipc::TapSharedState`.
#[repr(C)]
#[allow(dead_code)]
struct TapSharedState {
    magic: AtomicU32,
    version: AtomicU32,
    enabled: AtomicU32,
    hide_stroke: AtomicU32,
    shutdown: AtomicU32,
    host_pid: AtomicU32,
    status: AtomicU32,
    elements_found: AtomicU32,
    last_hresult: AtomicI32,
    reserved: AtomicU32,
    revision: AtomicU64,
    applied_revision: AtomicU64,
}

/// Owns the host's handle to the named shared memory block and wakeup event.
pub struct TapClient {
    #[cfg(windows)]
    inner: Option<win32::SharedChannel>,
    last_error: Option<String>,
    enabled: bool,
    hide_stroke: bool,
}

impl Default for TapClient {
    fn default() -> Self {
        Self::new()
    }
}

impl TapClient {
    /// Create a lazy client that allocates the shared memory block on first use.
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            inner: None,
            last_error: None,
            enabled: false,
            hide_stroke: true,
        }
    }

    /// Record a host-side attachment error to show in UI and diagnostics.
    pub fn set_error(&mut self, error: Option<String>) {
        self.last_error = error;
    }

    /// Update desired XAML transparency state and wake the helper inside Explorer.
    pub fn set_state(&mut self, enabled: bool, hide_stroke: bool) {
        self.enabled = enabled;
        self.hide_stroke = hide_stroke;
        #[cfg(windows)]
        {
            if enabled && self.inner.is_none() {
                match win32::SharedChannel::create() {
                    Ok(channel) => self.inner = Some(channel),
                    Err(error) => {
                        self.last_error = Some(error);
                        return;
                    }
                }
            }
            if let Some(channel) = self.inner.as_ref() {
                channel.write(enabled, hide_stroke, false);
            }
        }
    }

    /// Ensure the shared control block exists before launching the helper in Explorer.
    pub fn ensure_channel(&mut self) -> Result<(), String> {
        #[cfg(windows)]
        {
            if self.inner.is_none() {
                self.inner = Some(win32::SharedChannel::create()?);
            }
            if let Some(channel) = self.inner.as_ref() {
                channel.write(self.enabled, self.hide_stroke, false);
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            Err("XAML taskbar hook requires Windows 11 x64".into())
        }
    }

    /// Ask the helper to restore original XAML opacities and exit its watcher loop.
    pub fn request_shutdown(&mut self) {
        self.enabled = false;
        #[cfg(windows)]
        if let Some(channel) = self.inner.as_ref() {
            channel.write(false, false, true);
        }
    }

    /// Read live telemetry published by the helper inside Explorer.
    pub fn status(&self) -> TapStatus {
        #[cfg(windows)]
        {
            if let Some(channel) = self.inner.as_ref() {
                let mut status = channel.read_status();
                if status.error.is_none() {
                    status.error = self.last_error.clone();
                }
                return status;
            }
        }
        TapStatus {
            kind: if self.last_error.is_some() {
                TapStatusKind::Error
            } else {
                TapStatusKind::Idle
            },
            elements_found: 0,
            last_hresult: 0,
            error: self.last_error.clone(),
        }
    }
}

#[cfg(windows)]
mod win32 {
    use std::mem::size_of;
    use std::sync::atomic::Ordering;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        PAGE_READWRITE, UnmapViewOfFile,
    };
    use windows::Win32::System::Threading::{CreateEventW, SetEvent};
    use windows::core::w;

    use super::{TAP_STATE_MAGIC, TAP_STATE_VERSION, TapSharedState, TapStatus, TapStatusKind};

    pub(super) struct SharedChannel {
        mapping: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        event: HANDLE,
    }

    // SAFETY: `SharedChannel` owns unique Win32 kernel handles and a mapped atomic struct;
    // all cross-thread/process accesses go through atomic operations.
    unsafe impl Send for SharedChannel {}

    impl SharedChannel {
        pub(super) fn create() -> Result<Self, String> {
            let size = size_of::<TapSharedState>() as u32;
            // SAFETY: Creates a pagefile-backed named shared mapping for the current session.
            let mapping = unsafe {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    None,
                    PAGE_READWRITE,
                    0,
                    size,
                    w!("Local\\OmnimizoTaskbarTapState"),
                )
            }
            .map_err(|error| format!("could not create XAML TAP shared state: {error}"))?;

            // SAFETY: `mapping` is valid for at least `size` bytes.
            let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size as usize) };
            if view.Value.is_null() {
                // SAFETY: Close mapping handle on error.
                unsafe {
                    let _ = CloseHandle(mapping);
                }
                return Err("could not map XAML TAP shared state".into());
            }

            // SAFETY: `view.Value` points to `size_of::<TapSharedState>()` writable bytes.
            unsafe {
                let state = &*(view.Value.cast::<TapSharedState>());
                state.magic.store(TAP_STATE_MAGIC, Ordering::Release);
                state.version.store(TAP_STATE_VERSION, Ordering::Release);
                state.enabled.store(0, Ordering::Release);
                state.hide_stroke.store(1, Ordering::Release);
                state.shutdown.store(0, Ordering::Release);
                state.host_pid.store(std::process::id(), Ordering::Release);
                state.status.store(0, Ordering::Release);
                state.elements_found.store(0, Ordering::Release);
                state.last_hresult.store(0, Ordering::Release);
                state.reserved.store(0, Ordering::Release);
                state.revision.store(1, Ordering::Release);
                state.applied_revision.store(0, Ordering::Release);
            }

            // SAFETY: Creates an auto-reset event for waking the helper watcher thread.
            let event =
                unsafe { CreateEventW(None, false, false, w!("Local\\OmnimizoTaskbarTapEvent")) }
                    .unwrap_or(HANDLE::default());

            Ok(Self {
                mapping,
                view,
                event,
            })
        }

        pub(super) fn write(&self, enabled: bool, hide_stroke: bool, shutdown: bool) {
            // SAFETY: `self.view` stays mapped for the lifetime of `self`.
            let state = unsafe { &*(self.view.Value.cast::<TapSharedState>()) };
            state.magic.store(TAP_STATE_MAGIC, Ordering::Release);
            state.version.store(TAP_STATE_VERSION, Ordering::Release);
            state.host_pid.store(std::process::id(), Ordering::Release);
            state.enabled.store(u32::from(enabled), Ordering::Release);
            state
                .hide_stroke
                .store(u32::from(hide_stroke), Ordering::Release);
            state.shutdown.store(u32::from(shutdown), Ordering::Release);
            state.revision.fetch_add(1, Ordering::AcqRel);
            if !self.event.is_invalid() && !self.event.0.is_null() {
                // SAFETY: `self.event` is a valid event handle owned by `self`.
                unsafe {
                    let _ = SetEvent(self.event);
                }
            }
        }

        pub(super) fn read_status(&self) -> TapStatus {
            // SAFETY: `self.view` stays mapped for the lifetime of `self`.
            let state = unsafe { &*(self.view.Value.cast::<TapSharedState>()) };
            let raw_status = state.status.load(Ordering::Acquire);
            let elements_found = state.elements_found.load(Ordering::Acquire);
            let last_hresult = state.last_hresult.load(Ordering::Acquire);
            let kind = TapStatusKind::from_raw(raw_status);
            let error = if kind == TapStatusKind::Error {
                Some(format!(
                    "XAML Diagnostics reported HRESULT 0x{:08X}",
                    last_hresult as u32
                ))
            } else {
                None
            };
            TapStatus {
                kind,
                elements_found,
                last_hresult,
                error,
            }
        }
    }

    impl Drop for SharedChannel {
        fn drop(&mut self) {
            // SAFETY: Handles and mapped view belong to `self` and are closed once.
            unsafe {
                if !self.event.is_invalid() && !self.event.0.is_null() {
                    let _ = CloseHandle(self.event);
                }
                if !self.view.Value.is_null() {
                    let _ = UnmapViewOfFile(self.view);
                }
                if !self.mapping.is_invalid() && !self.mapping.0.is_null() {
                    let _ = CloseHandle(self.mapping);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_state_matches_helper_layout() {
        assert_eq!(std::mem::align_of::<TapSharedState>(), 8);
        assert_eq!(std::mem::size_of::<TapSharedState>(), 56);
    }

    #[test]
    fn fresh_client_reports_idle() {
        let client = TapClient::new();
        let status = client.status();
        assert_eq!(status.kind, TapStatusKind::Idle);
        assert_eq!(status.elements_found, 0);
        assert!(status.error.is_none());
    }
}
