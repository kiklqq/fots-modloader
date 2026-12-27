//! Safe Boehm incremental GC telemetry/tuning ([`BoehmGc`]) and RAII native Unity
//! [`ProfilerRecorder`] wrappers.

use crate::game::MainThread;
use crate::il2cpp::Il2CppString;
use core::ffi::{CStr, c_void};
use fots_modloader_il2cpp::{Il2CppApi, MethodInfo};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, Ordering};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

const RVA_PROFILER_RECORDER_CREATE_INJECTED: usize = 0x2AFF980;
const RVA_PROFILER_RECORDER_CONTROL_INJECTED: usize = 0x2AFF900;
const RVA_PROFILER_RECORDER_GET_LAST_VALUE_INJECTED: usize = 0x2AFFB10;
const RVA_PROFILER_RECORDER_GET_VALID_INJECTED: usize = 0x2AFFDA0;
const RVA_PROFILER_UNSAFE_GET_CATEGORY_DESC_INJECTED: usize = 0x2B00300;
const RVA_SYSTEM_GC_COLLECTION_COUNT: usize = 0x1DE9B70;

const PROFILER_RECORDER_OPT_DEFAULT_START: i32 = 24 | 1;
const PROFILER_CONTROL_RELEASE: i32 = 4;

const MIN_GC_TIME_SLICE_MS: f32 = 1.0;
const MAX_GC_TIME_SLICE_MS: f32 = 10.0;
const DEFAULT_GC_TIME_SLICE_MS: f32 = 3.0;

/// Supported runtime Boehm GC scheduling modes (`il2cpp_gc_set_mode`).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum GcMode {
    /// Unity/Boehm automatic incremental collection (`1`).
    #[default]
    Auto = 1,
    /// Manual incremental slicing driven by the caller (`2`).
    Manual = 2,
}

impl GcMode {
    #[inline]
    pub const fn as_il2cpp_mode(self) -> i32 {
        self as i32
    }

    #[inline]
    pub const fn from_raw(raw: i32) -> Self {
        match raw {
            2 => Self::Manual,
            _ => Self::Auto,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Manual => "Manual",
        }
    }
}

/// Snapshot of live Boehm GC configuration and heap occupancy sampled from `GameAssembly.dll`.
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub struct GcTelemetry {
    pub incremental: bool,
    pub time_slice_ns: i64,
    pub used_bytes: i64,
    pub heap_bytes: i64,
    pub mode: GcMode,
}

impl GcTelemetry {
    #[inline]
    pub fn used_mib(&self) -> f64 {
        (self.used_bytes.max(0) as f64) / (1024.0 * 1024.0)
    }

    #[inline]
    pub fn heap_mib(&self) -> f64 {
        (self.heap_bytes.max(0) as f64) / (1024.0 * 1024.0)
    }

    #[inline]
    pub fn time_slice_ms(&self) -> f64 {
        (self.time_slice_ns.max(0) as f64) * 1e-6
    }
}

type FnGcIsIncremental = unsafe extern "C" fn() -> u8;
type FnGcGetMaxTimeSliceNs = unsafe extern "C" fn() -> i64;
type FnGcSetMaxTimeSliceNs = unsafe extern "C" fn(ns: i64);
type FnGcSetMode = unsafe extern "C" fn(mode: i32);
type FnGcCollectALittle = unsafe extern "C" fn();
type FnGcGetUsedSize = unsafe extern "C" fn() -> i64;
type FnGcGetHeapSize = unsafe extern "C" fn() -> i64;

struct GcExports {
    is_incremental: Option<FnGcIsIncremental>,
    get_max_time_slice_ns: Option<FnGcGetMaxTimeSliceNs>,
    set_max_time_slice_ns: Option<FnGcSetMaxTimeSliceNs>,
    set_mode: Option<FnGcSetMode>,
    collect_a_little: Option<FnGcCollectALittle>,
    get_used_size: Option<FnGcGetUsedSize>,
    get_heap_size: Option<FnGcGetHeapSize>,
}

impl GcExports {
    fn has_any_telemetry(&self) -> bool {
        self.is_incremental.is_some()
            || self.get_max_time_slice_ns.is_some()
            || self.get_used_size.is_some()
            || self.get_heap_size.is_some()
    }
}

static GC_EXPORTS: OnceLock<GcExports> = OnceLock::new();
static CURRENT_GC_MODE: AtomicI32 = AtomicI32::new(GcMode::Auto as i32);

unsafe fn resolve_export<T: Copy>(module: HMODULE, name: &CStr) -> Option<T> {
    unsafe {
        let proc = GetProcAddress(module, name.as_ptr().cast())?;
        Some(core::mem::transmute_copy(&proc))
    }
}

fn gc_exports() -> Option<&'static GcExports> {
    if let Some(exp) = GC_EXPORTS.get() {
        return Some(exp);
    }
    let module = if let Some(api) = Il2CppApi::get() {
        api.module_base as HMODULE
    } else {
        unsafe { GetModuleHandleA(c"GameAssembly.dll".as_ptr().cast()) }
    };
    if module.is_null() {
        return None;
    }
    Some(GC_EXPORTS.get_or_init(|| unsafe {
        GcExports {
            is_incremental: resolve_export(module, c"il2cpp_gc_is_incremental"),
            get_max_time_slice_ns: resolve_export(module, c"il2cpp_gc_get_max_time_slice_ns"),
            set_max_time_slice_ns: resolve_export(module, c"il2cpp_gc_set_max_time_slice_ns"),
            set_mode: resolve_export(module, c"il2cpp_gc_set_mode"),
            collect_a_little: resolve_export(module, c"il2cpp_gc_collect_a_little"),
            get_used_size: resolve_export(module, c"il2cpp_gc_get_used_size"),
            get_heap_size: resolve_export(module, c"il2cpp_gc_get_heap_size"),
        }
    }))
}

/// Safe interface for Boehm incremental GC telemetry and main-thread tuning.
pub struct BoehmGc;

impl BoehmGc {
    /// Convert milliseconds into clamped nanoseconds (`1.0..=10.0 ms`, default `3.0 ms`).
    #[inline]
    pub fn clamp_time_slice_ns(ms: f32) -> i64 {
        let safe_ms = if ms.is_finite() {
            ms.clamp(MIN_GC_TIME_SLICE_MS, MAX_GC_TIME_SLICE_MS)
        } else {
            DEFAULT_GC_TIME_SLICE_MS
        };
        ((safe_ms as f64) * 1_000_000.0).round() as i64
    }

    /// Sample live Boehm GC telemetry from `GameAssembly.dll`.
    pub fn sample(_game: &MainThread) -> Option<GcTelemetry> {
        let exp = gc_exports()?;
        if !exp.has_any_telemetry() {
            return None;
        }
        Some(GcTelemetry {
            incremental: exp
                .is_incremental
                .map(|f| unsafe { f() != 0 })
                .unwrap_or(false),
            time_slice_ns: exp
                .get_max_time_slice_ns
                .map(|f| unsafe { f() })
                .unwrap_or(0),
            used_bytes: exp.get_used_size.map(|f| unsafe { f() }).unwrap_or(0),
            heap_bytes: exp.get_heap_size.map(|f| unsafe { f() }).unwrap_or(0),
            mode: GcMode::from_raw(CURRENT_GC_MODE.load(Ordering::Relaxed)),
        })
    }

    /// Switch Boehm GC scheduling mode between [`GcMode::Auto`] and [`GcMode::Manual`].
    pub fn set_mode(_game: &MainThread, mode: GcMode) -> bool {
        CURRENT_GC_MODE.store(mode.as_il2cpp_mode(), Ordering::Relaxed);
        if let Some(exp) = gc_exports()
            && let Some(set_fn) = exp.set_mode
        {
            unsafe { set_fn(mode.as_il2cpp_mode()) };
            return true;
        }
        false
    }

    /// Update Boehm incremental GC max time slice (clamped safely to `1.0..=10.0 ms`).
    pub fn set_time_slice_ms(_game: &MainThread, ms: f32) -> bool {
        let ns = Self::clamp_time_slice_ns(ms);
        if let Some(exp) = gc_exports()
            && let Some(set_fn) = exp.set_max_time_slice_ns
        {
            unsafe { set_fn(ns) };
            return true;
        }
        false
    }

    /// Run one incremental collection slice (`il2cpp_gc_collect_a_little`).
    pub fn collect_a_little(_game: &MainThread) -> bool {
        if let Some(exp) = gc_exports()
            && let Some(collect_fn) = exp.collect_a_little
        {
            unsafe { collect_fn() };
            return true;
        }
        false
    }

    /// Read `System.GC.CollectionCount(0)` on the Unity main thread.
    pub fn gen0_collection_count(_game: &MainThread) -> Option<i32> {
        let api = Il2CppApi::get()?;
        type FnGcCollectionCount = unsafe extern "C" fn(i32, *const MethodInfo) -> i32;
        let count = unsafe {
            let f: FnGcCollectionCount =
                core::mem::transmute(api.rva_ptr(RVA_SYSTEM_GC_COLLECTION_COUNT));
            f(0, core::ptr::null())
        };
        Some(count.max(0))
    }
}

/// Unity `ProfilerCategory` selector for [`ProfilerRecorder::start`].
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ProfilerCategory {
    Internal,
    Render,
    Memory,
    Custom(&'static str),
}

impl ProfilerCategory {
    const fn name_and_fallback(self) -> (&'static str, u16) {
        match self {
            Self::Render => ("Render", 0),
            Self::Memory => ("Memory", 19),
            Self::Internal => ("Internal", 20),
            Self::Custom(name) => (name, 0),
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct ProfilerCategoryDescription {
    id: u16,
    flags: u16,
    color: u32,
    reserved0: i32,
    name_utf8_len: i32,
    name_utf8: *const u8,
}

type FnGetCategoryDescInjected = unsafe extern "C" fn(
    category_id: u16,
    ret: *mut ProfilerCategoryDescription,
    method: *const MethodInfo,
);
type FnGetByNameUnmanagedInjected =
    unsafe extern "C" fn(category: *const u16, name: *const u8, name_len: i32, ret: *mut u64);
type FnGetByNameManagedInjected = unsafe extern "C" fn(
    category: *const u16,
    name: *mut fots_modloader_il2cpp::Il2CppString,
    ret: *mut u64,
);
type FnRecorderCreateInjected = unsafe extern "C" fn(
    stat_handle: *const u64,
    max_sample_count: i32,
    options: i32,
    ret: *mut u64,
    method: *const MethodInfo,
);
type FnRecorderControlInjected =
    unsafe extern "C" fn(handle: *mut u64, options: i32, method: *const MethodInfo);
type FnRecorderGetLastValueInjected =
    unsafe extern "C" fn(handle: *mut u64, method: *const MethodInfo) -> i64;
type FnRecorderGetValidInjected =
    unsafe extern "C" fn(handle: *mut u64, method: *const MethodInfo) -> bool;

#[derive(Copy, Clone)]
enum HandleLookupFn {
    Unmanaged(FnGetByNameUnmanagedInjected),
    Managed(FnGetByNameManagedInjected),
}

static RECORDER_LOOKUP_ICALL: OnceLock<Option<HandleLookupFn>> = OnceLock::new();

fn resolve_lookup_icall(api: &Il2CppApi) -> Option<HandleLookupFn> {
    *RECORDER_LOOKUP_ICALL.get_or_init(|| unsafe {
        let unmanaged = (api.il2cpp_resolve_icall)(
            c"Unity.Profiling.LowLevel.Unsafe.ProfilerRecorderHandle::GetByName__Unmanaged_Injected"
                .as_ptr(),
        );
        if !unmanaged.is_null() {
            return Some(HandleLookupFn::Unmanaged(core::mem::transmute::<
                *const c_void,
                FnGetByNameUnmanagedInjected,
            >(unmanaged)));
        }
        let managed = (api.il2cpp_resolve_icall)(
            c"Unity.Profiling.LowLevel.Unsafe.ProfilerRecorderHandle::GetByName_Injected".as_ptr(),
        );
        if !managed.is_null() {
            return Some(HandleLookupFn::Managed(core::mem::transmute::<
                *const c_void,
                FnGetByNameManagedInjected,
            >(managed)));
        }
        None
    })
}

unsafe fn find_category_id(api: &Il2CppApi, category: ProfilerCategory) -> u16 {
    let (target_name, fallback) = category.name_and_fallback();
    unsafe {
        let get_desc: FnGetCategoryDescInjected =
            core::mem::transmute(api.rva_ptr(RVA_PROFILER_UNSAFE_GET_CATEGORY_DESC_INJECTED));
        for id in 0u16..64u16 {
            let mut desc = ProfilerCategoryDescription::default();
            get_desc(id, &mut desc, core::ptr::null());
            if !desc.name_utf8.is_null() && desc.name_utf8_len > 0 && desc.name_utf8_len < 128 {
                let bytes =
                    core::slice::from_raw_parts(desc.name_utf8, desc.name_utf8_len as usize);
                if let Ok(name) = core::str::from_utf8(bytes)
                    && name.eq_ignore_ascii_case(target_name)
                {
                    return desc.id;
                }
            }
        }
        fallback
    }
}

/// Safe RAII wrapper around a Release Unity `Unity.Profiling.ProfilerRecorder` counter handle.
///
/// Automatically releases the native recorder handle on [`ProfilerRecorder::dispose`] or `Drop`.
pub struct ProfilerRecorder {
    handle: u64,
}

impl ProfilerRecorder {
    /// Create and immediately start recording a Unity profiler counter on the main thread.
    pub fn start(_game: &MainThread, category: ProfilerCategory, stat_name: &str) -> Option<Self> {
        let api = Il2CppApi::get()?;
        let lookup = resolve_lookup_icall(api)?;
        unsafe {
            let cat_id = find_category_id(api, category);
            let mut stat_handle: u64 = 0;
            match lookup {
                HandleLookupFn::Unmanaged(f) => {
                    f(
                        &cat_id,
                        stat_name.as_ptr(),
                        stat_name.len() as i32,
                        &mut stat_handle,
                    );
                }
                HandleLookupFn::Managed(f) => {
                    let managed = Il2CppString::new(stat_name).ok()?;
                    f(&cat_id, managed.as_ptr(), &mut stat_handle);
                }
            }
            if stat_handle == 0 || stat_handle == u64::MAX {
                return None;
            }
            let create: FnRecorderCreateInjected =
                core::mem::transmute(api.rva_ptr(RVA_PROFILER_RECORDER_CREATE_INJECTED));
            let get_valid: FnRecorderGetValidInjected =
                core::mem::transmute(api.rva_ptr(RVA_PROFILER_RECORDER_GET_VALID_INJECTED));
            let mut recorder_handle: u64 = 0;
            create(
                &stat_handle,
                1,
                PROFILER_RECORDER_OPT_DEFAULT_START,
                &mut recorder_handle,
                core::ptr::null(),
            );
            if recorder_handle == 0 || !get_valid(&mut recorder_handle, core::ptr::null()) {
                return None;
            }
            Some(Self {
                handle: recorder_handle,
            })
        }
    }

    /// Returns `true` if the underlying Unity recorder handle is still valid.
    pub fn is_valid(&mut self, _game: &MainThread) -> bool {
        if self.handle == 0 {
            return false;
        }
        let Some(api) = Il2CppApi::get() else {
            return false;
        };
        unsafe {
            let get_valid: FnRecorderGetValidInjected =
                core::mem::transmute(api.rva_ptr(RVA_PROFILER_RECORDER_GET_VALID_INJECTED));
            let ok = get_valid(&mut self.handle, core::ptr::null());
            if !ok {
                self.handle = 0;
            }
            ok
        }
    }

    /// Read the most recent recorded sample value (`0` if invalid or unavailable).
    pub fn last_value(&mut self, game: &MainThread) -> i64 {
        if !self.is_valid(game) {
            return 0;
        }
        let Some(api) = Il2CppApi::get() else {
            return 0;
        };
        unsafe {
            let get_last: FnRecorderGetLastValueInjected =
                core::mem::transmute(api.rva_ptr(RVA_PROFILER_RECORDER_GET_LAST_VALUE_INJECTED));
            get_last(&mut self.handle, core::ptr::null())
        }
    }

    /// Explicitly release this recorder on the Unity main thread.
    pub fn dispose(mut self, _game: &MainThread) {
        self.release_inner();
    }

    fn release_inner(&mut self) {
        if self.handle == 0 {
            return;
        }
        if let Some(api) = Il2CppApi::get() {
            unsafe {
                let control: FnRecorderControlInjected =
                    core::mem::transmute(api.rva_ptr(RVA_PROFILER_RECORDER_CONTROL_INJECTED));
                control(
                    &mut self.handle,
                    PROFILER_CONTROL_RELEASE,
                    core::ptr::null(),
                );
            }
        }
        self.handle = 0;
    }
}

impl Drop for ProfilerRecorder {
    fn drop(&mut self) {
        self.release_inner();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gc_time_slice_clamping_and_offline_calls_are_safe() {
        assert_eq!(BoehmGc::clamp_time_slice_ns(3.0), 3_000_000);
        assert_eq!(BoehmGc::clamp_time_slice_ns(0.1), 1_000_000);
        assert_eq!(BoehmGc::clamp_time_slice_ns(99.0), 10_000_000);
        assert_eq!(BoehmGc::clamp_time_slice_ns(f32::NAN), 3_000_000);

        let game = MainThread::new_unchecked();
        assert!(BoehmGc::sample(&game).is_none());
        assert!(!BoehmGc::set_mode(&game, GcMode::Auto));
        assert!(!BoehmGc::set_time_slice_ms(&game, 3.0));
        assert!(!BoehmGc::collect_a_little(&game));
        assert!(BoehmGc::gen0_collection_count(&game).is_none());
        assert!(
            ProfilerRecorder::start(&game, ProfilerCategory::Render, "Draw Calls Count").is_none()
        );
    }
}
