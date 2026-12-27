//! Win32 backend for native taskbar behavior features.
//!
//! Auto-hide uses the documented `SHAppBarMessage` appbar protocol on the native taskbar
//! window. Alignment and size use per-user Explorer registry values (`TaskbarAl` and
//! `TaskbarSi`) under `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced`.
//! Windows applies those two registry values on the next Explorer refresh or restart, which
//! the feature description states explicitly. Only per-user data is read or written; no
//! administrator rights are required.

use std::mem::size_of;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SAM_FLAGS, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
use windows::core::{PCWSTR, w};

use super::engine::{AutoHideState, BehaviorBackend, RegistryValue};

const ADVANCED_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced");
const TASKBAR_CLASS: PCWSTR = w!("Shell_TrayWnd");
const VALUE_ALIGNMENT: PCWSTR = w!("TaskbarAl");
const VALUE_SIZE: PCWSTR = w!("TaskbarSi");

pub(super) struct Win32Backend;

impl BehaviorBackend for Win32Backend {
    fn read_auto_hide(&mut self) -> Result<AutoHideState, String> {
        let hwnd = taskbar_window()?;
        let mut data = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            ..Default::default()
        };
        // SAFETY: `APPBARDATA` is initialised with its size and the native taskbar window;
        // SHAppBarMessage reads and writes only this structure for ABM_GETSTATE.
        let flags = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
        Ok(AutoHideState::from_flags(flags as u32))
    }

    fn write_auto_hide(&mut self, state: AutoHideState) -> Result<(), String> {
        let hwnd = taskbar_window()?;
        let mut data = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            lParam: LPARAM(state.flags() as isize),
            ..Default::default()
        };
        // SAFETY: `APPBARDATA` is initialised with its size, the taskbar window, and the new
        // state in lParam; SHAppBarMessage reads only this structure for ABM_SETSTATE.
        let result = unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
        if result == 0 {
            Err("Windows rejected the taskbar auto-hide state".into())
        } else {
            Ok(())
        }
    }

    fn read_registry(&mut self, value: RegistryValue) -> Result<Option<u32>, String> {
        read_advanced_dword(value)
    }

    fn write_registry(&mut self, value: RegistryValue, data: Option<u32>) -> Result<(), String> {
        write_advanced_dword(value, data)
    }
}

fn taskbar_window() -> Result<windows::Win32::Foundation::HWND, String> {
    // SAFETY: the window class name is a static NUL-terminated string and no title is needed.
    unsafe { FindWindowW(TASKBAR_CLASS, PCWSTR::null()) }
        .map_err(|error| format!("could not find the native taskbar window: {error}"))
}

fn value_details(value: RegistryValue) -> (PCWSTR, &'static str) {
    match value {
        RegistryValue::Alignment => (VALUE_ALIGNMENT, "TaskbarAl"),
        RegistryValue::Size => (VALUE_SIZE, "TaskbarSi"),
    }
}

fn open_advanced(access: REG_SAM_FLAGS) -> Result<Option<HKEY>, String> {
    let mut key = HKEY::default();
    // SAFETY: the subkey is a static NUL-terminated string, `key` is valid writable memory,
    // and no security attributes are required for the current user's key.
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, ADVANCED_KEY, None, access, &mut key) };
    if status == ERROR_SUCCESS {
        Ok(Some(key))
    } else if status == ERROR_FILE_NOT_FOUND {
        Ok(None)
    } else {
        Err(format!(
            "could not open the Explorer Advanced settings key ({status:?})"
        ))
    }
}

fn read_advanced_dword(value: RegistryValue) -> Result<Option<u32>, String> {
    let (name, label) = value_details(value);
    let Some(key) = open_advanced(KEY_QUERY_VALUE)? else {
        return Ok(None);
    };

    let mut value_type = REG_VALUE_TYPE::default();
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `key` is a valid open key, `name` is a static value name, `data` is a valid
    // writable u32, and `size` describes its byte size. All pointers are valid for the call.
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
    // SAFETY: `key` was opened by `open_advanced` and is closed exactly once here.
    unsafe {
        let _ = RegCloseKey(key);
    }

    if status == ERROR_SUCCESS {
        if value_type == REG_DWORD && size == size_of::<u32>() as u32 {
            Ok(Some(data))
        } else {
            Err(format!(
                "the Explorer registry value {label} is not a DWORD"
            ))
        }
    } else if status == ERROR_FILE_NOT_FOUND {
        Ok(None)
    } else {
        Err(format!(
            "could not read the Explorer registry value {label} ({status:?})"
        ))
    }
}

fn write_advanced_dword(value: RegistryValue, data: Option<u32>) -> Result<(), String> {
    let (name, label) = value_details(value);
    match data {
        Some(data) => {
            let mut key = HKEY::default();
            // SAFETY: the subkey and class arguments are static strings, `key` is valid
            // writable memory, and the key is created for the current user only.
            let status = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    ADVANCED_KEY,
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
                    "could not open the Explorer Advanced settings key for writing ({status:?})"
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
                    "could not write the Explorer registry value {label} ({status:?})"
                ))
            }
        }
        None => {
            let Some(key) = open_advanced(KEY_SET_VALUE)? else {
                return Ok(());
            };
            // SAFETY: `key` is a valid open key and `name` is a static value name.
            let status = unsafe { RegDeleteValueW(key, name) };
            // SAFETY: `key` was opened by `open_advanced` and is closed exactly once here.
            unsafe {
                let _ = RegCloseKey(key);
            }
            if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!(
                    "could not delete the Explorer registry value {label} ({status:?})"
                ))
            }
        }
    }
}
