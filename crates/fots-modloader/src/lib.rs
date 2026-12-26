//! Pure-Rust Smart Mod Loader (`modloader.dll`) for Flight of the Swallow.
//!
//! Owns all process-wide singletons (MinHook registry, `LdrRegisterDllNotification`,
//! `Il2CppApi`, `MainThreadQueue`, shared flags, central DX11 `egui` overlay) and loads
//! `Mods/*.dll` plugins across Phase 0 (early, pre-`UnityMain`) and Phase 1 (post-SHA256).

pub mod cursor;
pub mod host_api;
pub mod log_store;
pub mod overlay;
pub mod plugins;
pub mod prelaunch_ui;
pub mod runtime_guards;

use core::ffi::{c_char, c_void};
use fots_modloader_il2cpp::{Il2CppApi, Scene};
use fots_modloader_sdk::bootstrap::{self, BootstrapConfig, LifecycleCallbacks};
use fots_modloader_sdk::log;
use fots_modloader_sdk::safety::guard_ffi;
use fots_modloader_sdk::unity::GameManager;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{BOOL, HANDLE, HMODULE, TRUE};
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    GetModuleHandleW, GetProcAddress,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForSingleObject,
};

const LDR_DLL_NOTIFICATION_REASON_LOADED: u32 = 1;

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
struct LdrDllLoadedNotificationData {
    flags: u32,
    full_dll_name: *const UnicodeString,
    base_dll_name: *const UnicodeString,
    dll_base: *mut c_void,
    size_of_image: u32,
}

type LdrDllNotificationFn = unsafe extern "system" fn(
    notification_reason: u32,
    notification_data: *const LdrDllLoadedNotificationData,
    context: *mut c_void,
);

type FnLdrRegisterDllNotification = unsafe extern "system" fn(
    flags: u32,
    notification_function: LdrDllNotificationFn,
    context: *mut c_void,
    cookie: *mut *mut c_void,
) -> i32;

static LOADER_HMODULE: AtomicUsize = AtomicUsize::new(0);
static LOADER_INSTALLED: AtomicBool = AtomicBool::new(false);
static OVERLAY_ATTEMPTED: AtomicBool = AtomicBool::new(false);
static LDR_COOKIE: AtomicUsize = AtomicUsize::new(0);
static LDR_EVENT: AtomicUsize = AtomicUsize::new(0);
static LDR_STOP: AtomicBool = AtomicBool::new(false);
static PENDING_UNITY_BASE: AtomicUsize = AtomicUsize::new(0);
static PENDING_GA_BASE: AtomicUsize = AtomicUsize::new(0);
static QPC_FREQ: AtomicI64 = AtomicI64::new(0);
static LAST_UPDATE_QPC: AtomicI64 = AtomicI64::new(0);
static AUTOTEST_ENABLED: OnceLock<bool> = OnceLock::new();

pub(crate) fn is_autotest_env_value(val: Option<&str>) -> bool {
    val == Some("1")
}

/// Return `true` only when `FOTS_AUTOTEST=1` is set in the process environment.
/// Cached once so normal gameplay incurs zero env-lookup overhead.
pub(crate) fn is_autotest_enabled() -> bool {
    *AUTOTEST_ENABLED
        .get_or_init(|| is_autotest_env_value(std::env::var("FOTS_AUTOTEST").ok().as_deref()))
}

pub(crate) use fots_modloader_sdk::win_str::wide_nul;

fn qpc_freq() -> i64 {
    let mut freq = QPC_FREQ.load(Ordering::Relaxed);
    if freq <= 0 {
        let mut raw_freq = 0i64;
        unsafe {
            QueryPerformanceFrequency(&mut raw_freq);
        }
        freq = raw_freq.max(1);
        QPC_FREQ.store(freq, Ordering::Relaxed);
    }
    freq
}

/// High-resolution monotonic timestamp in seconds via `QueryPerformanceCounter`.
pub(crate) fn qpc_now_sec() -> f64 {
    let freq = qpc_freq();
    let mut now = 0i64;
    unsafe {
        QueryPerformanceCounter(&mut now);
    }
    (now as f64) / (freq as f64)
}

fn exe_dir() -> PathBuf {
    let mut buf = [0u16; 1024];
    let len =
        unsafe { GetModuleFileNameW(core::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) }
            as usize;
    if len > 0 && len < buf.len() {
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
        if let Some(dir) = p.parent() {
            return dir.to_path_buf();
        }
    }
    PathBuf::from(".")
}

fn loader_dir() -> PathBuf {
    let mut hmod = LOADER_HMODULE.load(Ordering::Acquire) as HMODULE;
    if hmod.is_null() {
        let ok = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                Portable_Install as *const u16,
                &mut hmod,
            )
        };
        if ok == 0 {
            hmod = core::ptr::null_mut();
        }
    }
    if !hmod.is_null() {
        let mut buf = [0u16; 1024];
        let len = unsafe { GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if len > 0 && len < buf.len() {
            let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
            if let Some(dir) = p.parent() {
                return dir.to_path_buf();
            }
        }
    }
    exe_dir()
}

unsafe fn unicode_eq_ignore_ascii_case(us: *const UnicodeString, target_lower: &[u8]) -> bool {
    unsafe {
        if us.is_null() {
            return false;
        }
        let buf = (*us).buffer;
        let len = ((*us).length as usize) / 2;
        if buf.is_null() || len != target_lower.len() {
            return false;
        }
        let slice = core::slice::from_raw_parts(buf, len);
        slice
            .iter()
            .zip(target_lower.iter())
            .all(|(&ch, &exp)| ch <= 0x7F && (ch as u8).to_ascii_lowercase() == exp)
    }
}

/// Encode a `UnicodeString` into a fixed stack UTF-8 NUL-terminated buffer without allocating.
unsafe fn encode_unicode_to_stack_utf8(us: *const UnicodeString, dst: &mut [u8; 260]) {
    unsafe {
        let mut out_idx = 0usize;
        if !us.is_null() && !(*us).buffer.is_null() {
            let len = ((*us).length as usize) / 2;
            let slice = core::slice::from_raw_parts((*us).buffer, len);
            let max_write = dst.len() - 1;
            for &u in slice {
                let mut tmp = [0u8; 4];
                let ch = char::from_u32(u as u32).unwrap_or('?');
                let encoded = ch.encode_utf8(&mut tmp).as_bytes();
                if out_idx + encoded.len() > max_write {
                    break;
                }
                dst[out_idx..out_idx + encoded.len()].copy_from_slice(encoded);
                out_idx += encoded.len();
            }
        }
        dst[out_idx] = 0;
    }
}

unsafe extern "system" fn loader_ldr_cb(
    reason: u32,
    data: *const LdrDllLoadedNotificationData,
    _context: *mut c_void,
) {
    unsafe {
        if reason != LDR_DLL_NOTIFICATION_REASON_LOADED || data.is_null() {
            return;
        }
        let base = (*data).dll_base;
        if base.is_null() {
            return;
        }

        let name_us = (*data).base_dll_name;
        let mut name_buf = [0u8; 260];
        encode_unicode_to_stack_utf8(name_us, &mut name_buf);

        // Wait-free synchronous notification under Loader Lock (pure IAT/atomic callbacks only).
        host_api::broadcast_dll_loaded_sync(name_buf.as_ptr() as *const c_char, base as usize);

        let mut wake = false;
        if unicode_eq_ignore_ascii_case(name_us, b"unityplayer.dll") {
            host_api::set_unity_player_base(base as usize);
            PENDING_UNITY_BASE.store(base as usize, Ordering::Release);
            wake = true;
        } else if unicode_eq_ignore_ascii_case(name_us, b"gameassembly.dll") {
            host_api::set_game_assembly_base(base as usize);
            PENDING_GA_BASE.store(base as usize, Ordering::Release);
            wake = true;
        }

        if wake {
            let ev = LDR_EVENT.load(Ordering::Acquire) as HANDLE;
            if !ev.is_null() {
                SetEvent(ev);
            }
        }
    }
}

unsafe fn register_ldr_listener() {
    unsafe {
        let ev = CreateEventW(core::ptr::null(), 0, 0, core::ptr::null());
        if !ev.is_null() {
            LDR_EVENT.store(ev as usize, Ordering::Release);
            let _ = std::thread::Builder::new()
            .name("fots-loader-ldr".to_string())
            .spawn(move || {
                let mut unity_done = false;
                let mut ga_seen = false;
                while !(unity_done && ga_seen) && !LDR_STOP.load(Ordering::Acquire) {
                    let h = LDR_EVENT.load(Ordering::Acquire) as HANDLE;
                    if h.is_null() {
                        break;
                    }
                    WaitForSingleObject(h, INFINITE);
                    if LDR_STOP.load(Ordering::Acquire) {
                        break;
                    }
                    if !unity_done {
                        let ub = PENDING_UNITY_BASE.load(Ordering::Acquire);
                        if ub != 0 {
                            log::log_info(
                                "loader",
                                format!("UnityPlayer.dll loaded at 0x{ub:X}"),
                            );
                            host_api::broadcast_unity_player_loaded(ub);
                            unity_done = true;
                        }
                    }
                    if !ga_seen {
                        let gb = PENDING_GA_BASE.load(Ordering::Acquire);
                        if gb != 0 {
                            log::log_info(
                                "loader",
                                format!(
                                    "GameAssembly.dll observed at 0x{gb:X} (awaiting SHA256 verification)"
                                ),
                            );
                            ga_seen = true;
                        }
                    }
                }
            });
        }

        let ntdll_w = wide_nul("ntdll.dll");
        let ntdll = GetModuleHandleW(ntdll_w.as_ptr());
        if ntdll.is_null() {
            return;
        }
        let Some(proc) = GetProcAddress(ntdll, c"LdrRegisterDllNotification".as_ptr().cast::<u8>())
        else {
            return;
        };
        let ldr_register: FnLdrRegisterDllNotification = core::mem::transmute(proc);
        let mut cookie: *mut c_void = core::ptr::null_mut();
        if ldr_register(0, loader_ldr_cb, core::ptr::null_mut(), &mut cookie) >= 0 {
            LDR_COOKIE.store(cookie as usize, Ordering::Release);
        }
    }
}

fn ensure_dx11_overlay() {
    if OVERLAY_ATTEMPTED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    match overlay::install() {
        Ok(()) => log::log_info(
            "loader",
            "central DX11 egui overlay installed (F9 / Insert)",
        ),
        Err(e) => log::log_error("loader", format!("central DX11 egui overlay failed: {e}")),
    }
}

fn on_sha256_verified(sha: &str) {
    guard_ffi("loader_on_sha256_verified", (), || {
        let ga_w = wide_nul("GameAssembly.dll");
        let ga = unsafe { GetModuleHandleW(ga_w.as_ptr()) };
        if ga.is_null() {
            log::log_error(
                "loader",
                "GameAssembly.dll handle null in on_sha256_verified",
            );
            return;
        }
        let base = ga as usize;
        host_api::set_game_assembly_base(base);

        if let Err(e) = unsafe { Il2CppApi::init_global(ga) } {
            log::log_error("loader", format!("Il2CppApi::init_global failed: {e}"));
            return;
        }

        log::log_info(
            "loader",
            format!("GameAssembly.dll verified ({sha}) & Il2CppApi ready at 0x{base:X}"),
        );
        cursor::install_hook();
        runtime_guards::install_hooks();

        // Notify Phase 0 plugins first, then run Phase 1 runtime init, then notify any newly
        // registered callbacks (per-entry flags guarantee zero duplicate notifications).
        host_api::broadcast_game_assembly_loaded(base);
        unsafe {
            plugins::run_runtime_init(host_api::host_api_ptr());
        }
        host_api::broadcast_game_assembly_loaded(base);

        let ub = host_api::get_unity_player_base();
        if ub != 0 {
            host_api::broadcast_unity_player_loaded(ub);
        }
    });
}

fn on_il2cpp_init(ret: i32) {
    guard_ffi("loader_on_il2cpp_init", (), || {
        host_api::broadcast_il2cpp_init(ret);
    });
}

fn on_active_scene_changed(prev: Scene, next: Scene) {
    guard_ffi("loader_on_active_scene_changed", (), || {
        overlay::invalidate_native_textures();
        ensure_dx11_overlay();
        host_api::broadcast_active_scene_changed(prev.handle, next.handle);
    });
}

fn on_scene_loaded(scene: Scene, mode: i32) {
    guard_ffi("loader_on_scene_loaded", (), || {
        host_api::broadcast_scene_loaded(scene.handle, mode);
    });
}

fn on_scene_unloaded(scene: Scene) {
    guard_ffi("loader_on_scene_unloaded", (), || {
        overlay::invalidate_native_textures();
        host_api::broadcast_scene_unloaded(scene.handle);
    });
}

fn on_update(gm: GameManager) {
    guard_ffi("loader_on_update", (), || {
        ensure_dx11_overlay();

        if is_autotest_enabled() {
            overlay::poll_autotest_overlay_cmd();
            cursor::refresh_autotest_status_on_main_thread();
        }

        let freq = qpc_freq();
        let mut now = 0i64;
        unsafe {
            QueryPerformanceCounter(&mut now);
        }
        let prev = LAST_UPDATE_QPC.swap(now, Ordering::Relaxed);
        let dt_secs = if prev > 0 && now > prev {
            (((now - prev) as f64) / (freq as f64)).clamp(0.0, 0.5) as f32
        } else {
            0.0f32
        };

        unsafe {
            host_api::broadcast_update(gm.as_ptr() as *mut c_void, dt_secs);
        }
    });
}

fn on_application_quit() {
    guard_ffi("loader_on_application_quit", (), || {
        log::log_info(
            "loader",
            "ApplicationQuit: shutting down plugins and DX11 overlay",
        );
        LDR_STOP.store(true, Ordering::Release);
        let ev = LDR_EVENT.load(Ordering::Acquire) as HANDLE;
        if !ev.is_null() {
            unsafe {
                SetEvent(ev);
            }
        }
        // Stop DX11 overlay rendering and synchronize with any in-flight Present frame BEFORE
        // tearing down plugins so the render thread cannot invoke plugin UI callbacks during exit.
        overlay::shutdown();
        host_api::broadcast_application_quit();
        plugins::shutdown_all();
        cursor::shutdown();
        log::flush();
    });
}

fn on_il2cpp_shutdown() {
    guard_ffi("loader_on_il2cpp_shutdown", (), || {
        host_api::broadcast_il2cpp_shutdown();
        log::flush();
    });
}

/// Explicit early install entrypoint invoked synchronously by `sdk-inject.exe` before `ResumeThread`.
///
/// Discovers and validates `Mods/*.dll`, executes Phase 0 (`PLUGIN_FLAG_EARLY_INIT`) plugins,
/// registers the deadlock-free `LdrRegisterDllNotification` + worker listener, and starts
/// `fots-sdk` bootstrap for Phase 1 runtime initialization.
///
/// # Safety
/// Must be called from the target game process outside the Windows loader lock.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Portable_Install() -> BOOL {
    unsafe {
        guard_ffi("Portable_Install", 0, || {
            if LOADER_INSTALLED
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return TRUE;
            }

            let exe = exe_dir();
            let loader = loader_dir();
            let loader_mods = loader.join("Mods");
            let exe_mods = exe.join("Mods");

            let sdk_cfg = fots_modloader_sdk::logging::load_or_create_sdk_config(&loader_mods);
            log_store::init(&loader_mods, sdk_cfg.clone());
            let mut log_cfg = fots_modloader_sdk::logging::LogConfig::from_sdk_config(
                &loader_mods,
                &sdk_cfg,
                Some(log_store::external_log_sink),
            );
            // Claim the process-wide multi-instance slot early so concurrent game instances write to
            // separate SDK log files (`latest.log`, `latest-2.log`, ...) without interleaved JSON lines.
            log_cfg.file_path = fots_modloader_sdk::mod_dir::sdk_log_file_in_mods(&loader_mods);
            let primary_log = log_cfg.file_path.clone();
            let log_ready = match fots_modloader_sdk::logging::init_tracing(log_cfg) {
                Ok(_) => true,
                Err(_) => log::init_log(&primary_log).is_ok(),
            };

            log::log_info(
                "loader",
                format!(
                    "fots-loader starting (exe_dir={}, loader_dir={}, log_format={}, dedup={})",
                    exe.display(),
                    loader.display(),
                    sdk_cfg.format.as_str(),
                    sdk_cfg.dedup
                ),
            );

            let host_ptr = host_api::init_host_api(&exe, &loader_mods);

            let loaded_count = plugins::discover_and_load(&loader_mods, &exe_mods);
            log::log_info("loader", format!("loaded {loaded_count} plugin(s)"));

            // Phase 0: early init before UnityMain runs.
            plugins::run_early_init(host_ptr);

            // Register deadlock-free LDR notification + out-of-loader-lock worker thread.
            register_ldr_listener();

            // Handle already-loaded modules when injected after startup.
            let up_w = wide_nul("UnityPlayer.dll");
            let up = GetModuleHandleW(up_w.as_ptr());
            if !up.is_null() {
                host_api::set_unity_player_base(up as usize);
                PENDING_UNITY_BASE.store(up as usize, Ordering::Release);
                host_api::broadcast_unity_player_loaded(up as usize);
            }
            let ga_w = wide_nul("GameAssembly.dll");
            let ga = GetModuleHandleW(ga_w.as_ptr());
            if !ga.is_null() {
                host_api::set_game_assembly_base(ga as usize);
                PENDING_GA_BASE.store(ga as usize, Ordering::Release);
            }

            // Preserve already-opened Phase 0 log file handle by passing an empty path when log_ready
            // so `fots_modloader_sdk::bootstrap` does not reopen and truncate `fots-loader.log`.
            let bootstrap_log_path = if log_ready {
                PathBuf::new()
            } else {
                primary_log
            };

            let cfg = BootstrapConfig {
                log_path: bootstrap_log_path,
                callbacks: LifecycleCallbacks {
                    on_sha256_verified: Some(on_sha256_verified),
                    on_il2cpp_init: Some(on_il2cpp_init),
                    on_active_scene_changed: Some(on_active_scene_changed),
                    on_scene_loaded: Some(on_scene_loaded),
                    on_scene_unloaded: Some(on_scene_unloaded),
                    on_update: Some(on_update),
                    on_application_quit: Some(on_application_quit),
                    on_il2cpp_shutdown: Some(on_il2cpp_shutdown),
                },
            };
            bootstrap::start(cfg);
            TRUE
        })
    }
}

/// Standard Windows DLL entry point.
///
/// # Safety
/// Invoked by the Windows OS loader with a valid module handle and attach/detach reason.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(hinst: HMODULE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        LOADER_HMODULE.store(hinst as usize, Ordering::Release);
        unsafe {
            DisableThreadLibraryCalls(hinst);
        }
    }
    TRUE
}
