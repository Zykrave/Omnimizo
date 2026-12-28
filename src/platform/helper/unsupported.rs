//! Non-Windows stubs for the in-process helper backend.

use std::path::Path;

use super::{ActiveHelper, HelperProbe};

const MESSAGE: &str = "the in-process helper is only available on Windows 11";

pub(super) fn inject_and_probe(
    _dll_path: &Path,
    _module_name: &str,
    _probe_rva: u32,
) -> Result<(HelperProbe, ActiveHelper), String> {
    Err(MESSAGE.into())
}

pub(super) fn call_probe(
    _pid: u32,
    _module_base: usize,
    _probe_rva: u32,
) -> Result<HelperProbe, String> {
    Err(MESSAGE.into())
}

pub(super) fn unload(_pid: u32, _module_base: usize) -> Result<(), String> {
    Err(MESSAGE.into())
}

pub(super) fn call_export_void(
    _pid: u32,
    _module_base: usize,
    _export_rva: u32,
    _label: &str,
) -> Result<u32, String> {
    Err(MESSAGE.into())
}

pub(super) fn current_explorer_pid() -> Result<u32, String> {
    Err(MESSAGE.into())
}
