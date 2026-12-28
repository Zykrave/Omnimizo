//! Native Windows notification-area tray icon and hidden message window.
//!
//! The tray icon is implemented with `Shell_NotifyIconW` on a hidden message-only window
//! owned by the UI thread. Right-clicking the icon opens a small native menu with Open and
//! Exit; left-clicking requests that the main window is shown. The application polls
//! [`TrayIcon::poll`] from its UI tick and never blocks on a second message loop.

/// Actions requested through the tray icon since the last poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrayEvents {
    /// The user asked to show the main window.
    pub open: bool,
    /// The user asked to exit Omnimizo.
    pub exit: bool,
}

/// Owns the tray icon and hidden message window for the current process.
pub struct TrayIcon {
    #[cfg(windows)]
    inner: win32::TrayIconHandle,
    #[cfg(not(windows))]
    _private: (),
}

impl TrayIcon {
    /// Create the hidden window and add the native tray icon.
    pub fn install() -> Result<Self, String> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: win32::TrayIconHandle::install()?,
            })
        }
        #[cfg(not(windows))]
        {
            Err("the notification-area icon requires Windows".into())
        }
    }

    /// Process pending tray messages and return any requested actions.
    pub fn poll(&mut self) -> TrayEvents {
        #[cfg(windows)]
        {
            self.inner.poll()
        }
        #[cfg(not(windows))]
        {
            TrayEvents::default()
        }
    }
}

#[cfg(windows)]
mod win32 {
    use std::mem::size_of;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, GetCursorPos, HICON, HWND_MESSAGE, IDC_ARROW, IDI_APPLICATION,
        LoadCursorW, LoadIconW, MF_STRING, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
        RegisterClassExW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, UnregisterClassW, WINDOW_EX_STYLE,
        WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW, WS_OVERLAPPED,
    };
    use windows::core::{PCWSTR, w};

    use super::TrayEvents;

    const CLASS_NAME: PCWSTR = w!("Omnimizo.TrayWindow");
    const WINDOW_TITLE: PCWSTR = w!("Omnimizo");
    const TRAY_ICON_ID: u32 = 1;
    const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
    const MENU_OPEN: usize = 1;
    const MENU_EXIT: usize = 2;

    static OPEN_REQUESTED: AtomicBool = AtomicBool::new(false);
    static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);

    pub(super) struct TrayIconHandle {
        hwnd: HWND,
        hinstance: HINSTANCE,
    }

    impl TrayIconHandle {
        pub(super) fn install() -> Result<Self, String> {
            OPEN_REQUESTED.store(false, Ordering::SeqCst);
            EXIT_REQUESTED.store(false, Ordering::SeqCst);

            // SAFETY: `GetModuleHandleW(None)` asks for the current executable's module and
            // the returned handle is valid for the lifetime of the process.
            let module = unsafe { GetModuleHandleW(PCWSTR::null()) }
                .map_err(|error| format!("could not get the application module: {error}"))?;
            let hinstance = HINSTANCE(module.0);

            // SAFETY: Both calls load shared system resources and only read static constants.
            let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }
                .map_err(|error| format!("could not load the tray icon: {error}"))?;
            // SAFETY: The cursor resource is a shared system resource identified by a static
            // constant.
            let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }
                .map_err(|error| format!("could not load the window cursor: {error}"))?;

            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: hinstance,
                hIcon: icon,
                hCursor: cursor,
                lpszClassName: CLASS_NAME,
                ..WNDCLASSEXW::default()
            };
            // SAFETY: `class` is fully initialized and its `lpszClassName` is a static
            // NUL-terminated string.
            let atom = unsafe { RegisterClassExW(&class) };
            if atom == 0 {
                return Err("could not register the tray window class".into());
            }

            // SAFETY: The class name and window title are static NUL-terminated strings, the
            // window is created as a message-only child of HWND_MESSAGE on this thread, and
            // the module instance was obtained above.
            let hwnd = match unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    CLASS_NAME,
                    WINDOW_TITLE,
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    Some(hinstance),
                    None,
                )
            } {
                Ok(hwnd) => hwnd,
                Err(error) => {
                    // SAFETY: The class was registered above and is unregistered exactly once.
                    unsafe {
                        let _ = UnregisterClassW(CLASS_NAME, Some(hinstance));
                    }
                    return Err(format!("could not create the tray message window: {error}"));
                }
            };

            let data = notify_data(hwnd, icon);
            // SAFETY: `data` is a fully initialized NOTIFYICONDATAW describing a window that
            // belongs to this thread.
            if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
                // SAFETY: The window and class were created above and are released once.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                    let _ = UnregisterClassW(CLASS_NAME, Some(hinstance));
                }
                return Err("the shell rejected the notification-area icon".into());
            }

            Ok(Self { hwnd, hinstance })
        }

        pub(super) fn poll(&mut self) -> TrayEvents {
            let mut message = MSG::default();
            // SAFETY: `message` is valid writable memory and the loop only processes messages
            // for this thread's tray window, dispatching them to its window procedure.
            unsafe {
                while PeekMessageW(&mut message, Some(self.hwnd), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            TrayEvents {
                open: OPEN_REQUESTED.swap(false, Ordering::SeqCst),
                exit: EXIT_REQUESTED.swap(false, Ordering::SeqCst),
            }
        }
    }

    impl Drop for TrayIconHandle {
        fn drop(&mut self) {
            let data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                ..NOTIFYICONDATAW::default()
            };
            // SAFETY: `data` identifies the icon added by this handle and the window is still
            // alive at this point.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
            // SAFETY: The window and class belong to this handle and are released exactly
            // once during drop.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
                let _ = UnregisterClassW(CLASS_NAME, Some(self.hinstance));
            }
        }
    }

    fn notify_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_CALLBACK_MESSAGE,
            hIcon: icon,
            ..NOTIFYICONDATAW::default()
        };
        let tooltip: Vec<u16> = "Omnimizo".encode_utf16().collect();
        for (slot, unit) in data.szTip.iter_mut().zip(tooltip) {
            *slot = unit;
        }
        data
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == TRAY_CALLBACK_MESSAGE {
            let event = (lparam.0 as u32) & 0xFFFF;
            if event == WM_LBUTTONUP {
                OPEN_REQUESTED.store(true, Ordering::SeqCst);
            } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                show_menu(hwnd);
            }
            return LRESULT(0);
        }
        // SAFETY: The window procedure forwards unhandled messages to the default handler
        // with the original, unmodified parameters.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    fn show_menu(hwnd: HWND) {
        // SAFETY: The menu handle is created and destroyed within this function, and the
        // popup is owned by the tray window on this thread.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Exit"));

            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            let _ = SetForegroundWindow(hwnd);
            let selected = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            match selected.0 as usize {
                MENU_OPEN => OPEN_REQUESTED.store(true, Ordering::SeqCst),
                MENU_EXIT => EXIT_REQUESTED.store(true, Ordering::SeqCst),
                _ => {}
            }
        }
    }
}
