//! Non-blocking DLL bootstrap using `ntdll!LdrRegisterDllNotification` and lifecycle hooks.
//!
//! Never performs `Sleep` polling, `MH_Initialize`, or file I/O inside `DllMain`.

use crate::generated::{GAME_ASSEMBLY_SHA256, rvas};
use crate::hooks::HookGuard;
use crate::log;
use crate::queue;
use crate::safety::{guard_ffi, install_veh};
use crate::unity::GameManager;
use core::ffi::{c_char, c_int, c_void};
use fots_modloader_il2cpp::{
    Il2CppApi, Il2CppObject, MethodInfo, Scene, verify_game_assembly_sha256,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, WAIT_OBJECT_0};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleW, GetProcAddress,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateThread, INFINITE, SetEvent, WaitForSingleObject,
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

type FnLdrUnregisterDllNotification = unsafe extern "system" fn(cookie: *mut c_void) -> i32;

/// Lifecycle callbacks invoked on the respective runtime/Unity events.
#[derive(Default, Copy, Clone)]
pub struct LifecycleCallbacks {
    pub on_sha256_verified: Option<fn(&str)>,
    pub on_il2cpp_init: Option<fn(i32)>,
    pub on_active_scene_changed: Option<fn(Scene, Scene)>,
    pub on_scene_loaded: Option<fn(Scene, i32)>,
    pub on_scene_unloaded: Option<fn(Scene)>,
    pub on_update: Option<fn(GameManager)>,
    pub on_application_quit: Option<fn()>,
    pub on_il2cpp_shutdown: Option<fn()>,
}

/// Configuration passed to [`start`] from `DllMain`.
#[derive(Clone)]
pub struct BootstrapConfig {
    pub log_path: PathBuf,
    pub callbacks: LifecycleCallbacks,
}

static STARTED: AtomicBool = AtomicBool::new(false);
static CONFIG: OnceLock<BootstrapConfig> = OnceLock::new();
static ACTIVE_HOOKS: OnceLock<Mutex<Vec<HookGuard>>> = OnceLock::new();

static ORIG_IL2CPP_INIT: AtomicUsize = AtomicUsize::new(0);
static ORIG_IL2CPP_SHUTDOWN: AtomicUsize = AtomicUsize::new(0);
static ORIG_ACTIVE_SCENE_CHANGED: AtomicUsize = AtomicUsize::new(0);
static ORIG_SCENE_LOADED: AtomicUsize = AtomicUsize::new(0);
static ORIG_SCENE_UNLOADED: AtomicUsize = AtomicUsize::new(0);
static ORIG_GAME_MANAGER_UPDATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_APPLICATION_QUIT: AtomicUsize = AtomicUsize::new(0);

struct LdrWaitContext {
    event: HANDLE,
    module_base: AtomicUsize,
}

fn callbacks() -> LifecycleCallbacks {
    CONFIG.get().map(|c| c.callbacks).unwrap_or_default()
}

use crate::win_str::wide_nul;

/// Start the non-blocking SDK bootstrap thread. Safe to call directly from `DllMain`.
///
/// Spawns an OS thread via `CreateThread` and returns immediately without performing I/O,
/// `Sleep`, or `MH_Initialize` under the Windows Loader Lock.
pub fn start(config: BootstrapConfig) -> bool {
    if STARTED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return true;
    }
    let _ = CONFIG.set(config);

    let thread = unsafe {
        CreateThread(
            core::ptr::null(),
            0,
            Some(bootstrap_thread_entry),
            core::ptr::null(),
            0,
            core::ptr::null_mut(),
        )
    };
    if thread.is_null() {
        STARTED.store(false, Ordering::Release);
        return false;
    }
    unsafe {
        CloseHandle(thread);
    }
    true
}

unsafe extern "system" fn bootstrap_thread_entry(_param: *mut c_void) -> u32 {
    guard_ffi("bootstrap_thread", (), || {
        bootstrap_main();
    });
    0
}

unsafe extern "system" fn ldr_dll_notification_cb(
    reason: u32,
    data: *const LdrDllLoadedNotificationData,
    context: *mut c_void,
) {
    unsafe {
        if reason != LDR_DLL_NOTIFICATION_REASON_LOADED || data.is_null() || context.is_null() {
            return;
        }
        let base_name_ptr = (*data).base_dll_name;
        if base_name_ptr.is_null() || (*base_name_ptr).buffer.is_null() {
            return;
        }
        let len_chars = ((*base_name_ptr).length / 2) as usize;
        let slice = core::slice::from_raw_parts((*base_name_ptr).buffer, len_chars);

        // Case-insensitive ASCII comparison against "GameAssembly.dll" without heap allocation
        // because this callback runs under the Windows Loader Lock.
        const TARGET: &[u8] = b"gameassembly.dll";
        if slice.len() != TARGET.len() {
            return;
        }
        for (&u16_ch, &expected) in slice.iter().zip(TARGET.iter()) {
            if u16_ch > 0x7F || (u16_ch as u8).to_ascii_lowercase() != expected {
                return;
            }
        }

        let ctx = &*(context as *const LdrWaitContext);
        ctx.module_base
            .store((*data).dll_base as usize, Ordering::Release);
        SetEvent(ctx.event);
    }
}

unsafe fn wait_for_game_assembly() -> Result<HMODULE, String> {
    unsafe {
        let ga_wide = wide_nul("GameAssembly.dll");
        let existing = GetModuleHandleW(ga_wide.as_ptr());
        if !existing.is_null() {
            log::log_info(
                "bootstrap",
                format!(
                    "GameAssembly.dll already loaded at 0x{:X}",
                    existing as usize
                ),
            );
            return Ok(existing);
        }

        let ntdll_wide = wide_nul("ntdll.dll");
        let ntdll = GetModuleHandleW(ntdll_wide.as_ptr());
        if ntdll.is_null() {
            return Err("GetModuleHandleW(ntdll.dll) returned null".to_string());
        }

        let reg_proc = GetProcAddress(ntdll, c"LdrRegisterDllNotification".as_ptr().cast())
            .ok_or_else(|| "missing ntdll!LdrRegisterDllNotification".to_string())?;
        let unreg_proc = GetProcAddress(ntdll, c"LdrUnregisterDllNotification".as_ptr().cast())
            .ok_or_else(|| "missing ntdll!LdrUnregisterDllNotification".to_string())?;

        let ldr_register: FnLdrRegisterDllNotification = core::mem::transmute(reg_proc);
        let ldr_unregister: FnLdrUnregisterDllNotification = core::mem::transmute(unreg_proc);

        let event = CreateEventW(core::ptr::null(), 1, 0, core::ptr::null());
        if event.is_null() {
            return Err("CreateEventW failed".to_string());
        }

        let ctx = Box::new(LdrWaitContext {
            event,
            module_base: AtomicUsize::new(0),
        });
        let ctx_ptr = (&*ctx as *const LdrWaitContext) as *mut c_void;

        let mut cookie: *mut c_void = core::ptr::null_mut();
        let status = ldr_register(0, ldr_dll_notification_cb, ctx_ptr, &mut cookie);
        if status < 0 {
            CloseHandle(event);
            return Err(format!(
                "LdrRegisterDllNotification failed with NTSTATUS 0x{:08X}",
                status as u32
            ));
        }

        // Re-check after registration to close any race window.
        let recheck = GetModuleHandleW(ga_wide.as_ptr());
        let module = if !recheck.is_null() {
            recheck
        } else {
            log::log_info(
                "bootstrap",
                "waiting for GameAssembly.dll via ntdll!LdrRegisterDllNotification",
            );
            let wait_rc = WaitForSingleObject(event, INFINITE);
            if wait_rc != WAIT_OBJECT_0 {
                let _ = ldr_unregister(cookie);
                CloseHandle(event);
                return Err(format!("WaitForSingleObject returned 0x{wait_rc:08X}"));
            }
            let base = ctx.module_base.load(Ordering::Acquire) as HMODULE;
            if !base.is_null() {
                base
            } else {
                GetModuleHandleW(ga_wide.as_ptr())
            }
        };

        let _ = ldr_unregister(cookie);
        CloseHandle(event);

        if module.is_null() {
            Err("GameAssembly.dll handle null after LDR notification".to_string())
        } else {
            log::log_info(
                "bootstrap",
                format!("GameAssembly.dll loaded at 0x{:X}", module as usize),
            );
            Ok(module)
        }
    }
}

unsafe fn module_path(module: HMODULE) -> Result<PathBuf, String> {
    unsafe {
        let mut buf = [0u16; 1024];
        let len = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
        if len == 0 || len >= buf.len() {
            return Err("GetModuleFileNameW failed for GameAssembly.dll".to_string());
        }
        Ok(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }
}

fn bootstrap_main() {
    if let Some(cfg) = CONFIG.get()
        && !cfg.log_path.as_os_str().is_empty()
    {
        let _ = log::init_log(&cfg.log_path);
    }
    let veh_ok = install_veh();
    log::log_info("bootstrap", format!("SDK bootstrap started (veh={veh_ok})"));

    let ga_module = match unsafe { wait_for_game_assembly() } {
        Ok(m) => m,
        Err(e) => {
            log::log_error(
                "bootstrap",
                format!("failed to locate GameAssembly.dll: {e}"),
            );
            return;
        }
    };

    let ga_path = match unsafe { module_path(ga_module) } {
        Ok(p) => p,
        Err(e) => {
            log::log_error("bootstrap", e);
            return;
        }
    };

    match verify_game_assembly_sha256(&ga_path, GAME_ASSEMBLY_SHA256) {
        Ok(actual) => {
            log::log_info(
                "bootstrap",
                format!("GameAssembly.dll SHA256 verified: {actual}"),
            );
            if let Some(cb) = callbacks().on_sha256_verified {
                cb(&actual);
            }
        }
        Err(e) => {
            log::log_error(
                "bootstrap",
                format!("SHA256 verification failed, aborting hooks: {e}"),
            );
            return;
        }
    }

    let api = match unsafe { Il2CppApi::init_global(ga_module) } {
        Ok(a) => a,
        Err(e) => {
            log::log_error("bootstrap", format!("Il2CppApi::init_global failed: {e}"));
            return;
        }
    };
    log::log_info(
        "bootstrap",
        "Il2CppApi resolved all GameAssembly.dll exports",
    );

    if let Err(e) = unsafe { install_lifecycle_hooks(api) } {
        log::log_error("bootstrap", format!("install_lifecycle_hooks failed: {e}"));
        return;
    }
    log::log_info("bootstrap", "all lifecycle hooks installed and enabled");
}

unsafe fn install_one_raw(
    hooks: &mut Vec<HookGuard>,
    name: &str,
    target: *mut c_void,
    detour: *mut c_void,
    orig_slot: &AtomicUsize,
) -> Result<(), String> {
    unsafe {
        let mut guard =
            HookGuard::create_raw(target, detour).map_err(|e| format!("hook {name}: {e}"))?;
        orig_slot.store(guard.original_ptr() as usize, Ordering::Release);
        guard.enable().map_err(|e| format!("enable {name}: {e}"))?;
        log::log_info(
            "hooks",
            format!(
                "hooked {name} at 0x{:X} (trampoline 0x{:X})",
                target as usize,
                guard.original_ptr() as usize
            ),
        );
        hooks.push(guard);
        Ok(())
    }
}

unsafe fn install_one_rva(
    hooks: &mut Vec<HookGuard>,
    api: &Il2CppApi,
    name: &str,
    method: crate::generated::MethodRva,
    detour: *mut c_void,
    orig_slot: &AtomicUsize,
) -> Result<(), String> {
    unsafe {
        let mut guard =
            HookGuard::create_rva(api, method, detour).map_err(|e| format!("hook {name}: {e}"))?;
        orig_slot.store(guard.original_ptr() as usize, Ordering::Release);
        guard.enable().map_err(|e| format!("enable {name}: {e}"))?;
        log::log_info(
            "hooks",
            format!(
                "hooked {name} RVA 0x{:X} (trampoline 0x{:X})",
                method.rva,
                guard.original_ptr() as usize
            ),
        );
        hooks.push(guard);
        Ok(())
    }
}

unsafe fn install_lifecycle_hooks(api: &Il2CppApi) -> Result<(), String> {
    unsafe {
        let mut hooks = Vec::with_capacity(7);

        install_one_raw(
            &mut hooks,
            "il2cpp_init",
            api.il2cpp_init as *mut c_void,
            detour_il2cpp_init as *mut c_void,
            &ORIG_IL2CPP_INIT,
        )?;
        install_one_raw(
            &mut hooks,
            "il2cpp_shutdown",
            api.il2cpp_shutdown as *mut c_void,
            detour_il2cpp_shutdown as *mut c_void,
            &ORIG_IL2CPP_SHUTDOWN,
        )?;
        install_one_rva(
            &mut hooks,
            api,
            "SceneManager::Internal_ActiveSceneChanged",
            rvas::unity_scene_management::scene_manager::INTERNAL_ACTIVE_SCENE_CHANGED,
            detour_active_scene_changed as *mut c_void,
            &ORIG_ACTIVE_SCENE_CHANGED,
        )?;
        install_one_rva(
            &mut hooks,
            api,
            "SceneManager::Internal_SceneLoaded",
            rvas::unity_scene_management::scene_manager::INTERNAL_SCENE_LOADED,
            detour_scene_loaded as *mut c_void,
            &ORIG_SCENE_LOADED,
        )?;
        install_one_rva(
            &mut hooks,
            api,
            "SceneManager::Internal_SceneUnloaded",
            rvas::unity_scene_management::scene_manager::INTERNAL_SCENE_UNLOADED,
            detour_scene_unloaded as *mut c_void,
            &ORIG_SCENE_UNLOADED,
        )?;
        install_one_rva(
            &mut hooks,
            api,
            "Proto.GameManager::Update",
            rvas::proto::game_manager::UPDATE,
            detour_game_manager_update as *mut c_void,
            &ORIG_GAME_MANAGER_UPDATE,
        )?;
        install_one_rva(
            &mut hooks,
            api,
            "Application::Internal_ApplicationQuit",
            rvas::unity_engine::application::INTERNAL_APPLICATION_QUIT,
            detour_application_quit as *mut c_void,
            &ORIG_APPLICATION_QUIT,
        )?;

        let store = ACTIVE_HOOKS.get_or_init(|| Mutex::new(Vec::new()));
        let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
        guard.extend(hooks);
        Ok(())
    }
}

unsafe extern "C" fn detour_il2cpp_init(domain_name: *const c_char) -> c_int {
    unsafe {
        let orig: fots_modloader_il2cpp::api::FnIl2CppInit =
            core::mem::transmute(ORIG_IL2CPP_INIT.load(Ordering::Acquire));
        let rc = orig(domain_name);
        guard_ffi("il2cpp_init", (), || {
            log::log_info("lifecycle", format!("il2cpp_init returned {rc}"));
            if let Some(cb) = callbacks().on_il2cpp_init {
                cb(rc);
            }
        });
        rc
    }
}

unsafe extern "C" fn detour_active_scene_changed(
    prev: Scene,
    next: Scene,
    method: *const MethodInfo,
) {
    unsafe {
        type FnType = unsafe extern "C" fn(Scene, Scene, *const MethodInfo);
        let orig: FnType = core::mem::transmute(ORIG_ACTIVE_SCENE_CHANGED.load(Ordering::Acquire));
        orig(prev, next, method);
        guard_ffi("Internal_ActiveSceneChanged", (), || {
            log::log_info(
                "lifecycle",
                format!(
                    "Internal_ActiveSceneChanged prev={} next={}",
                    prev.handle, next.handle
                ),
            );
            if let Some(cb) = callbacks().on_active_scene_changed {
                cb(prev, next);
            }
        });
    }
}

unsafe extern "C" fn detour_scene_loaded(scene: Scene, mode: i32, method: *const MethodInfo) {
    unsafe {
        type FnType = unsafe extern "C" fn(Scene, i32, *const MethodInfo);
        let orig: FnType = core::mem::transmute(ORIG_SCENE_LOADED.load(Ordering::Acquire));
        orig(scene, mode, method);
        guard_ffi("Internal_SceneLoaded", (), || {
            log::log_info(
                "lifecycle",
                format!("Internal_SceneLoaded scene={} mode={mode}", scene.handle),
            );
            if let Some(cb) = callbacks().on_scene_loaded {
                cb(scene, mode);
            }
        });
    }
}

unsafe extern "C" fn detour_scene_unloaded(scene: Scene, method: *const MethodInfo) {
    unsafe {
        type FnType = unsafe extern "C" fn(Scene, *const MethodInfo);
        let orig: FnType = core::mem::transmute(ORIG_SCENE_UNLOADED.load(Ordering::Acquire));
        orig(scene, method);
        guard_ffi("Internal_SceneUnloaded", (), || {
            log::log_info(
                "lifecycle",
                format!("Internal_SceneUnloaded scene={}", scene.handle),
            );
            if let Some(cb) = callbacks().on_scene_unloaded {
                cb(scene);
            }
        });
    }
}

unsafe extern "C" fn detour_game_manager_update(
    this: *mut Il2CppObject,
    method: *const MethodInfo,
) {
    unsafe {
        type FnType = unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo);
        let orig: FnType = core::mem::transmute(ORIG_GAME_MANAGER_UPDATE.load(Ordering::Acquire));
        orig(this, method);
        guard_ffi("Proto.GameManager::Update", (), || {
            queue::drain_main_thread();
            if let Some(cb) = callbacks().on_update {
                cb(GameManager(this));
            }
        });
    }
}

unsafe extern "C" fn detour_application_quit(method: *const MethodInfo) {
    unsafe {
        guard_ffi("Internal_ApplicationQuit", (), || {
            log::log_info("lifecycle", "Application::Internal_ApplicationQuit");
            if let Some(cb) = callbacks().on_application_quit {
                cb();
            }
        });
        type FnType = unsafe extern "C" fn(*const MethodInfo);
        let orig: FnType = core::mem::transmute(ORIG_APPLICATION_QUIT.load(Ordering::Acquire));
        orig(method);
    }
}

unsafe extern "C" fn detour_il2cpp_shutdown() {
    unsafe {
        guard_ffi("il2cpp_shutdown", (), || {
            log::log_info("lifecycle", "il2cpp_shutdown");
            if let Some(cb) = callbacks().on_il2cpp_shutdown {
                cb();
            }
            log::flush();
        });
        let orig: fots_modloader_il2cpp::api::FnIl2CppShutdown =
            core::mem::transmute(ORIG_IL2CPP_SHUTDOWN.load(Ordering::Acquire));
        orig();
    }
}
