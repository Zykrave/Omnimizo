//! Omnimizo's own in-process helper DLL.
//!
//! The helper is embedded into the Omnimizo executable at build time and loaded into Explorer
//! only by opt-in, compatibility-gated features. It has no third-party dependencies and keeps
//! its exported ABI deliberately small:
//!
//! * `OmnimizoHelperAbiVersion` reports the helper ABI version.
//! * `OmnimizoHelperProbe` fills a [`HelperProbe`] structure with the loaded process id and
//!   ABI version so the injecting process can verify that the helper is alive and compatible.
//! * `OmnimizoStartXamlTap` / `OmnimizoStopXamlTap` / `DllGetClassObject` / `DllCanUnloadNow`
//!   attach to Explorer's XAML visual tree (`InitializeXamlDiagnosticsEx`) to hide the opaque
//!   Windows 11 `BackgroundFill` and `BackgroundStroke` layers while Omnimizo is active and
//!   restore their original opacity on disable, shutdown, or host exit.
//!
//! Loading and unloading are controlled from the Omnimizo process (`LoadLibraryW` and
//! `FreeLibrary` run through remote threads), so the helper never installs anything permanent
//! and performs no work in `DllMain`.

use core::ffi::c_void;

pub mod tap_ipc;

#[cfg(windows)]
pub mod tap;

/// Helper ABI version understood by this build. Must match the host crate constant.
pub const ABI_VERSION: u32 = 1;

/// Result of an in-process helper probe. Layout is shared by C-style copy, so only fixed-size
/// integer fields are allowed here.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HelperProbe {
    /// Helper ABI version implemented by the loaded DLL.
    pub abi_version: u32,
    /// Process id of the hosting process (Explorer).
    pub process_id: u32,
    /// Reserved for capability flags; currently always zero.
    pub flags: u32,
    /// Reserved for future extensions; currently always zero.
    pub reserved: u32,
}

/// Report the helper ABI version implemented by this DLL.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn OmnimizoHelperAbiVersion() -> u32 {
    ABI_VERSION
}

/// Fill `out` with the helper ABI version and the hosting process id.
///
/// Returns `1` on success and `0` when `out` is null.
///
/// # Safety
///
/// `out` must be a valid, writable pointer to a [`HelperProbe`] in the calling process.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn OmnimizoHelperProbe(out: *mut HelperProbe) -> i32 {
    if out.is_null() {
        return 0;
    }
    let probe = HelperProbe {
        abi_version: ABI_VERSION,
        process_id: std::process::id(),
        flags: 0,
        reserved: 0,
    };
    // SAFETY: the caller guarantees `out` points to writable memory for one HelperProbe.
    unsafe {
        out.write(probe);
    }
    1
}

/// Standard Windows DLL entry point. The helper does no work on attach or detach; all
/// behaviour is driven by explicit exported calls.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn DllMain(
    _instance: *mut c_void,
    _reason: u32,
    _reserved: *mut c_void,
) -> i32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_reports_abi_and_process_id() {
        let mut probe = HelperProbe::default();
        // SAFETY: `probe` is a valid stack allocation for one HelperProbe.
        let result = unsafe { OmnimizoHelperProbe(&mut probe) };
        assert_eq!(result, 1);
        assert_eq!(probe.abi_version, ABI_VERSION);
        assert_eq!(probe.process_id, std::process::id());
        assert_eq!(probe.flags, 0);
    }

    #[test]
    fn probe_rejects_null_output() {
        // SAFETY: a null pointer is explicitly rejected without being dereferenced.
        let result = unsafe { OmnimizoHelperProbe(core::ptr::null_mut()) };
        assert_eq!(result, 0);
    }
}
