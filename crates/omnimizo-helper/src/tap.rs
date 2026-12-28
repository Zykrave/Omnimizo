//! In-process Windows 11 XAML Diagnostics TAP for the taskbar background.
//!
//! Windows 11 paints the taskbar background and top border line inside a WinUI/XAML visual
//! tree (`Taskbar.TaskbarBackground` -> `Rectangle#BackgroundFill` / `BackgroundStroke`) on
//! top of `Shell_TrayWnd`. Calling `SetWindowCompositionAttribute` alone cannot make those
//! layers transparent. This module attaches to Explorer's XAML visual tree through
//! `InitializeXamlDiagnosticsEx`, tracks the taskbar background elements while leaving hover
//! flyouts untouched, hides them via `IUIElement::put_Opacity(0.0)` while Omnimizo is active,
//! and restores their exact original opacity on disable, shutdown, or if the Omnimizo host
//! process terminates unexpectedly.
//!
//! All COM IIDs and vtable slot offsets were verified directly against Windows SDK
//! `10.0.26100.0` (`xamlOM.h`, `ocidl.h`, `objidl.h`, `windows.ui.xaml.h`,
//! `windows.ui.core.h`).

#![allow(unsafe_code, clippy::too_many_arguments, non_snake_case)]

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::tap_ipc::{
    TAP_STATE_EVENT_NAME, TAP_STATE_MAGIC, TAP_STATE_MAPPING_NAME, TAP_STATE_VERSION,
    TapSharedState, TapStatusCode,
};

// ---------------------------------------------------------------------------
// Minimal Win32 / COM FFI (zero external crates)
// ---------------------------------------------------------------------------

type HRESULT = i32;
type BOOL = i32;
type DWORD = u32;
type ULONG = u32;
type HANDLE = *mut c_void;
type HMODULE = *mut c_void;
type BSTR = *mut u16;
type InstanceHandle = u64;

const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const E_FAIL: HRESULT = -2147467259; // 0x80004005
const E_POINTER: HRESULT = -2147467261; // 0x80004003
const E_NOINTERFACE: HRESULT = -2147467262; // 0x80004002
const E_NOTIMPL: HRESULT = -2147467263; // 0x80004001
const CLASS_E_CLASSNOTAVAILABLE: HRESULT = -2147221231; // 0x80040111
const CLASS_E_NOAGGREGATION: HRESULT = -2147221232; // 0x80040110
const RPC_E_WRONG_THREAD: HRESULT = -2147417842; // 0x8001010E
const RPC_E_CHANGED_MODE: HRESULT = -2147417850; // 0x80010106

const COINIT_MULTITHREADED: DWORD = 0x0;
const FILE_MAP_ALL_ACCESS: DWORD = 0xF001F;
const SYNCHRONIZE: DWORD = 0x0010_0000;
const EVENT_MODIFY_STATE: DWORD = 0x0002;
const WAIT_OBJECT_0: DWORD = 0;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: DWORD = 0x4;
const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: DWORD = 0x2;

const CORE_DISPATCHER_PRIORITY_NORMAL: i32 = 0;
const VISUAL_MUTATION_ADD: i32 = 0;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl Guid {
    const fn from_fields(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self {
            data1,
            data2,
            data3,
            data4,
        }
    }
}

/// Custom CLSID identifying Omnimizo's taskbar XAML TAP class object.
const CLSID_OMNIMIZO_TASKBAR_TAP: Guid = Guid::from_fields(
    0x7A4E_C92B,
    0x31D6,
    0x4F88,
    [0x9A, 0x15, 0x62, 0xD8, 0x04, 0xE7, 0xB3, 0x51],
);

const IID_IUNKNOWN: Guid = Guid::from_fields(
    0x0000_0000,
    0x0000,
    0x0000,
    [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
);
const IID_ICLASS_FACTORY: Guid = Guid::from_fields(
    0x0000_0001,
    0x0000,
    0x0000,
    [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
);
const IID_IAGILE_OBJECT: Guid = Guid::from_fields(
    0x94EA_2B94,
    0xE9CC,
    0x49E0,
    [0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90],
);
const IID_IOBJECT_WITH_SITE: Guid = Guid::from_fields(
    0xFC48_01A3,
    0x2BA9,
    0x11CF,
    [0xA2, 0x29, 0x00, 0xAA, 0x00, 0x3D, 0x73, 0x52],
);
const IID_IXAML_DIAGNOSTICS: Guid = Guid::from_fields(
    0x18C9_E2B6,
    0x3F43,
    0x4116,
    [0x9F, 0x2B, 0xFF, 0x93, 0x5D, 0x77, 0x70, 0xD2],
);
const IID_IVISUAL_TREE_SERVICE: Guid = Guid::from_fields(
    0xA593_B11A,
    0xD17F,
    0x48BB,
    [0x8F, 0x66, 0x83, 0x91, 0x07, 0x31, 0xC8, 0xA5],
);
const IID_IVISUAL_TREE_SERVICE_CALLBACK: Guid = Guid::from_fields(
    0xAA7A_8931,
    0x80E4,
    0x4FEC,
    [0x8F, 0x3B, 0x55, 0x3F, 0x87, 0xB4, 0x96, 0x6E],
);
const IID_IVISUAL_TREE_SERVICE_CALLBACK2: Guid = Guid::from_fields(
    0xBAD9_EB88,
    0xAE77,
    0x4397,
    [0xB9, 0x48, 0x5F, 0xA2, 0xDB, 0x0A, 0x19, 0xEA],
);
const IID_IUI_ELEMENT: Guid = Guid::from_fields(
    0x676D_0BE9,
    0xB65C,
    0x41C6,
    [0xBA, 0x40, 0x58, 0xCF, 0x87, 0xF2, 0x01, 0xC1],
);
const IID_ICORE_DISPATCHER: Guid = Guid::from_fields(
    0x60DB_2FA8,
    0xB705,
    0x4FDE,
    [0xA7, 0xD6, 0xEB, 0xBB, 0x18, 0x91, 0xD3, 0x9E],
);
const IID_IDISPATCHED_HANDLER: Guid = Guid::from_fields(
    0xD1F2_76C4,
    0x98D8,
    0x4636,
    [0xBF, 0x49, 0xEB, 0x79, 0x50, 0x75, 0x48, 0xE9],
);

#[repr(C)]
#[derive(Clone, Copy)]
struct SourceInfo {
    file_name: BSTR,
    line_number: u32,
    column_number: u32,
    char_position: u32,
    hash: BSTR,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ParentChildRelation {
    parent: InstanceHandle,
    child: InstanceHandle,
    child_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VisualElement {
    handle: InstanceHandle,
    src_info: SourceInfo,
    element_type: BSTR,
    name: BSTR,
    num_children: u32,
}

type InitializeXamlDiagnosticsExFn = unsafe extern "system" fn(
    end_point_name: *const u16,
    pid: DWORD,
    wsz_dll_xaml_diagnostics: *const u16,
    wsz_tap_dll_name: *const u16,
    tap_clsid: Guid,
    wsz_initialization_data: *const u16,
) -> HRESULT;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: HANDLE) -> BOOL;
    fn GetCurrentProcessId() -> DWORD;
    fn GetModuleHandleW(name: *const u16) -> HMODULE;
    fn LoadLibraryW(name: *const u16) -> HMODULE;
    fn GetProcAddress(module: HMODULE, name: *const u8) -> *mut c_void;
    fn GetModuleHandleExW(flags: DWORD, name: *const u16, module: *mut HMODULE) -> BOOL;
    fn GetModuleFileNameW(module: HMODULE, filename: *mut u16, size: DWORD) -> DWORD;
    fn OpenFileMappingW(access: DWORD, inherit: BOOL, name: *const u16) -> HANDLE;
    fn MapViewOfFile(
        mapping: HANDLE,
        access: DWORD,
        offset_high: DWORD,
        offset_low: DWORD,
        bytes: usize,
    ) -> *mut c_void;
    fn UnmapViewOfFile(base: *const c_void) -> BOOL;
    fn OpenEventW(access: DWORD, inherit: BOOL, name: *const u16) -> HANDLE;
    fn SetEvent(event: HANDLE) -> BOOL;
    fn OpenProcess(access: DWORD, inherit: BOOL, pid: DWORD) -> HANDLE;
    fn WaitForSingleObject(handle: HANDLE, timeout_ms: DWORD) -> DWORD;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, coinit: DWORD) -> HRESULT;
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysStringLen(bstr: BSTR) -> u32;
}

fn wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(core::iter::once(0)).collect()
}

unsafe fn bstr_to_string(bstr: BSTR) -> String {
    if bstr.is_null() {
        return String::new();
    }
    // SAFETY: Caller guarantees `bstr` is either null or a valid BSTR for this callback.
    let len = unsafe { SysStringLen(bstr) } as usize;
    if len == 0 {
        return String::new();
    }
    // SAFETY: `bstr` points to `len` readable UTF-16 code units.
    let slice = unsafe { core::slice::from_raw_parts(bstr, len) };
    String::from_utf16_lossy(slice)
}

unsafe fn com_query_interface(obj: *mut c_void, iid: &Guid, out: *mut *mut c_void) -> HRESULT {
    if obj.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: Valid COM objects start with a pointer to their vtable whose slot 0 is
    // `IUnknown::QueryInterface`.
    unsafe {
        let vtbl = *(obj.cast::<*const *const c_void>());
        let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT =
            core::mem::transmute(*vtbl.add(0));
        qi(obj, iid, out)
    }
}

unsafe fn com_add_ref(obj: *mut c_void) -> ULONG {
    if obj.is_null() {
        return 0;
    }
    // SAFETY: Slot 1 of every COM vtable is `IUnknown::AddRef`.
    unsafe {
        let vtbl = *(obj.cast::<*const *const c_void>());
        let add_ref: unsafe extern "system" fn(*mut c_void) -> ULONG =
            core::mem::transmute(*vtbl.add(1));
        add_ref(obj)
    }
}

unsafe fn com_release(obj: *mut c_void) -> ULONG {
    if obj.is_null() {
        return 0;
    }
    // SAFETY: Slot 2 of every COM vtable is `IUnknown::Release`.
    unsafe {
        let vtbl = *(obj.cast::<*const *const c_void>());
        let release: unsafe extern "system" fn(*mut c_void) -> ULONG =
            core::mem::transmute(*vtbl.add(2));
        release(obj)
    }
}

// ---------------------------------------------------------------------------
// IXamlDiagnostics / IVisualTreeService / IUIElement / ICoreDispatcher calls
// ---------------------------------------------------------------------------

unsafe fn xaml_get_dispatcher(diag: *mut c_void) -> (HRESULT, *mut c_void) {
    let mut dispatcher: *mut c_void = null_mut();
    // SAFETY: Slot 3 of `IXamlDiagnostics` is `GetDispatcher`.
    let hr = unsafe {
        let vtbl = *(diag.cast::<*const *const c_void>());
        let func: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
            core::mem::transmute(*vtbl.add(3));
        func(diag, &mut dispatcher)
    };
    (hr, dispatcher)
}

unsafe fn xaml_get_inspectable(
    diag: *mut c_void,
    handle: InstanceHandle,
) -> (HRESULT, *mut c_void) {
    let mut obj: *mut c_void = null_mut();
    // SAFETY: Slot 6 of `IXamlDiagnostics` is `GetIInspectableFromHandle`.
    let hr = unsafe {
        let vtbl = *(diag.cast::<*const *const c_void>());
        let func: unsafe extern "system" fn(
            *mut c_void,
            InstanceHandle,
            *mut *mut c_void,
        ) -> HRESULT = core::mem::transmute(*vtbl.add(6));
        func(diag, handle, &mut obj)
    };
    (hr, obj)
}

unsafe fn vts_advise(vts: *mut c_void, callback: *mut c_void) -> HRESULT {
    // SAFETY: Slot 3 of `IVisualTreeService` is `AdviseVisualTreeChange`.
    unsafe {
        let vtbl = *(vts.cast::<*const *const c_void>());
        let func: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT =
            core::mem::transmute(*vtbl.add(3));
        func(vts, callback)
    }
}

unsafe fn vts_unadvise(vts: *mut c_void, callback: *mut c_void) -> HRESULT {
    // SAFETY: Slot 4 of `IVisualTreeService` is `UnadviseVisualTreeChange`.
    unsafe {
        let vtbl = *(vts.cast::<*const *const c_void>());
        let func: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT =
            core::mem::transmute(*vtbl.add(4));
        func(vts, callback)
    }
}

unsafe fn uielement_get_opacity(ui_elem: *mut c_void) -> (HRESULT, f64) {
    let mut opacity = 1.0_f64;
    // SAFETY: Slot 9 of `IUIElement` is `get_Opacity` (IUnknown 0..3, IInspectable 3..6,
    // get_DesiredSize 6, get_AllowDrop 7, put_AllowDrop 8, get_Opacity 9).
    let hr = unsafe {
        let vtbl = *(ui_elem.cast::<*const *const c_void>());
        let func: unsafe extern "system" fn(*mut c_void, *mut f64) -> HRESULT =
            core::mem::transmute(*vtbl.add(9));
        func(ui_elem, &mut opacity)
    };
    (hr, opacity)
}

unsafe fn uielement_put_opacity(ui_elem: *mut c_void, value: f64) -> HRESULT {
    // SAFETY: Slot 10 of `IUIElement` is `put_Opacity`.
    unsafe {
        let vtbl = *(ui_elem.cast::<*const *const c_void>());
        let func: unsafe extern "system" fn(*mut c_void, f64) -> HRESULT =
            core::mem::transmute(*vtbl.add(10));
        func(ui_elem, value)
    }
}

unsafe fn dispatcher_run_async(dispatcher: *mut c_void, handler: *mut c_void) -> HRESULT {
    let mut async_action: *mut c_void = null_mut();
    // SAFETY: Slot 8 of `ICoreDispatcher` is `RunAsync` (IUnknown 0..3, IInspectable 3..6,
    // get_HasThreadAccess 6, ProcessEvents 7, RunAsync 8).
    let hr = unsafe {
        let vtbl = *(dispatcher.cast::<*const *const c_void>());
        let func: unsafe extern "system" fn(
            *mut c_void,
            i32,
            *mut c_void,
            *mut *mut c_void,
        ) -> HRESULT = core::mem::transmute(*vtbl.add(8));
        func(
            dispatcher,
            CORE_DISPATCHER_PRIORITY_NORMAL,
            handler,
            &mut async_action,
        )
    };
    if !async_action.is_null() {
        // SAFETY: We own the returned `IAsyncAction` reference and do not need to keep it.
        unsafe {
            com_release(async_action);
        }
    }
    hr
}

// ---------------------------------------------------------------------------
// Global TAP state (single active session inside explorer.exe)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct NodeMeta {
    parent: InstanceHandle,
    element_type: String,
    name: String,
}

#[derive(Clone, Copy, Debug)]
enum TargetKind {
    Fill,
    Stroke,
}

#[derive(Clone, Copy, Debug)]
struct TrackedTarget {
    kind: TargetKind,
    original_opacity: Option<f64>,
}

struct TreeState {
    nodes: HashMap<InstanceHandle, NodeMeta>,
    targets: HashMap<InstanceHandle, TrackedTarget>,
}

impl TreeState {
    fn new() -> Self {
        Self {
            nodes: HashMap::new(),
            targets: HashMap::new(),
        }
    }

    fn is_taskbar_target(&self, handle: InstanceHandle) -> Option<TargetKind> {
        let node = self.nodes.get(&handle)?;
        let kind = match node.name.as_str() {
            "BackgroundFill" => TargetKind::Fill,
            "BackgroundStroke" => TargetKind::Stroke,
            _ => return None,
        };
        let mut cursor = node.parent;
        let mut saw_taskbar_bg = false;
        for _ in 0..16 {
            if cursor == 0 {
                break;
            }
            let Some(parent) = self.nodes.get(&cursor) else {
                break;
            };
            if parent.name.contains("Flyout") || parent.name.contains("Hover") {
                return None;
            }
            if parent.element_type.ends_with("TaskbarBackground") {
                saw_taskbar_bg = true;
            }
            cursor = parent.parent;
        }
        saw_taskbar_bg.then_some(kind)
    }

    fn rebuild_targets(&mut self) -> Vec<(InstanceHandle, TargetKind)> {
        let mut found = Vec::new();
        for &handle in self.nodes.keys() {
            if let Some(kind) = self.is_taskbar_target(handle) {
                found.push((handle, kind));
            }
        }
        self.targets
            .retain(|handle, _| found.iter().any(|(h, _)| h == handle));
        for &(handle, kind) in &found {
            self.targets.entry(handle).or_insert(TrackedTarget {
                kind,
                original_opacity: None,
            });
        }
        found
    }
}

struct ComPointers {
    diagnostics: usize,
    vts: usize,
    dispatcher: usize,
    callback: usize,
}

static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);
static TAP_STARTED: AtomicBool = AtomicBool::new(false);
static TAP_STOPPING: AtomicBool = AtomicBool::new(false);
static LAST_HRESULT: AtomicI32 = AtomicI32::new(0);
static LAST_STATUS: AtomicU32 = AtomicU32::new(0);
static LAST_ELEMENTS: AtomicU32 = AtomicU32::new(0);
static SHARED_ENABLED: AtomicU32 = AtomicU32::new(0);
static SHARED_HIDE_STROKE: AtomicU32 = AtomicU32::new(1);
static SHARED_REVISION: AtomicU64 = AtomicU64::new(0);
static COM_PTRS: AtomicUsize = AtomicUsize::new(0);
static WATCHER_THREAD: OnceLock<Mutex<Option<JoinHandle<()>>>> = OnceLock::new();
static TREE_STATE: OnceLock<Mutex<TreeState>> = OnceLock::new();

fn tree_state() -> &'static Mutex<TreeState> {
    TREE_STATE.get_or_init(|| Mutex::new(TreeState::new()))
}

fn watcher_slot() -> &'static Mutex<Option<JoinHandle<()>>> {
    WATCHER_THREAD.get_or_init(|| Mutex::new(None))
}

struct MappedShared {
    mapping: HANDLE,
    view: *mut TapSharedState,
    event: HANDLE,
}

impl MappedShared {
    fn open() -> Option<Self> {
        let map_name = wide_null(TAP_STATE_MAPPING_NAME);
        // SAFETY: `map_name` is NUL-terminated.
        let mapping = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, map_name.as_ptr()) };
        if mapping.is_null() {
            return None;
        }
        // SAFETY: `mapping` is a valid file mapping handle.
        let view = unsafe {
            MapViewOfFile(
                mapping,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                size_of::<TapSharedState>(),
            )
        };
        if view.is_null() {
            // SAFETY: `mapping` is owned here and closed on error.
            unsafe {
                let _ = CloseHandle(mapping);
            }
            return None;
        }
        let state_ptr = view.cast::<TapSharedState>();
        // SAFETY: `state_ptr` points to a mapped `TapSharedState` of exact size.
        let valid = unsafe {
            (*state_ptr).magic.load(Ordering::Acquire) == TAP_STATE_MAGIC
                && (*state_ptr).version.load(Ordering::Acquire) == TAP_STATE_VERSION
        };
        if !valid {
            // SAFETY: Clean up mapping on version/magic mismatch.
            unsafe {
                let _ = UnmapViewOfFile(view);
                let _ = CloseHandle(mapping);
            }
            return None;
        }
        let event_name = wide_null(TAP_STATE_EVENT_NAME);
        // SAFETY: `event_name` is NUL-terminated.
        let event = unsafe { OpenEventW(SYNCHRONIZE | EVENT_MODIFY_STATE, 0, event_name.as_ptr()) };
        Some(Self {
            mapping,
            view: state_ptr,
            event,
        })
    }

    fn state(&self) -> &TapSharedState {
        // SAFETY: `self.view` stays mapped and valid for the lifetime of `self`.
        unsafe { &*self.view }
    }
}

impl Drop for MappedShared {
    fn drop(&mut self) {
        // SAFETY: Handles and view are owned by `self` and released once.
        unsafe {
            if !self.event.is_null() {
                let _ = CloseHandle(self.event);
            }
            if !self.view.is_null() {
                let _ = UnmapViewOfFile(self.view.cast());
            }
            if !self.mapping.is_null() {
                let _ = CloseHandle(self.mapping);
            }
        }
    }
}

fn store_com_ptrs(ptrs: ComPointers) {
    let boxed = Box::into_raw(Box::new(ptrs)) as usize;
    let old = COM_PTRS.swap(boxed, Ordering::SeqCst);
    if old != 0 {
        release_com_ptrs(old);
    }
}

fn release_com_ptrs(raw: usize) {
    if raw == 0 {
        return;
    }
    // SAFETY: `raw` was produced by `Box::into_raw` inside `store_com_ptrs`.
    let ptrs = unsafe { Box::from_raw(raw as *mut ComPointers) };
    // SAFETY: Each stored pointer was retained by `AddRef` or `QueryInterface`.
    unsafe {
        if ptrs.vts != 0 && ptrs.callback != 0 {
            let _ = vts_unadvise(ptrs.vts as *mut c_void, ptrs.callback as *mut c_void);
        }
        if ptrs.dispatcher != 0 {
            com_release(ptrs.dispatcher as *mut c_void);
        }
        if ptrs.vts != 0 {
            com_release(ptrs.vts as *mut c_void);
        }
        if ptrs.diagnostics != 0 {
            com_release(ptrs.diagnostics as *mut c_void);
        }
        if ptrs.callback != 0 {
            com_release(ptrs.callback as *mut c_void);
        }
    }
}

fn host_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return true;
    }
    // SAFETY: Opens a synchronize-only handle to check if the host process exited.
    let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return false;
    }
    // SAFETY: `handle` is valid and closed right after the non-blocking wait.
    let wait = unsafe { WaitForSingleObject(handle, 0) };
    // SAFETY: `handle` is closed exactly once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    wait != WAIT_OBJECT_0
}

fn apply_on_ui_thread(hide_fill: bool, hide_stroke: bool) {
    let raw = COM_PTRS.load(Ordering::SeqCst);
    if raw == 0 {
        return;
    }
    // SAFETY: `raw` remains valid until `release_com_ptrs` runs on teardown.
    let diag = unsafe { (*(raw as *const ComPointers)).diagnostics as *mut c_void };
    if diag.is_null() {
        return;
    }

    let targets: Vec<(InstanceHandle, TargetKind, Option<f64>)> = {
        let Ok(mut state) = tree_state().lock() else {
            return;
        };
        let found = state.rebuild_targets();
        LAST_ELEMENTS.store(found.len() as u32, Ordering::SeqCst);
        found
            .into_iter()
            .map(|(handle, kind)| {
                let original = state.targets.get(&handle).and_then(|t| t.original_opacity);
                (handle, kind, original)
            })
            .collect()
    };

    let mut updates: Vec<(InstanceHandle, f64)> = Vec::new();
    let mut last_hr = S_OK;
    for (handle, kind, original_opacity) in targets {
        // SAFETY: `diag` is a live `IXamlDiagnostics` interface pointer.
        let (hr, inspectable) = unsafe { xaml_get_inspectable(diag, handle) };
        if hr < 0 || inspectable.is_null() {
            last_hr = hr;
            continue;
        }
        let mut ui_elem: *mut c_void = null_mut();
        // SAFETY: `inspectable` is a live COM pointer obtained above.
        let qi_hr = unsafe { com_query_interface(inspectable, &IID_IUI_ELEMENT, &mut ui_elem) };
        // SAFETY: Release `inspectable` now that we queried `IUIElement`.
        unsafe {
            com_release(inspectable);
        }
        if qi_hr < 0 || ui_elem.is_null() {
            last_hr = qi_hr;
            continue;
        }

        let baseline = if let Some(saved) = original_opacity {
            saved
        } else {
            // SAFETY: `ui_elem` is a live `IUIElement` pointer on the UI thread.
            let (get_hr, current) = unsafe { uielement_get_opacity(ui_elem) };
            let saved = if get_hr >= 0 { current } else { 1.0 };
            updates.push((handle, saved));
            saved
        };

        let should_hide = match kind {
            TargetKind::Fill => hide_fill,
            TargetKind::Stroke => hide_fill && hide_stroke,
        };
        let desired = if should_hide { 0.0 } else { baseline };
        // SAFETY: `ui_elem` is a live `IUIElement` pointer on the UI thread.
        let put_hr = unsafe { uielement_put_opacity(ui_elem, desired) };
        if put_hr < 0 {
            last_hr = put_hr;
        }
        // SAFETY: Release `ui_elem` exactly once.
        unsafe {
            com_release(ui_elem);
        }
    }

    if !updates.is_empty()
        && let Ok(mut state) = tree_state().lock()
    {
        for (handle, saved) in updates {
            if let Some(target) = state.targets.get_mut(&handle) {
                target.original_opacity = Some(saved);
            }
        }
    }

    LAST_HRESULT.store(last_hr, Ordering::SeqCst);
}

fn dispatch_apply(hide_fill: bool, hide_stroke: bool, revision: u64) {
    let raw = COM_PTRS.load(Ordering::SeqCst);
    if raw == 0 {
        return;
    }
    // SAFETY: `raw` remains valid until teardown joins the watcher thread.
    let dispatcher = unsafe { (*(raw as *const ComPointers)).dispatcher as *mut c_void };
    if dispatcher.is_null() {
        return;
    }
    let handler = DispatchedHandler::new(ApplyTask::Apply {
        hide_fill,
        hide_stroke,
        revision,
    });
    // SAFETY: `dispatcher` is a live `ICoreDispatcher`; `handler` has refcount 1 and is
    // released below after `RunAsync` takes its own reference.
    unsafe {
        let hr = dispatcher_run_async(dispatcher, handler.cast());
        if hr < 0 {
            LAST_HRESULT.store(hr, Ordering::SeqCst);
        }
        com_release(handler.cast());
    }
}

fn dispatch_advise() {
    let raw = COM_PTRS.load(Ordering::SeqCst);
    if raw == 0 {
        return;
    }
    // SAFETY: `raw` remains valid until teardown joins the watcher thread.
    let (dispatcher, vts, callback) = unsafe {
        let ptrs = &*(raw as *const ComPointers);
        (ptrs.dispatcher, ptrs.vts, ptrs.callback)
    };
    if dispatcher == 0 || vts == 0 || callback == 0 {
        return;
    }
    let handler = DispatchedHandler::new(ApplyTask::Advise);
    // SAFETY: `dispatcher` is live; `handler` has refcount 1 and is released after `RunAsync`.
    unsafe {
        let hr = dispatcher_run_async(dispatcher as *mut c_void, handler.cast());
        if hr < 0 {
            LAST_HRESULT.store(hr, Ordering::SeqCst);
        }
        com_release(handler.cast());
    }
}

fn publish_status(shared: Option<&MappedShared>, applied_rev: Option<u64>) {
    let Some(shared) = shared else {
        return;
    };
    let state = shared.state();
    state
        .status
        .store(LAST_STATUS.load(Ordering::SeqCst), Ordering::Release);
    state
        .elements_found
        .store(LAST_ELEMENTS.load(Ordering::SeqCst), Ordering::Release);
    state
        .last_hresult
        .store(LAST_HRESULT.load(Ordering::SeqCst), Ordering::Release);
    if let Some(rev) = applied_rev {
        state.applied_revision.store(rev, Ordering::Release);
    }
}

fn spawn_watcher() {
    let Ok(mut slot) = watcher_slot().lock() else {
        return;
    };
    if slot.is_some() {
        return;
    }
    let handle = thread::spawn(|| {
        let mut last_applied_rev = 0u64;
        let mut shared = MappedShared::open();

        while !TAP_STOPPING.load(Ordering::SeqCst) {
            if shared.is_none() {
                shared = MappedShared::open();
            }

            if let Some(mapped) = shared.as_ref() {
                let state = mapped.state();
                let enabled = state.enabled.load(Ordering::Acquire) != 0;
                let hide_stroke = state.hide_stroke.load(Ordering::Acquire) != 0;
                let shutdown = state.shutdown.load(Ordering::Acquire) != 0;
                let rev = state.revision.load(Ordering::Acquire);
                let host_pid = state.host_pid.load(Ordering::Acquire);

                if shutdown || !host_process_alive(host_pid) {
                    SHARED_ENABLED.store(0, Ordering::SeqCst);
                    dispatch_apply(false, false, rev);
                    thread::sleep(Duration::from_millis(120));
                    publish_status(shared.as_ref(), Some(rev));
                    break;
                }

                SHARED_ENABLED.store(u32::from(enabled), Ordering::SeqCst);
                SHARED_HIDE_STROKE.store(u32::from(hide_stroke), Ordering::SeqCst);
                SHARED_REVISION.store(rev, Ordering::SeqCst);

                if rev != last_applied_rev || enabled {
                    dispatch_apply(enabled, hide_stroke, rev);
                    last_applied_rev = rev;
                    publish_status(shared.as_ref(), Some(rev));
                } else {
                    publish_status(shared.as_ref(), None);
                }

                if !mapped.event.is_null() {
                    // SAFETY: `mapped.event` is a valid event handle with `SYNCHRONIZE`.
                    unsafe {
                        let _ = WaitForSingleObject(mapped.event, 250);
                    }
                } else {
                    thread::sleep(Duration::from_millis(250));
                }
            } else {
                thread::sleep(Duration::from_millis(250));
            }
        }
    });
    *slot = Some(handle);
}

// ---------------------------------------------------------------------------
// DispatchedHandler (IDispatchedHandler + IAgileObject)
// ---------------------------------------------------------------------------

enum ApplyTask {
    Apply {
        hide_fill: bool,
        hide_stroke: bool,
        revision: u64,
    },
    Advise,
}

#[repr(C)]
struct DispatchedHandlerVtbl {
    query_interface:
        unsafe extern "system" fn(*mut DispatchedHandler, *const Guid, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut DispatchedHandler) -> ULONG,
    release: unsafe extern "system" fn(*mut DispatchedHandler) -> ULONG,
    invoke: unsafe extern "system" fn(*mut DispatchedHandler) -> HRESULT,
}

static DISPATCHED_HANDLER_VTBL: DispatchedHandlerVtbl = DispatchedHandlerVtbl {
    query_interface: handler_qi,
    add_ref: handler_add_ref,
    release: handler_release,
    invoke: handler_invoke,
};

#[repr(C)]
struct DispatchedHandler {
    vtbl: *const DispatchedHandlerVtbl,
    refs: AtomicU32,
    task: ApplyTask,
}

impl DispatchedHandler {
    fn new(task: ApplyTask) -> *mut Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Box::into_raw(Box::new(Self {
            vtbl: &DISPATCHED_HANDLER_VTBL,
            refs: AtomicU32::new(1),
            task,
        }))
    }
}

unsafe extern "system" fn handler_qi(
    this: *mut DispatchedHandler,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: `riid` and `ppv` are non-null COM parameters.
    let iid = unsafe { *riid };
    if iid == IID_IUNKNOWN || iid == IID_IDISPATCHED_HANDLER || iid == IID_IAGILE_OBJECT {
        // SAFETY: `ppv` is writable and `this` is valid.
        unsafe {
            *ppv = this.cast();
            handler_add_ref(this);
        }
        S_OK
    } else {
        // SAFETY: Clear output pointer on failure per COM contract.
        unsafe {
            *ppv = null_mut();
        }
        E_NOINTERFACE
    }
}

unsafe extern "system" fn handler_add_ref(this: *mut DispatchedHandler) -> ULONG {
    // SAFETY: `this` is live while its refcount > 0.
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn handler_release(this: *mut DispatchedHandler) -> ULONG {
    // SAFETY: `this` was allocated via `Box::into_raw` and freed once refs hit 0.
    let remaining = unsafe { (*this).refs.fetch_sub(1, Ordering::Release) - 1 };
    if remaining == 0 {
        core::sync::atomic::fence(Ordering::Acquire);
        // SAFETY: No other references exist.
        unsafe {
            drop(Box::from_raw(this));
        }
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
    remaining
}

unsafe extern "system" fn handler_invoke(this: *mut DispatchedHandler) -> HRESULT {
    // SAFETY: `this` is live for the duration of `Invoke`.
    match unsafe { &(*this).task } {
        ApplyTask::Apply {
            hide_fill,
            hide_stroke,
            revision: _,
        } => {
            apply_on_ui_thread(*hide_fill, *hide_stroke);
        }
        ApplyTask::Advise => {
            let raw = COM_PTRS.load(Ordering::SeqCst);
            if raw != 0 {
                // SAFETY: `raw` is live until teardown.
                let (vts, callback) = unsafe {
                    let ptrs = &*(raw as *const ComPointers);
                    (ptrs.vts, ptrs.callback)
                };
                if vts != 0 && callback != 0 {
                    // SAFETY: Called on the XAML UI thread.
                    let hr = unsafe { vts_advise(vts as *mut c_void, callback as *mut c_void) };
                    LAST_HRESULT.store(hr, Ordering::SeqCst);
                    if hr >= 0 {
                        LAST_STATUS.store(TapStatusCode::Active as u32, Ordering::SeqCst);
                    } else {
                        LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
                    }
                }
            }
        }
    }
    S_OK
}

// ---------------------------------------------------------------------------
// TaskbarTap COM object (IObjectWithSite + IVisualTreeServiceCallback2)
// ---------------------------------------------------------------------------

#[repr(C)]
struct ObjectWithSiteVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> ULONG,
    release: unsafe extern "system" fn(*mut c_void) -> ULONG,
    set_site: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    get_site: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct VisualTreeCallback2Vtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> ULONG,
    release: unsafe extern "system" fn(*mut c_void) -> ULONG,
    on_visual_tree_change:
        unsafe extern "system" fn(*mut c_void, ParentChildRelation, VisualElement, i32) -> HRESULT,
    on_element_state_changed:
        unsafe extern "system" fn(*mut c_void, InstanceHandle, i32, *const u16) -> HRESULT,
}

static SITE_VTBL: ObjectWithSiteVtbl = ObjectWithSiteVtbl {
    query_interface: tap_site_qi,
    add_ref: tap_site_add_ref,
    release: tap_site_release,
    set_site: tap_set_site,
    get_site: tap_get_site,
};

static CALLBACK_VTBL: VisualTreeCallback2Vtbl = VisualTreeCallback2Vtbl {
    query_interface: tap_cb_qi,
    add_ref: tap_cb_add_ref,
    release: tap_cb_release,
    on_visual_tree_change: tap_on_visual_tree_change,
    on_element_state_changed: tap_on_element_state_changed,
};

#[repr(C)]
struct TaskbarTap {
    site_vtbl: *const ObjectWithSiteVtbl,
    cb_vtbl: *const VisualTreeCallback2Vtbl,
    refs: AtomicU32,
    site: AtomicUsize,
}

impl TaskbarTap {
    fn new() -> *mut Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Box::into_raw(Box::new(Self {
            site_vtbl: &SITE_VTBL,
            cb_vtbl: &CALLBACK_VTBL,
            refs: AtomicU32::new(1),
            site: AtomicUsize::new(0),
        }))
    }

    unsafe fn from_cb(cb: *mut c_void) -> *mut Self {
        // SAFETY: `cb` points to the `cb_vtbl` field of a `TaskbarTap`.
        unsafe {
            cb.cast::<u8>()
                .sub(core::mem::offset_of!(Self, cb_vtbl))
                .cast()
        }
    }

    fn cb_ptr(this: *mut Self) -> *mut c_void {
        // SAFETY: Returns pointer to the embedded `cb_vtbl` sub-object.
        unsafe { core::ptr::addr_of_mut!((*this).cb_vtbl).cast() }
    }
}

unsafe fn tap_qi(this: *mut TaskbarTap, riid: *const Guid, ppv: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: `riid` and `ppv` are non-null COM parameters.
    let iid = unsafe { *riid };
    if iid == IID_IUNKNOWN || iid == IID_IOBJECT_WITH_SITE {
        // SAFETY: `ppv` is writable.
        unsafe {
            *ppv = this.cast();
            tap_add_ref(this);
        }
        S_OK
    } else if iid == IID_IVISUAL_TREE_SERVICE_CALLBACK || iid == IID_IVISUAL_TREE_SERVICE_CALLBACK2
    {
        // SAFETY: `ppv` is writable.
        unsafe {
            *ppv = TaskbarTap::cb_ptr(this);
            tap_add_ref(this);
        }
        S_OK
    } else {
        // SAFETY: Clear output pointer on failure per COM contract.
        unsafe {
            *ppv = null_mut();
        }
        E_NOINTERFACE
    }
}

unsafe fn tap_add_ref(this: *mut TaskbarTap) -> ULONG {
    // SAFETY: `this` is live while refcount > 0.
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe fn tap_release(this: *mut TaskbarTap) -> ULONG {
    // SAFETY: Freed once refs reach 0.
    let remaining = unsafe { (*this).refs.fetch_sub(1, Ordering::Release) - 1 };
    if remaining == 0 {
        core::sync::atomic::fence(Ordering::Acquire);
        // SAFETY: Release saved site if any, then free `this`.
        unsafe {
            let site = (*this).site.swap(0, Ordering::SeqCst);
            if site != 0 {
                com_release(site as *mut c_void);
            }
            drop(Box::from_raw(this));
        }
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
    remaining
}

unsafe extern "system" fn tap_site_qi(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: Primary vtable pointer equals `*mut TaskbarTap`.
    unsafe { tap_qi(this.cast(), riid, ppv) }
}
unsafe extern "system" fn tap_site_add_ref(this: *mut c_void) -> ULONG {
    // SAFETY: Primary vtable pointer equals `*mut TaskbarTap`.
    unsafe { tap_add_ref(this.cast()) }
}
unsafe extern "system" fn tap_site_release(this: *mut c_void) -> ULONG {
    // SAFETY: Primary vtable pointer equals `*mut TaskbarTap`.
    unsafe { tap_release(this.cast()) }
}
unsafe extern "system" fn tap_cb_qi(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: Secondary vtable pointer adjusts back to `*mut TaskbarTap`.
    unsafe { tap_qi(TaskbarTap::from_cb(this), riid, ppv) }
}
unsafe extern "system" fn tap_cb_add_ref(this: *mut c_void) -> ULONG {
    // SAFETY: Secondary vtable pointer adjusts back to `*mut TaskbarTap`.
    unsafe { tap_add_ref(TaskbarTap::from_cb(this)) }
}
unsafe extern "system" fn tap_cb_release(this: *mut c_void) -> ULONG {
    // SAFETY: Secondary vtable pointer adjusts back to `*mut TaskbarTap`.
    unsafe { tap_release(TaskbarTap::from_cb(this)) }
}

unsafe extern "system" fn tap_get_site(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: `this` is valid `*mut TaskbarTap`.
    let site = unsafe { (*(this.cast::<TaskbarTap>())).site.load(Ordering::SeqCst) };
    if site == 0 {
        // SAFETY: Clear output pointer when no site is set.
        unsafe {
            *ppv = null_mut();
        }
        return E_FAIL;
    }
    // SAFETY: `site` is a retained COM interface pointer.
    unsafe { com_query_interface(site as *mut c_void, &*riid, ppv) }
}

unsafe extern "system" fn tap_set_site(this: *mut c_void, site: *mut c_void) -> HRESULT {
    let tap = this.cast::<TaskbarTap>();
    if !site.is_null() {
        // SAFETY: Retain new site pointer.
        unsafe {
            com_add_ref(site);
        }
    }
    // SAFETY: `tap` is valid.
    let old_site = unsafe { (*tap).site.swap(site as usize, Ordering::SeqCst) };
    if old_site != 0 {
        // SAFETY: Release previously stored site pointer.
        unsafe {
            com_release(old_site as *mut c_void);
        }
    }

    if site.is_null() {
        TAP_STOPPING.store(true, Ordering::SeqCst);
        let old = COM_PTRS.swap(0, Ordering::SeqCst);
        if old != 0 {
            release_com_ptrs(old);
        }
        LAST_STATUS.store(TapStatusCode::Idle as u32, Ordering::SeqCst);
        return S_OK;
    }

    LAST_STATUS.store(TapStatusCode::Initializing as u32, Ordering::SeqCst);
    TAP_STOPPING.store(false, Ordering::SeqCst);

    let mut diag: *mut c_void = null_mut();
    // SAFETY: Query `IXamlDiagnostics` from the supplied site.
    let diag_hr = unsafe { com_query_interface(site, &IID_IXAML_DIAGNOSTICS, &mut diag) };
    if diag_hr < 0 || diag.is_null() {
        LAST_HRESULT.store(diag_hr, Ordering::SeqCst);
        LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
        return diag_hr;
    }

    let mut vts: *mut c_void = null_mut();
    // SAFETY: Query `IVisualTreeService` from the supplied site.
    let vts_hr = unsafe { com_query_interface(site, &IID_IVISUAL_TREE_SERVICE, &mut vts) };
    if vts_hr < 0 || vts.is_null() {
        // SAFETY: Release `diag` on failure.
        unsafe {
            com_release(diag);
        }
        LAST_HRESULT.store(vts_hr, Ordering::SeqCst);
        LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
        return vts_hr;
    }

    let mut dispatcher: *mut c_void = null_mut();
    // SAFETY: Retrieve optional dispatcher and QI `ICoreDispatcher`.
    let (disp_hr, disp_inspectable) = unsafe { xaml_get_dispatcher(diag) };
    if disp_hr >= 0 && !disp_inspectable.is_null() {
        // SAFETY: Query `ICoreDispatcher`.
        let _ = unsafe {
            com_query_interface(disp_inspectable, &IID_ICORE_DISPATCHER, &mut dispatcher)
        };
        // SAFETY: Release the raw inspectable pointer.
        unsafe {
            com_release(disp_inspectable);
        }
    }

    let cb = TaskbarTap::cb_ptr(tap);
    // SAFETY: Keep a reference to our callback interface inside `ComPointers`.
    unsafe {
        com_add_ref(cb);
    }

    store_com_ptrs(ComPointers {
        diagnostics: diag as usize,
        vts: vts as usize,
        dispatcher: dispatcher as usize,
        callback: cb as usize,
    });

    // SAFETY: Register for visual tree mutations.
    let advise_hr = unsafe { vts_advise(vts, cb) };
    if advise_hr == RPC_E_WRONG_THREAD && !dispatcher.is_null() {
        dispatch_advise();
    } else {
        LAST_HRESULT.store(advise_hr, Ordering::SeqCst);
        if advise_hr >= 0 {
            LAST_STATUS.store(TapStatusCode::Active as u32, Ordering::SeqCst);
        } else {
            LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
        }
    }

    spawn_watcher();
    S_OK
}

unsafe extern "system" fn tap_on_visual_tree_change(
    _this: *mut c_void,
    relation: ParentChildRelation,
    element: VisualElement,
    mutation_type: i32,
) -> HRESULT {
    let mut should_apply = false;
    if let Ok(mut state) = tree_state().lock() {
        if mutation_type == VISUAL_MUTATION_ADD {
            // SAFETY: Callback guarantees BSTR pointers remain valid for this call.
            let element_type = unsafe { bstr_to_string(element.element_type) };
            // SAFETY: Callback guarantees BSTR pointers remain valid for this call.
            let name = unsafe { bstr_to_string(element.name) };
            let parent = if relation.parent != 0 {
                relation.parent
            } else {
                0
            };
            state.nodes.insert(
                element.handle,
                NodeMeta {
                    parent,
                    element_type,
                    name: name.clone(),
                },
            );
            if name == "BackgroundFill" || name == "BackgroundStroke" {
                should_apply = true;
            }
            let found = state.rebuild_targets();
            LAST_ELEMENTS.store(found.len() as u32, Ordering::SeqCst);
        } else {
            state.nodes.remove(&element.handle);
            state.targets.remove(&element.handle);
            let found = state.rebuild_targets();
            LAST_ELEMENTS.store(found.len() as u32, Ordering::SeqCst);
        }
    }

    if should_apply && SHARED_ENABLED.load(Ordering::SeqCst) != 0 {
        // `OnVisualTreeChange` runs on the XAML UI thread, so apply immediately to avoid flash.
        let hide_stroke = SHARED_HIDE_STROKE.load(Ordering::SeqCst) != 0;
        apply_on_ui_thread(true, hide_stroke);
    }

    S_OK
}

unsafe extern "system" fn tap_on_element_state_changed(
    _this: *mut c_void,
    _element: InstanceHandle,
    _state: i32,
    _context: *const u16,
) -> HRESULT {
    S_OK
}

// ---------------------------------------------------------------------------
// IClassFactory
// ---------------------------------------------------------------------------

#[repr(C)]
struct ClassFactoryVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> ULONG,
    release: unsafe extern "system" fn(*mut c_void) -> ULONG,
    create_instance: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> HRESULT,
    lock_server: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

static CLASS_FACTORY_VTBL: ClassFactoryVtbl = ClassFactoryVtbl {
    query_interface: cf_qi,
    add_ref: cf_add_ref,
    release: cf_release,
    create_instance: cf_create_instance,
    lock_server: cf_lock_server,
};

#[repr(C)]
struct ClassFactory {
    vtbl: *const ClassFactoryVtbl,
}

// SAFETY: `ClassFactory` only stores an immutable pointer to the static `CLASS_FACTORY_VTBL`.
unsafe impl Sync for ClassFactory {}

static CLASS_FACTORY: ClassFactory = ClassFactory {
    vtbl: &CLASS_FACTORY_VTBL,
};

unsafe extern "system" fn cf_qi(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: `riid` and `ppv` are non-null COM parameters.
    let iid = unsafe { *riid };
    if iid == IID_IUNKNOWN || iid == IID_ICLASS_FACTORY {
        // SAFETY: `ppv` is writable and `CLASS_FACTORY` is static.
        unsafe {
            *ppv = this;
        }
        S_OK
    } else {
        // SAFETY: Clear output pointer on failure per COM contract.
        unsafe {
            *ppv = null_mut();
        }
        E_NOINTERFACE
    }
}

unsafe extern "system" fn cf_add_ref(_this: *mut c_void) -> ULONG {
    2
}

unsafe extern "system" fn cf_release(_this: *mut c_void) -> ULONG {
    1
}

unsafe extern "system" fn cf_create_instance(
    _this: *mut c_void,
    outer: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if !outer.is_null() {
        return CLASS_E_NOAGGREGATION;
    }
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    let tap = TaskbarTap::new();
    // SAFETY: Query the requested interface and drop our initial creation reference.
    let hr = unsafe { tap_qi(tap, riid, ppv) };
    // SAFETY: Releases the initial reference from `TaskbarTap::new`.
    unsafe {
        tap_release(tap);
    }
    hr
}

unsafe extern "system" fn cf_lock_server(_this: *mut c_void, _lock: BOOL) -> HRESULT {
    E_NOTIMPL
}

fn self_dll_path() -> Option<String> {
    let mut module: HMODULE = null_mut();
    let addr = self_dll_path as *const () as *const u16;
    // SAFETY: `GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | UNCHANGED_REFCOUNT` resolves this DLL.
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            addr,
            &mut module,
        )
    };
    if ok == 0 || module.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    // SAFETY: `buf` is valid writable memory of `buf.len()` UTF-16 code units.
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as DWORD) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len]))
}

// ---------------------------------------------------------------------------
// Exported entry points
// ---------------------------------------------------------------------------

/// Standard COM class factory export invoked by `InitializeXamlDiagnosticsEx`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const Guid,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: `rclsid` is non-null.
    if unsafe { *rclsid } != CLSID_OMNIMIZO_TASKBAR_TAP {
        // SAFETY: Clear output pointer per COM contract.
        unsafe {
            *ppv = null_mut();
        }
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    // SAFETY: Static `CLASS_FACTORY` lives for the DLL lifetime.
    unsafe { cf_qi((&raw const CLASS_FACTORY).cast_mut().cast(), riid, ppv) }
}

/// Standard COM unload check.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if ACTIVE_OBJECTS.load(Ordering::SeqCst) == 0 && !TAP_STARTED.load(Ordering::SeqCst) {
        S_OK
    } else {
        S_FALSE
    }
}

/// Start the in-process XAML Diagnostics taskbar TAP inside Explorer.
///
/// Returns `1` on success (or if already started) and `0` on failure. Detailed HRESULT is
/// recorded in the `Local\OmnimizoTaskbarTapState` shared memory block.
#[unsafe(no_mangle)]
pub extern "system" fn OmnimizoStartXamlTap(_param: *mut c_void) -> u32 {
    if TAP_STARTED.load(Ordering::SeqCst) {
        spawn_watcher();
        return 1;
    }

    let shared = MappedShared::open();
    LAST_STATUS.store(TapStatusCode::Initializing as u32, Ordering::SeqCst);
    publish_status(shared.as_ref(), None);

    // SAFETY: Initialize COM on this remote thread; ignore mode mismatches.
    let co_hr = unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) };
    if co_hr < 0 && co_hr != RPC_E_CHANGED_MODE {
        LAST_HRESULT.store(co_hr, Ordering::SeqCst);
        LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
        publish_status(shared.as_ref(), None);
        return 0;
    }

    let Some(dll_path) = self_dll_path() else {
        LAST_HRESULT.store(E_FAIL, Ordering::SeqCst);
        LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
        publish_status(shared.as_ref(), None);
        return 0;
    };

    let xaml_name = wide_null("Windows.UI.Xaml.dll");
    // SAFETY: `xaml_name` is static NUL-terminated UTF-16.
    let mut xaml_mod = unsafe { GetModuleHandleW(xaml_name.as_ptr()) };
    if xaml_mod.is_null() {
        // SAFETY: Fall back to loading the system XAML library if not yet loaded.
        xaml_mod = unsafe { LoadLibraryW(xaml_name.as_ptr()) };
    }
    if xaml_mod.is_null() {
        LAST_HRESULT.store(E_FAIL, Ordering::SeqCst);
        LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
        publish_status(shared.as_ref(), None);
        return 0;
    }

    // SAFETY: Export name is a NUL-terminated ASCII literal.
    let proc = unsafe { GetProcAddress(xaml_mod, b"InitializeXamlDiagnosticsEx\0".as_ptr()) };
    if proc.is_null() {
        LAST_HRESULT.store(E_FAIL, Ordering::SeqCst);
        LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
        publish_status(shared.as_ref(), None);
        return 0;
    }
    // SAFETY: `InitializeXamlDiagnosticsEx` matches the Windows SDK `xamlOM.h` signature.
    let init_fn: InitializeXamlDiagnosticsExFn = unsafe { core::mem::transmute(proc) };

    let tap_path_w = wide_null(&dll_path);
    // SAFETY: Returns the current process id (`explorer.exe`).
    let pid = unsafe { GetCurrentProcessId() };
    let mut last_hr = E_FAIL;
    for index in 1..=10 {
        let endpoint = wide_null(&format!("VisualDiagConnection{index}"));
        // SAFETY: Endpoint and DLL path are valid NUL-terminated UTF-16 strings.
        let hr = unsafe {
            init_fn(
                endpoint.as_ptr(),
                pid,
                null(),
                tap_path_w.as_ptr(),
                CLSID_OMNIMIZO_TASKBAR_TAP,
                null(),
            )
        };
        last_hr = hr;
        if hr >= 0 {
            TAP_STARTED.store(true, Ordering::SeqCst);
            LAST_HRESULT.store(hr, Ordering::SeqCst);
            publish_status(shared.as_ref(), None);
            return 1;
        }
    }

    LAST_HRESULT.store(last_hr, Ordering::SeqCst);
    LAST_STATUS.store(TapStatusCode::Error as u32, Ordering::SeqCst);
    publish_status(shared.as_ref(), None);
    0
}

/// Restore original taskbar XAML opacities and stop the watcher thread.
#[unsafe(no_mangle)]
pub extern "system" fn OmnimizoStopXamlTap(_param: *mut c_void) -> u32 {
    SHARED_ENABLED.store(0, Ordering::SeqCst);
    dispatch_apply(false, false, SHARED_REVISION.load(Ordering::SeqCst));
    thread::sleep(Duration::from_millis(120));
    TAP_STOPPING.store(true, Ordering::SeqCst);
    if let Some(shared) = MappedShared::open()
        && !shared.event.is_null()
    {
        // SAFETY: Wake watcher thread so it exits promptly.
        unsafe {
            let _ = SetEvent(shared.event);
        }
    }
    if let Ok(mut slot) = watcher_slot().lock()
        && let Some(handle) = slot.take()
    {
        let _ = handle.join();
    }
    let old = COM_PTRS.swap(0, Ordering::SeqCst);
    if old != 0 {
        release_com_ptrs(old);
    }
    TAP_STARTED.store(false, Ordering::SeqCst);
    LAST_STATUS.store(TapStatusCode::Idle as u32, Ordering::SeqCst);
    1
}
