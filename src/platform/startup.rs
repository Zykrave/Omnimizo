//! Per-user Windows startup registration.
//!
//! Omnimizo registers itself under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
//! under the value name `Omnimizo`, with the quoted path of the running executable. No
//! administrator rights are required and the value is removed again when the user disables
//! "Start with Windows".

use std::path::Path;

/// Registry value name written under the per-user Run key.
pub const STARTUP_VALUE_NAME: &str = "Omnimizo";

/// Quote an executable path for the Run key command line.
pub fn quote_command(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

/// Return the quoted command line for the currently running executable.
pub fn current_exe_command() -> Result<String, String> {
    let path = std::env::current_exe()
        .map_err(|error| format!("could not determine the Omnimizo executable path: {error}"))?;
    Ok(quote_command(&path))
}

/// Add or remove the per-user startup registration to match `enabled`.
pub fn sync(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        win32::sync(enabled)
    }
    #[cfg(not(windows))]
    {
        if enabled {
            Err("starting with Windows requires Windows".into())
        } else {
            Ok(())
        }
    }
}

#[cfg(windows)]
mod win32 {
    use std::mem::size_of;

    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW,
    };
    use windows::core::{PCWSTR, w};

    use super::current_exe_command;

    const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const VALUE_NAME: PCWSTR = w!("Omnimizo");

    pub(super) fn sync(enabled: bool) -> Result<(), String> {
        if enabled {
            let command = current_exe_command()?;
            write_string(RUN_KEY, VALUE_NAME, &command)
        } else {
            delete_value(RUN_KEY, VALUE_NAME)
        }
    }

    fn write_string(key_path: PCWSTR, name: PCWSTR, value: &str) -> Result<(), String> {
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
                "could not open the per-user startup key ({status:?})"
            ));
        }

        let mut wide: Vec<u16> = value.encode_utf16().collect();
        wide.push(0);
        let bytes: Vec<u8> = wide.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        // SAFETY: `key` is a valid open key, `name` is a static value name, and `bytes` is a
        // valid UTF-16 string buffer for the duration of the call.
        let status = unsafe { RegSetValueExW(key, name, None, REG_SZ, Some(bytes.as_slice())) };
        // SAFETY: `key` was opened above and is closed exactly once here.
        unsafe {
            let _ = RegCloseKey(key);
        }
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!(
                "could not write the per-user startup value ({status:?})"
            ))
        }
    }

    fn delete_value(key_path: PCWSTR, name: PCWSTR) -> Result<(), String> {
        let mut key = HKEY::default();
        // SAFETY: `key_path` is a static NUL-terminated string and `key` is valid writable
        // memory.
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key_path, None, KEY_SET_VALUE, &mut key) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if status != ERROR_SUCCESS {
            return Err(format!(
                "could not open the per-user startup key ({status:?})"
            ));
        }
        // SAFETY: `key` is a valid open key and `name` is a static value name.
        let status = unsafe { RegDeleteValueW(key, name) };
        // SAFETY: `key` was opened above and is closed exactly once here.
        unsafe {
            let _ = RegCloseKey(key);
        }
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!(
                "could not remove the per-user startup value ({status:?})"
            ))
        }
    }

    /// Read the registered startup command, if any, for diagnostics and tests.
    #[allow(dead_code)]
    pub(super) fn query() -> Result<Option<String>, String> {
        let mut key = HKEY::default();
        // SAFETY: `RUN_KEY` is static and `key` is valid writable memory.
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_QUERY_VALUE, &mut key) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(format!(
                "could not open the per-user startup key ({status:?})"
            ));
        }

        let mut size = 0u32;
        // SAFETY: `key` is a valid open key and `size` is valid writable memory.
        let status =
            unsafe { RegQueryValueExW(key, VALUE_NAME, None, None, None, Some(&mut size)) };
        if status == ERROR_FILE_NOT_FOUND {
            // SAFETY: `key` is closed exactly once here.
            unsafe {
                let _ = RegCloseKey(key);
            }
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            // SAFETY: `key` is closed exactly once here.
            unsafe {
                let _ = RegCloseKey(key);
            }
            return Err(format!(
                "could not query the per-user startup value ({status:?})"
            ));
        }

        let mut buffer = vec![0u8; size as usize + size_of::<u16>()];
        let mut query_size = buffer.len() as u32;
        // SAFETY: `key` is a valid open key and `buffer` is a valid writable buffer described
        // by `query_size`.
        let status = unsafe {
            RegQueryValueExW(
                key,
                VALUE_NAME,
                None,
                None,
                Some(buffer.as_mut_ptr()),
                Some(&mut query_size),
            )
        };
        // SAFETY: `key` is closed exactly once here.
        unsafe {
            let _ = RegCloseKey(key);
        }
        if status != ERROR_SUCCESS {
            return Err(format!(
                "could not read the per-user startup value ({status:?})"
            ));
        }

        let units: Vec<u16> = buffer[..query_size as usize]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .take_while(|unit| *unit != 0)
            .collect();
        Ok(Some(String::from_utf16_lossy(&units)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_quoted() {
        let quoted = quote_command(Path::new(r"C:\Program Files\Omnimizo\omnimizo.exe"));
        assert_eq!(quoted, r#""C:\Program Files\Omnimizo\omnimizo.exe""#);
    }
}
