//! Single-instance guard for Omnimizo.
//!
//! On Windows this uses a session-local named mutex. The handle is owned by
//! [`SingleInstance`] and closed exactly once when the guard is dropped. On other platforms
//! the guard is a no-op so unit tests and non-Windows checks can compile.

#![allow(unsafe_code)]

use thiserror::Error;

/// Name of the per-session mutex used by the real application.
pub const APPLICATION_INSTANCE_NAME: &str = "Local\\Omnimizo.SingleInstance";

/// Failure while acquiring the single-instance guard.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum InstanceError {
    /// Another Omnimizo process already owns the mutex name.
    #[error("another instance of Omnimizo is already running")]
    AlreadyRunning,

    /// The operating system refused to create the mutex.
    #[error("could not create the single-instance guard: {0}")]
    Os(String),
}

#[cfg(windows)]
mod imp {
    use super::InstanceError;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::PCWSTR;

    /// Owns the named mutex handle for the lifetime of the first application instance.
    pub struct SingleInstance {
        handle: HANDLE,
    }

    impl SingleInstance {
        /// Create or open `name`. Succeeds only if this process created it.
        pub fn acquire(name: &str) -> Result<Self, InstanceError> {
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();

            // SAFETY: `wide` is a NUL-terminated UTF-16 buffer that outlives the call.
            // `None` requests default security attributes and `false` means the caller does
            // not initially own the mutex; we only use its name for existence detection.
            let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
                .map_err(|error| InstanceError::Os(error.to_string()))?;

            // SAFETY: `GetLastError` has no preconditions. `CreateMutexW` sets
            // ERROR_ALREADY_EXISTS when an existing mutex with the same name was opened.
            let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;

            if already_running {
                // SAFETY: `handle` is a valid owned handle returned by CreateMutexW and has
                // not been closed yet.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return Err(InstanceError::AlreadyRunning);
            }

            Ok(Self { handle })
        }
    }

    impl Drop for SingleInstance {
        fn drop(&mut self) {
            // SAFETY: `self.handle` is the valid, owned handle returned by CreateMutexW.
            // Drop runs at most once, so the handle is closed exactly once.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::InstanceError;

    /// No-op guard used outside Windows so the crate compiles for non-Windows checks.
    pub struct SingleInstance;

    impl SingleInstance {
        /// Always succeeds on non-Windows targets.
        pub fn acquire(_name: &str) -> Result<Self, InstanceError> {
            Ok(Self)
        }
    }
}

pub use imp::SingleInstance;

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_reports_already_running_until_first_is_dropped() {
        let name = format!("Local\\Omnimizo.Test.{}", std::process::id());
        let first = SingleInstance::acquire(&name).expect("first acquire should succeed");

        let second = SingleInstance::acquire(&name);
        assert!(matches!(second, Err(InstanceError::AlreadyRunning)));

        drop(first);
        let third = SingleInstance::acquire(&name);
        assert!(
            third.is_ok(),
            "mutex should be reusable after the first guard drops"
        );
    }
}
