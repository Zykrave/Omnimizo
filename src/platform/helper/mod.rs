//! Embedded in-process helper management.
//!
//! Omnimizo builds its own helper DLL (`crates/omnimizo-helper`) and embeds the binary in the
//! main executable. Features that need code inside Explorer can ask [`HelperManager`] to load
//! the helper on demand and unload it again when they are disabled. Loading is opt-in,
//! compatibility-gated by the calling feature, and tracked so shutdown can always unload it.

use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::runtime::AppPaths;

mod pe;

#[cfg(not(windows))]
#[path = "unsupported.rs"]
mod win32;
#[cfg(windows)]
mod win32;

pub use pe::exported_function_rva;

/// Helper ABI version that this build of Omnimizo understands.
pub const HELPER_ABI_VERSION: u32 = 1;

/// The helper DLL embedded at build time. Empty when the helper was not built first.
const EMBEDDED_DLL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/omnimizo_helper.dll"));

/// Result of an in-process helper probe. Mirrors the helper crate's `HelperProbe`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HelperProbe {
    /// Helper ABI version implemented by the loaded DLL.
    pub abi_version: u32,
    /// Process id of the hosting process (Explorer).
    pub process_id: u32,
    /// Reserved capability flags; currently zero.
    pub flags: u32,
    /// Reserved for future extensions; currently zero.
    pub reserved: u32,
}

/// Static information about the embedded helper shown in diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelperInfo {
    /// Whether a helper DLL is embedded in this executable.
    pub embedded: bool,
    /// Size of the embedded helper DLL in bytes.
    pub size: usize,
    /// Helper ABI version compiled into the app.
    pub abi_version: u32,
}

/// Failures reported while preparing, loading, or unloading the helper.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HelperError {
    /// The executable was built without the embedded helper DLL.
    #[error(
        "the in-process helper DLL is not embedded in this build; build omnimizo-helper before building Omnimizo"
    )]
    NotEmbedded,

    /// The DLL could not be written to its per-user staging directory.
    #[error("could not prepare the helper DLL: {0}")]
    Prepare(String),

    /// Loading into Explorer or probing the loaded helper failed.
    #[error("helper injection failed: {0}")]
    Inject(String),
}

/// Describe the helper embedded in this build without loading it anywhere.
pub fn embedded_info() -> HelperInfo {
    HelperInfo {
        embedded: !EMBEDDED_DLL.is_empty(),
        size: EMBEDDED_DLL.len(),
        abi_version: HELPER_ABI_VERSION,
    }
}

fn helper_file_name() -> String {
    format!("omnimizo_helper_v{HELPER_ABI_VERSION}.dll")
}

fn prepare_dll(local_dir: &Path, dll: &[u8]) -> Result<PathBuf, HelperError> {
    let directory = local_dir.join("helper");
    fs::create_dir_all(&directory).map_err(|error| HelperError::Prepare(error.to_string()))?;
    let path = directory.join(helper_file_name());
    if fs::read(&path).is_ok_and(|existing| existing == dll) {
        return Ok(path);
    }
    fs::write(&path, dll).map_err(|error| HelperError::Prepare(error.to_string()))?;
    Ok(path)
}

#[derive(Clone, Copy)]
struct ActiveHelper {
    pid: u32,
    module_base: usize,
    probe_rva: u32,
}

/// Owns the optional helper loaded into the current Explorer process.
///
/// The manager never loads the helper on its own. A helper-backed feature must explicitly call
/// [`HelperManager::probe_explorer`], and [`HelperManager::unload`] (also attempted on drop)
/// removes it again.
pub struct HelperManager {
    active: Option<ActiveHelper>,
    tap_active_pid: Option<u32>,
}

impl Default for HelperManager {
    fn default() -> Self {
        Self::new()
    }
}

impl HelperManager {
    /// Construct an idle helper manager that has not touched Explorer.
    pub fn new() -> Self {
        Self {
            active: None,
            tap_active_pid: None,
        }
    }

    /// Static information about the embedded helper.
    pub fn info(&self) -> HelperInfo {
        embedded_info()
    }

    /// Process id of Explorer when the helper is currently loaded, if any.
    pub fn active_process(&self) -> Option<u32> {
        self.active.as_ref().map(|active| active.pid)
    }

    /// Load the embedded helper into the current Explorer process if needed and probe it.
    ///
    /// Calling this repeatedly reuses the already loaded helper when it still responds. If
    /// Explorer restarted in the meantime, the dead handle is discarded and the helper is
    /// loaded into the new Explorer process.
    pub fn probe_explorer(&mut self, paths: &AppPaths) -> Result<HelperProbe, HelperError> {
        if let Some(active) = self.active {
            if let Ok(probe) = win32::call_probe(active.pid, active.module_base, active.probe_rva)
                && probe.abi_version == HELPER_ABI_VERSION
                && probe.process_id == active.pid
            {
                return Ok(probe);
            }
            self.active = None;
        }

        if EMBEDDED_DLL.is_empty() {
            return Err(HelperError::NotEmbedded);
        }
        let probe_rva =
            exported_function_rva(EMBEDDED_DLL, "OmnimizoHelperProbe").ok_or_else(|| {
                HelperError::Inject(
                    "the embedded helper DLL does not export OmnimizoHelperProbe".into(),
                )
            })?;
        let dll_path = prepare_dll(paths.local_dir(), EMBEDDED_DLL)?;
        let module_name = helper_file_name();
        let (probe, active) = win32::inject_and_probe(&dll_path, &module_name, probe_rva)
            .map_err(HelperError::Inject)?;
        if probe.abi_version != HELPER_ABI_VERSION || probe.process_id != active.pid {
            let _ = win32::unload(active.pid, active.module_base);
            return Err(HelperError::Inject(format!(
                "the helper reported ABI version {} for process {} but ABI {} for process {} was expected",
                probe.abi_version, probe.process_id, HELPER_ABI_VERSION, active.pid
            )));
        }
        self.active = Some(active);
        Ok(probe)
    }

    /// Ensure the helper is injected into the current Explorer process and its XAML taskbar
    /// TAP is started.
    ///
    /// Safe to call repeatedly: if Explorer has not restarted and the TAP is already running
    /// for that process, this is a cheap no-op.
    pub fn ensure_xaml_tap(&mut self, paths: &AppPaths) -> Result<(), HelperError> {
        let current_pid = win32::current_explorer_pid().map_err(HelperError::Inject)?;
        if self.tap_active_pid == Some(current_pid)
            && self.active.is_some_and(|active| active.pid == current_pid)
        {
            return Ok(());
        }
        // Explorer restarted or TAP not yet attached.
        if self.active.is_some_and(|active| active.pid != current_pid) {
            self.active = None;
            self.tap_active_pid = None;
        }
        self.probe_explorer(paths)?;
        let active = self.active.ok_or_else(|| {
            HelperError::Inject("helper failed to stay active after probing Explorer".into())
        })?;
        let start_rva =
            exported_function_rva(EMBEDDED_DLL, "OmnimizoStartXamlTap").ok_or_else(|| {
                HelperError::Inject(
                    "the embedded helper DLL does not export OmnimizoStartXamlTap".into(),
                )
            })?;
        let result = win32::call_export_void(
            active.pid,
            active.module_base,
            start_rva,
            "OmnimizoStartXamlTap",
        )
        .map_err(HelperError::Inject)?;
        if result != 1 {
            return Err(HelperError::Inject(
                "OmnimizoStartXamlTap reported failure (see diagnostics for HRESULT)".into(),
            ));
        }
        self.tap_active_pid = Some(active.pid);
        Ok(())
    }

    /// Ask the helper inside Explorer to restore original XAML opacities and stop its watcher.
    pub fn stop_xaml_tap(&mut self) -> Result<(), HelperError> {
        let Some(active) = self.active else {
            self.tap_active_pid = None;
            return Ok(());
        };
        if self.tap_active_pid.is_none() {
            return Ok(());
        }
        let Some(stop_rva) = exported_function_rva(EMBEDDED_DLL, "OmnimizoStopXamlTap") else {
            self.tap_active_pid = None;
            return Ok(());
        };
        let result = win32::call_export_void(
            active.pid,
            active.module_base,
            stop_rva,
            "OmnimizoStopXamlTap",
        );
        self.tap_active_pid = None;
        result.map(|_| ()).map_err(HelperError::Inject)
    }

    /// Unload the helper from Explorer if it is loaded.
    ///
    /// Safe to call when nothing is loaded. If the XAML Diagnostics TAP was registered inside
    /// Explorer, we restore original XAML opacities and stop the watcher without calling
    /// `FreeLibrary` because XAML Diagnostics keeps the TAP module referenced for the life
    /// of that Explorer process.
    pub fn unload(&mut self) -> Result<(), HelperError> {
        if self.tap_active_pid.is_some() {
            let result = self.stop_xaml_tap();
            self.active = None;
            return result;
        }
        let Some(active) = self.active.take() else {
            return Ok(());
        };
        match win32::unload(active.pid, active.module_base) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.active = Some(active);
                Err(HelperError::Inject(error))
            }
        }
    }
}

impl Drop for HelperManager {
    fn drop(&mut self) {
        if self.tap_active_pid.is_some() {
            let _ = self.stop_xaml_tap();
            self.active = None;
            return;
        }
        if let Some(active) = self.active.take() {
            let _ = win32::unload(active.pid, active.module_base);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "omnimizo-helper-test-{label}-{}-{nanos}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn helper_file_name_is_versioned() {
        assert!(helper_file_name().starts_with("omnimizo_helper_v"));
        assert!(helper_file_name().ends_with(".dll"));
    }

    #[test]
    fn prepare_dll_writes_and_reuses_the_staging_copy() {
        let dir = TempDir::new("prepare");
        let path = prepare_dll(&dir.0, b"MZ-staging-test").expect("prepare helper");
        assert_eq!(path, dir.0.join("helper").join(helper_file_name()));
        assert_eq!(
            fs::read(&path).expect("read staged helper"),
            b"MZ-staging-test"
        );

        let again = prepare_dll(&dir.0, b"MZ-staging-test").expect("reuse staged helper");
        assert_eq!(again, path);
        assert_eq!(
            fs::read(&again).expect("read staged helper"),
            b"MZ-staging-test"
        );
    }

    #[test]
    fn fresh_manager_is_idle() {
        let mut manager = HelperManager::new();
        assert!(manager.active_process().is_none());
        assert_eq!(manager.info().abi_version, HELPER_ABI_VERSION);
        manager.unload().expect("nothing to unload");
    }

    #[test]
    fn embedded_helper_is_present_and_exports_probe() {
        let info = embedded_info();
        #[cfg(windows)]
        {
            assert!(
                info.embedded,
                "build omnimizo-helper before building Omnimizo"
            );
            assert!(info.size > 0);
            assert_eq!(info.abi_version, HELPER_ABI_VERSION);
            assert!(exported_function_rva(EMBEDDED_DLL, "OmnimizoHelperProbe").is_some());
            assert!(exported_function_rva(EMBEDDED_DLL, "OmnimizoHelperAbiVersion").is_some());
            assert!(exported_function_rva(EMBEDDED_DLL, "OmnimizoStartXamlTap").is_some());
            assert!(exported_function_rva(EMBEDDED_DLL, "OmnimizoStopXamlTap").is_some());
            assert!(exported_function_rva(EMBEDDED_DLL, "DllGetClassObject").is_some());
            assert!(exported_function_rva(EMBEDDED_DLL, "OmnimizoHelperMissing").is_none());
        }
        #[cfg(not(windows))]
        {
            assert!(!info.embedded);
            assert_eq!(info.size, 0);
        }
    }
}
