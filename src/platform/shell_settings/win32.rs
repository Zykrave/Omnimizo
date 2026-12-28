//! Win32 backend for Start menu and File Explorer settings.
//!
//! All three settings are per-user DWORD values under `HKCU`, so no administrator rights
//! are required and the original value can be captured and restored exactly:
//!
//! * `EnableTransparency` under `...\Themes\Personalize` turns Windows transparency effects
//!   (including the native Start menu background) on or off.
//! * `AppsUseLightTheme` under the same key selects dark (`0`) or light (`1`) application
//!   mode, which native Explorer context menus follow.
//! * `UseCompactMode` under `...\Explorer\Advanced` selects File Explorer's compact view.
//!
//! After changing a theme-related value the backend broadcasts `WM_SETTINGCHANGE` with the
//! `ImmersiveColorSet` area so the shell and DWM reload personalisation values promptly.

use std::mem::size_of;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SAM_FLAGS, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{PCWSTR, w};

use super::engine::{ShellSetting, ShellSettingsBackend};

const THEMES_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const ADVANCED_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced");
const VALUE_TRANSPARENCY: PCWSTR = w!("EnableTransparency");
const VALUE_APP_THEME: PCWSTR = w!("AppsUseLightTheme");
const VALUE_COMPACT_MODE: PCWSTR = w!("UseCompactMode");

pub(super) struct Win32Backend;

impl ShellSettingsBackend for Win32Backend {
    fn read(&mut self, setting: ShellSetting) -> Result<Option<u32>, String> {
        let (key_path, name, label) = setting_details(setting);
        read_dword(key_path, name, label)
    }

    fn write(&mut self, setting: ShellSetting, data: Option<u32>) -> Result<(), String> {
        let (key_path, name, label) = setting_details(setting);
        write_dword(key_path, name, label, data)?;
        if matches!(
            setting,
            ShellSetting::StartTransparency | ShellSetting::AppTheme
        ) {
            broadcast_theme_change();
        }
        Ok(())
    }
}

fn setting_details(setting: ShellSetting) -> (PCWSTR, PCWSTR, &'static str) {
    match setting {
        ShellSetting::StartTransparency => (THEMES_KEY, VALUE_TRANSPARENCY, "EnableTransparency"),
        ShellSetting::AppTheme => (THEMES_KEY, VALUE_APP_THEME, "AppsUseLightTheme"),
        ShellSetting::ExplorerDensity => (ADVANCED_KEY, VALUE_COMPACT_MODE, "UseCompactMode"),
    }
}

fn open_key(key_path: PCWSTR, access: REG_SAM_FLAGS) -> Result<Option<HKEY>, String> {
    let mut key = HKEY::default();
    // SAFETY: `key_path` is a static NUL-terminated string, `key` is valid writable memory,
    // and no security attributes are required for a per-user key.
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key_path, None, access, &mut key) };
    if status == ERROR_SUCCESS {
        Ok(Some(key))
    } else if status == ERROR_FILE_NOT_FOUND {
        Ok(None)
    } else {
        Err(format!(
            "could not open the per-user settings key ({status:?})"
        ))
    }
}

fn read_dword(key_path: PCWSTR, name: PCWSTR, label: &str) -> Result<Option<u32>, String> {
    let Some(key) = open_key(key_path, KEY_QUERY_VALUE)? else {
        return Ok(None);
    };

    let mut value_type = REG_VALUE_TYPE::default();
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `key` is a valid open key, `name` is a static value name, `data` is a valid
    // writable u32, and `size` describes its byte size.
    let status = unsafe {
        RegQueryValueExW(
            key,
            name,
            None,
            Some(&mut value_type),
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
    };
    // SAFETY: `key` was opened by `open_key` and is closed exactly once here.
    unsafe {
        let _ = RegCloseKey(key);
    }

    if status == ERROR_SUCCESS {
        if value_type == REG_DWORD && size == size_of::<u32>() as u32 {
            Ok(Some(data))
        } else {
            Err(format!(
                "the per-user registry value {label} is not a DWORD"
            ))
        }
    } else if status == ERROR_FILE_NOT_FOUND {
        Ok(None)
    } else {
        Err(format!(
            "could not read the per-user registry value {label} ({status:?})"
        ))
    }
}

fn write_dword(
    key_path: PCWSTR,
    name: PCWSTR,
    label: &str,
    data: Option<u32>,
) -> Result<(), String> {
    match data {
        Some(data) => {
            let mut key = HKEY::default();
            // SAFETY: `key_path` is a static NUL-terminated string, `key` is valid writable
            // memory, and the key is created for the current user only.
            let status = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    key_path,
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut key,
                    None,
                )
            };
            if status != ERROR_SUCCESS {
                return Err(format!(
                    "could not open the per-user settings key for writing ({status:?})"
                ));
            }
            let bytes = data.to_le_bytes();
            // SAFETY: `key` is a valid open key, `name` is a static value name, and `bytes`
            // is a valid DWORD buffer for the duration of the call.
            let status =
                unsafe { RegSetValueExW(key, name, None, REG_DWORD, Some(bytes.as_slice())) };
            // SAFETY: `key` was opened above and is closed exactly once here.
            unsafe {
                let _ = RegCloseKey(key);
            }
            if status == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!(
                    "could not write the per-user registry value {label} ({status:?})"
                ))
            }
        }
        None => {
            let Some(key) = open_key(key_path, KEY_SET_VALUE)? else {
                return Ok(());
            };
            // SAFETY: `key` is a valid open key and `name` is a static value name.
            let status = unsafe { RegDeleteValueW(key, name) };
            // SAFETY: `key` was opened by `open_key` and is closed exactly once here.
            unsafe {
                let _ = RegCloseKey(key);
            }
            if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!(
                    "could not delete the per-user registry value {label} ({status:?})"
                ))
            }
        }
    }
}

/// Notify top-level windows that personalisation values changed. Failure is deliberately
/// ignored: the registry write already succeeded and Windows will pick it up on refresh.
fn broadcast_theme_change() {
    let area: Vec<u16> = "ImmersiveColorSet"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `area` is a valid NUL-terminated UTF-16 buffer that outlives the call;
    // SendMessageTimeoutW only reads it and returns after at most one second.
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(area.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1_000,
            None,
        );
    }
}
