//! Non-Windows stub backend for Start menu and File Explorer settings.

use super::engine::{ShellSetting, ShellSettingsBackend};

const MESSAGE: &str = "Start menu and File Explorer settings are only available on Windows 11";

pub(super) struct Win32Backend;

impl ShellSettingsBackend for Win32Backend {
    fn read(&mut self, _setting: ShellSetting) -> Result<Option<u32>, String> {
        Err(MESSAGE.into())
    }

    fn write(&mut self, _setting: ShellSetting, _data: Option<u32>) -> Result<(), String> {
        Err(MESSAGE.into())
    }
}
