//! Native message boxes for fatal startup errors.

/// Show a modal error message using the native Windows message box. On other platforms the
/// message is written to standard error so tests and development builds still see it.
pub fn show_error(title: &str, message: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::PCWSTR;

        let wide_message: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
        let wide_title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();

        // SAFETY: Both pointers reference NUL-terminated UTF-16 buffers that outlive the
        // call. A null owner window is valid. The return value is not used.
        unsafe {
            let _ = MessageBoxW(
                None,
                PCWSTR(wide_message.as_ptr()),
                PCWSTR(wide_title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    #[cfg(not(windows))]
    {
        eprintln!("{title}: {message}");
    }
}
