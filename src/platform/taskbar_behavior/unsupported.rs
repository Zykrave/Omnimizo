//! Non-Windows stub backend for native taskbar behavior features.

use super::engine::{AutoHideState, BehaviorBackend, RegistryValue};

const MESSAGE: &str = "native taskbar behavior is only available on Windows 11";

pub(super) struct Win32Backend;

impl BehaviorBackend for Win32Backend {
    fn read_auto_hide(&mut self) -> Result<AutoHideState, String> {
        Err(MESSAGE.into())
    }

    fn write_auto_hide(&mut self, _state: AutoHideState) -> Result<(), String> {
        Err(MESSAGE.into())
    }

    fn read_registry(&mut self, _value: RegistryValue) -> Result<Option<u32>, String> {
        Err(MESSAGE.into())
    }

    fn write_registry(&mut self, _value: RegistryValue, _data: Option<u32>) -> Result<(), String> {
        Err(MESSAGE.into())
    }
}
