//! Windows implementation of the out-of-process taskbar backend.
//!
//! Only native taskbar window handles reported by the shell are touched: the accent policy
//! is changed through the documented-by-convention `SetWindowCompositionAttribute` export on
//! `user32.dll`, and floating shapes use a GDI window region. No code runs inside Explorer.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, DeleteObject, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromWindow, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    IsWindow, IsWindowVisible, IsZoomed, MONITORINFOF_PRIMARY,
};
use windows::core::{PCWSTR, s, w};

use super::engine::{AccentSpec, TaskbarTarget};
use super::style::{DynamicConditions, RoundedRegion};

/// `WCA_ACCENT_POLICY` attribute accepted by `SetWindowCompositionAttribute`.
const WCA_ACCENT_POLICY: u32 = 19;

/// Maximum number of secondary taskbar windows inspected in one pass.
const MAX_SECONDARY_TASKBARS: usize = 64;

/// Layout of the accent policy structure consumed by `SetWindowCompositionAttribute`.
#[repr(C)]
#[allow(dead_code)]
struct AccentPolicy {
    accent_state: i32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

/// Layout of the attribute wrapper consumed by `SetWindowCompositionAttribute`.
#[repr(C)]
#[allow(dead_code)]
struct WindowCompositionAttributeData {
    attribute: u32,
    data: *mut c_void,
    size_of_data: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttributeData) -> i32;

static SET_WINDOW_COMPOSITION_ATTRIBUTE: OnceLock<Option<SetWindowCompositionAttributeFn>> =
    OnceLock::new();

fn swa_function() -> Option<SetWindowCompositionAttributeFn> {
    *SET_WINDOW_COMPOSITION_ATTRIBUTE.get_or_init(|| {
        // SAFETY: `user32.dll` is loaded in every Windows desktop process and the module name
        // is a static NUL-terminated string. Resolving a module handle has no side effects.
        let module = unsafe { GetModuleHandleW(w!("user32.dll")) }.ok()?;
        // SAFETY: The module handle comes from GetModuleHandleW and the symbol name is a
        // static NUL-terminated ASCII literal. The returned address is only used after the
        // null check and is exported by user32 on every supported Windows version.
        let procedure = unsafe { GetProcAddress(module, s!("SetWindowCompositionAttribute")) }?;
        // SAFETY: `FARPROC` is a pointer to an `extern "system"` function with no specified
        // signature. The symbol resolved above is `SetWindowCompositionAttribute`, whose
        // documented-by-convention Win32 signature matches the target type.
        let function = unsafe {
            std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                SetWindowCompositionAttributeFn,
            >(procedure)
        };
        Some(function)
    })
}

pub(super) fn check_available() -> Result<(), String> {
    if swa_function().is_some() {
        Ok(())
    } else {
        Err("SetWindowCompositionAttribute is not exported by this version of Windows".into())
    }
}

pub(super) fn list_taskbar_windows() -> Result<Vec<TaskbarTarget>, String> {
    let mut targets = Vec::new();

    // SAFETY: The class name is a static NUL-terminated string and the window name is null,
    // which asks for any top-level window of that class.
    if let Ok(main) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }
        && let Some(target) = describe_taskbar(main, true)
    {
        targets.push(target);
    }

    let mut after: Option<HWND> = None;
    for _ in 0..MAX_SECONDARY_TASKBARS {
        // SAFETY: `after` is either absent or the handle returned by the previous iteration;
        // the class name is a static NUL-terminated string and the window name is null.
        let Ok(hwnd) =
            (unsafe { FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) })
        else {
            break;
        };
        if hwnd.is_invalid() || after == Some(hwnd) {
            break;
        }
        after = Some(hwnd);
        if let Some(target) = describe_taskbar(hwnd, false) {
            targets.push(target);
        }
    }

    Ok(targets)
}

fn describe_taskbar(hwnd: HWND, default_primary: bool) -> Option<TaskbarTarget> {
    if hwnd.is_invalid() {
        return None;
    }
    // SAFETY: `hwnd` came from a shell window search and is only read through read-only
    // window queries below.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return None;
    }

    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid writable RECT and `hwnd` was validated as a live window.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return None;
    }

    let mut pid: u32 = 0;
    let pid_pointer: *mut u32 = &mut pid;
    // SAFETY: `pid_pointer` points to a valid writable u32 and `hwnd` is a live window.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(pid_pointer));
    }

    // SAFETY: `hwnd` is a live window; GetDpiForWindow has no pointer arguments.
    let dpi = match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    };

    let mut device = String::new();
    let mut primary = default_primary;
    // SAFETY: MonitorFromWindow accepts any live window handle and a flags constant.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if !monitor.is_invalid() {
        let mut info = MONITORINFOEXW {
            monitorInfo: MONITORINFO {
                cbSize: size_of::<MONITORINFOEXW>() as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `info` is initialized with cbSize set to sizeof(MONITORINFOEXW).
        // MONITORINFOEXW starts with MONITORINFO, so the pointer cast is valid and the
        // buffer is large enough for the extended struct.
        let succeeded =
            unsafe { GetMonitorInfoW(monitor, std::ptr::addr_of_mut!(info).cast::<MONITORINFO>()) };
        if succeeded.as_bool() {
            let len = info
                .szDevice
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(info.szDevice.len());
            device = String::from_utf16_lossy(&info.szDevice[..len]);
            primary = info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
        }
    }

    Some(TaskbarTarget {
        hwnd: hwnd.0 as isize,
        pid,
        device,
        primary,
        width,
        height,
        dpi,
    })
}

pub(super) fn probe_conditions() -> DynamicConditions {
    // SAFETY: GetForegroundWindow takes no arguments and IsZoomed only reads the supplied
    // window handle after its null check.
    let maximized = {
        let foreground = unsafe { GetForegroundWindow() };
        !foreground.0.is_null() && unsafe { IsZoomed(foreground) }.as_bool()
    };

    // SAFETY: Both names are static NUL-terminated strings; FindWindowW only reads them.
    // The native Start menu is hosted in a CoreWindow titled "Start" and is visible while
    // open. If that window cannot be found the condition is simply treated as false.
    let start_open = unsafe { FindWindowW(w!("Windows.UI.Core.CoreWindow"), w!("Start")) }
        .ok()
        .is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool());

    DynamicConditions {
        start_open,
        maximized,
    }
}

static GET_WINDOW_COMPOSITION_ATTRIBUTE: OnceLock<Option<SetWindowCompositionAttributeFn>> =
    OnceLock::new();

fn gwa_function() -> Option<SetWindowCompositionAttributeFn> {
    *GET_WINDOW_COMPOSITION_ATTRIBUTE.get_or_init(|| {
        // SAFETY: `user32.dll` is loaded in every Windows desktop process and the module name
        // is a static NUL-terminated string.
        let module = unsafe { GetModuleHandleW(w!("user32.dll")) }.ok()?;
        // SAFETY: Resolves the documented-by-convention `GetWindowCompositionAttribute` export.
        let procedure = unsafe { GetProcAddress(module, s!("GetWindowCompositionAttribute")) }?;
        // SAFETY: Signature matches `SetWindowCompositionAttributeFn`.
        let function = unsafe {
            std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                SetWindowCompositionAttributeFn,
            >(procedure)
        };
        Some(function)
    })
}

pub(super) fn read_accent(hwnd: isize) -> Option<AccentSpec> {
    let function = gwa_function()?;
    let window = HWND(hwnd as *mut c_void);
    // SAFETY: Validate live window handle before querying composition attributes.
    if window.0.is_null() || !unsafe { IsWindow(Some(window)) }.as_bool() {
        return None;
    }
    let mut policy = AccentPolicy {
        accent_state: 0,
        accent_flags: 0,
        gradient_color: 0,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttributeData {
        attribute: WCA_ACCENT_POLICY,
        data: std::ptr::addr_of_mut!(policy).cast::<c_void>(),
        size_of_data: size_of::<AccentPolicy>(),
    };
    // SAFETY: `data` points to a live writable `AccentPolicy` of matching size.
    let result = unsafe { function(window, &mut data) };
    if result == 0 {
        None
    } else {
        Some(AccentSpec {
            state: policy.accent_state,
            flags: policy.accent_flags,
            color: policy.gradient_color,
        })
    }
}

pub(super) fn apply_accent(hwnd: isize, accent: Option<AccentSpec>) -> Result<(), String> {
    let function = swa_function().ok_or_else(|| {
        "SetWindowCompositionAttribute is not exported by this version of Windows".to_owned()
    })?;
    let window = HWND(hwnd as *mut c_void);
    // SAFETY: The handle is only used after validating it with IsWindow.
    if window.0.is_null() || !unsafe { IsWindow(Some(window)) }.as_bool() {
        return Err("taskbar window no longer exists".into());
    }

    let policy = match accent {
        Some(spec) => AccentPolicy {
            accent_state: spec.state,
            accent_flags: spec.flags,
            gradient_color: spec.color,
            animation_id: 0,
        },
        None => AccentPolicy {
            accent_state: 0,
            accent_flags: 0,
            gradient_color: 0,
            animation_id: 0,
        },
    };
    let mut data = WindowCompositionAttributeData {
        attribute: WCA_ACCENT_POLICY,
        data: std::ptr::addr_of!(policy).cast_mut().cast::<c_void>(),
        size_of_data: size_of::<AccentPolicy>(),
    };
    // SAFETY: The function pointer was resolved from user32 and called with the matching
    // signature. `data` points to a live policy for the duration of the call, its size field
    // matches that struct, and the taskbar window handle was validated above.
    let result = unsafe { function(window, &mut data) };
    if result == 0 {
        Err(format!(
            "SetWindowCompositionAttribute failed for taskbar window 0x{:X}",
            hwnd as usize
        ))
    } else {
        Ok(())
    }
}

pub(super) fn apply_region(hwnd: isize, region: Option<RoundedRegion>) -> Result<(), String> {
    let window = HWND(hwnd as *mut c_void);
    // SAFETY: The handle is only used after validating it with IsWindow.
    if window.0.is_null() || !unsafe { IsWindow(Some(window)) }.as_bool() {
        return Err("taskbar window no longer exists".into());
    }

    let Some(region) = region else {
        // SAFETY: A null region handle removes the window region; `window` is live.
        let result = unsafe { SetWindowRgn(window, None, true) };
        return if result == 0 {
            Err("SetWindowRgn failed to clear the taskbar region".into())
        } else {
            Ok(())
        };
    };

    // SAFETY: CreateRoundRectRgn takes plain integer coordinates and returns an owned GDI
    // region handle that is checked before use.
    let hrgn = unsafe {
        CreateRoundRectRgn(
            region.left,
            region.top,
            region.right,
            region.bottom,
            region.ellipse_width,
            region.ellipse_height,
        )
    };
    if hrgn.is_invalid() {
        return Err("CreateRoundRectRgn failed".into());
    }

    // SAFETY: `hrgn` is a valid owned region and `window` is live. On success Windows takes
    // ownership of the region; on failure it remains owned by this function.
    let result = unsafe { SetWindowRgn(window, Some(hrgn), true) };
    if result == 0 {
        // SAFETY: SetWindowRgn failed, so ownership of `hrgn` was not transferred.
        unsafe {
            let _ = DeleteObject(hrgn.into());
        }
        return Err("SetWindowRgn failed to apply the rounded taskbar region".into());
    }
    Ok(())
}
