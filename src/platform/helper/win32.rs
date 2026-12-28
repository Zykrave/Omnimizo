//! Windows helper injection and unload implementation.
//!
//! Injection uses the long-standing LoadLibraryW remote-thread technique: the DLL path is
//! written into memory allocated in the Explorer process, a remote thread loads the DLL, and
//! the loaded module is located through a Toolhelp module snapshot. A second remote thread
//! calls the exported probe so Omnimizo can verify the helper ABI before using it. Unloading
//! calls FreeLibrary through another remote thread. All memory is released when this module
//! returns, and every block that touches raw handles carries a safety comment.

use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, OpenProcess, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
use windows::core::{PCSTR, PCWSTR, s, w};

use super::{ActiveHelper, HelperProbe};

const REMOTE_TIMEOUT_MS: u32 = 10_000;

/// Owns a Win32 handle and closes it on drop.
struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn new(handle: HANDLE) -> Self {
        Self(handle)
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: this guard owns the handle and closes it exactly once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Memory allocated in the target process, released on drop.
struct RemoteAlloc<'a> {
    process: &'a OwnedHandle,
    pointer: *mut c_void,
}

impl Drop for RemoteAlloc<'_> {
    fn drop(&mut self) {
        // SAFETY: the allocation belongs to the remote process and is released exactly once.
        unsafe {
            let _ = VirtualFreeEx(self.process.raw(), self.pointer, 0, MEM_RELEASE);
        }
    }
}

/// Load the helper into the taskbar owner process and verify it with the probe export.
pub(super) fn inject_and_probe(
    dll_path: &Path,
    module_name: &str,
    probe_rva: u32,
) -> Result<(HelperProbe, ActiveHelper), String> {
    let pid = explorer_pid()?;
    let process = open_process(pid)?;

    let path_wide: Vec<u16> = dll_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let path_bytes = path_wide
        .len()
        .checked_mul(size_of::<u16>())
        .ok_or_else(|| "helper path length overflowed".to_owned())?;
    let remote_path = alloc_remote(&process, path_bytes)?;
    // SAFETY: `path_wide` is valid for `path_bytes` bytes and the remote buffer is writable.
    unsafe {
        WriteProcessMemory(
            process.raw(),
            remote_path.pointer.cast_const(),
            path_wide.as_ptr().cast(),
            path_bytes,
            None,
        )
    }
    .map_err(|error| format!("could not write the helper path into Explorer: {error}"))?;

    let load_library = system_export(w!("kernel32.dll"), s!("LoadLibraryW"))?;
    // SAFETY: the parameter is the remote path buffer, valid in the target process.
    let loaded = run_remote(
        &process,
        load_library,
        remote_path.pointer.cast_const(),
        "LoadLibraryW",
    )?;
    if loaded == 0 {
        return Err("Explorer could not load the helper DLL".into());
    }
    drop(remote_path);

    let module_base = find_module_base(pid, module_name)?;
    match invoke_probe(&process, module_base, probe_rva) {
        Ok(probe) => Ok((
            probe,
            ActiveHelper {
                pid,
                module_base,
                probe_rva,
            },
        )),
        Err(error) => {
            let _ = free_library_remote(&process, module_base);
            Err(error)
        }
    }
}

/// Load the helper into the taskbar owner process, verify it, and start the XAML taskbar TAP.
pub(super) fn call_export_void(
    pid: u32,
    module_base: usize,
    export_rva: u32,
    label: &str,
) -> Result<u32, String> {
    let process = open_process(pid)?;
    let function = module_base
        .checked_add(export_rva as usize)
        .ok_or_else(|| format!("the {label} address overflowed"))?;
    run_remote(&process, function, std::ptr::null(), label)
}

/// Read the process id currently owning `Shell_TrayWnd`.
pub(super) fn current_explorer_pid() -> Result<u32, String> {
    explorer_pid()
}

/// Probe an already loaded helper.
pub(super) fn call_probe(
    pid: u32,
    module_base: usize,
    probe_rva: u32,
) -> Result<HelperProbe, String> {
    let process = open_process(pid)?;
    invoke_probe(&process, module_base, probe_rva)
}

/// Unload the helper module from the owning process.
pub(super) fn unload(pid: u32, module_base: usize) -> Result<(), String> {
    let process = open_process(pid)?;
    free_library_remote(&process, module_base)
}

fn explorer_pid() -> Result<u32, String> {
    // SAFETY: the class name is static and no window title filter is required.
    let hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }
        .map_err(|error| format!("could not find the native taskbar window: {error}"))?;
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid writable u32.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return Err("could not determine the Explorer process id".into());
    }
    Ok(pid)
}

fn open_process(pid: u32) -> Result<OwnedHandle, String> {
    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_READ
        | PROCESS_VM_WRITE;
    // SAFETY: OpenProcess only opens a handle to the existing process; no memory is touched.
    let handle = unsafe { OpenProcess(access, false, pid) }
        .map_err(|error| format!("could not open Explorer (pid {pid}): {error}"))?;
    Ok(OwnedHandle::new(handle))
}

fn alloc_remote(process: &OwnedHandle, size: usize) -> Result<RemoteAlloc<'_>, String> {
    // SAFETY: VirtualAllocEx allocates zero-free memory in the target process; `size` is non-zero.
    let pointer = unsafe {
        VirtualAllocEx(
            process.raw(),
            None,
            size,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    if pointer.is_null() {
        return Err("could not allocate memory in Explorer".into());
    }
    Ok(RemoteAlloc { process, pointer })
}

fn system_export(module: PCWSTR, function: PCSTR) -> Result<usize, String> {
    // SAFETY: `module` is a static NUL-terminated UTF-16 module name.
    let handle = unsafe { GetModuleHandleW(module) }
        .map_err(|error| format!("could not open a system module: {error}"))?;
    // SAFETY: `handle` is a loaded module and `function` is a static NUL-terminated export name.
    let address = unsafe { GetProcAddress(handle, function) }
        .ok_or_else(|| "could not resolve a required system function".to_owned())?;
    Ok(address as usize)
}

fn run_remote(
    process: &OwnedHandle,
    remote_function: usize,
    parameter: *const c_void,
    label: &str,
) -> Result<u32, String> {
    let start: unsafe extern "system" fn(*mut c_void) -> u32 =
        // SAFETY: `remote_function` is the address of a one-argument function with the standard
        // thread-start ABI resolved from kernel32 or the verified helper module.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void) -> u32>(remote_function) };
    // SAFETY: the process handle is valid and the start routine/parameter are valid for it.
    let thread = unsafe {
        CreateRemoteThread(
            process.raw(),
            None,
            0,
            Some(start),
            Some(parameter),
            0,
            None,
        )
    }
    .map(OwnedHandle::new)
    .map_err(|error| format!("could not start the {label} remote thread: {error}"))?;
    // SAFETY: `thread` is a live handle owned by this function.
    let waited = unsafe { WaitForSingleObject(thread.raw(), REMOTE_TIMEOUT_MS) };
    if waited == WAIT_TIMEOUT {
        return Err(format!("the {label} remote call timed out"));
    }
    if waited != WAIT_OBJECT_0 {
        return Err(format!(
            "waiting for the {label} remote call failed ({waited:?})"
        ));
    }
    let mut exit_code = 0u32;
    // SAFETY: `exit_code` is valid writable memory and `thread` is a live thread handle.
    unsafe { GetExitCodeThread(thread.raw(), &mut exit_code) }
        .map_err(|error| format!("could not read the {label} result: {error}"))?;
    Ok(exit_code)
}

fn find_module_base(pid: u32, module_name: &str) -> Result<usize, String> {
    // SAFETY: the snapshot flags and process id are valid; the returned handle is owned here.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) }
            .map(OwnedHandle::new)
            .map_err(|error| format!("could not enumerate modules in Explorer: {error}"))?;
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` is valid writable memory with `dwSize` initialised.
    unsafe { Module32FirstW(snapshot.raw(), &mut entry) }
        .map_err(|error| format!("could not read the Explorer module list: {error}"))?;
    loop {
        let len = entry
            .szModule
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(entry.szModule.len());
        let name = String::from_utf16_lossy(&entry.szModule[..len]);
        if name.eq_ignore_ascii_case(module_name) {
            return Ok(entry.modBaseAddr as usize);
        }
        // SAFETY: `entry` is valid writable memory and the snapshot handle is still open.
        if unsafe { Module32NextW(snapshot.raw(), &mut entry) }.is_err() {
            break;
        }
    }
    Err(format!(
        "{module_name} is not loaded in Explorer after injection"
    ))
}

fn invoke_probe(
    process: &OwnedHandle,
    module_base: usize,
    probe_rva: u32,
) -> Result<HelperProbe, String> {
    let buffer = alloc_remote(process, size_of::<HelperProbe>())?;
    let initial = HelperProbe::default();
    // SAFETY: `initial` is valid for one HelperProbe and the remote buffer is writable.
    unsafe {
        WriteProcessMemory(
            process.raw(),
            buffer.pointer.cast_const(),
            (&initial as *const HelperProbe).cast(),
            size_of::<HelperProbe>(),
            None,
        )
    }
    .map_err(|error| format!("could not prepare the helper probe buffer: {error}"))?;

    let function = module_base
        .checked_add(probe_rva as usize)
        .ok_or_else(|| "the helper probe address overflowed".to_owned())?;
    let result = run_remote(
        process,
        function,
        buffer.pointer.cast_const(),
        "helper probe",
    )?;
    if result != 1 {
        return Err(format!("the helper probe returned {result} instead of 1"));
    }

    let mut output = HelperProbe::default();
    // SAFETY: `output` is valid writable memory for one HelperProbe.
    unsafe {
        ReadProcessMemory(
            process.raw(),
            buffer.pointer.cast_const(),
            (&mut output as *mut HelperProbe).cast(),
            size_of::<HelperProbe>(),
            None,
        )
    }
    .map_err(|error| format!("could not read the helper probe result: {error}"))?;
    Ok(output)
}

fn free_library_remote(process: &OwnedHandle, module_base: usize) -> Result<(), String> {
    let free_library = system_export(w!("kernel32.dll"), s!("FreeLibrary"))?;
    let result = run_remote(
        process,
        free_library,
        module_base as *const c_void,
        "FreeLibrary",
    )?;
    if result == 0 {
        Err("Explorer refused to unload the helper DLL".into())
    } else {
        Ok(())
    }
}
