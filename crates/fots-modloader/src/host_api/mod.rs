//! Central host services exposed to `Mods/*.dll` plugins through [`fots_modloader_abi::HostApi`].
//!
//! Owns the process-wide `HookGuard` registry, shared atomic/key-value flags,
//! Unity main-thread queue bridge, and panic-isolated lifecycle callback fan-out.

mod lifecycle;
#[cfg(test)]
mod tests;

pub use lifecycle::{
    broadcast_active_scene_changed, broadcast_application_quit, broadcast_dll_loaded_sync,
    broadcast_game_assembly_loaded, broadcast_il2cpp_init, broadcast_il2cpp_shutdown,
    broadcast_scene_loaded, broadcast_scene_unloaded, broadcast_unity_player_loaded,
    broadcast_update,
};

use crate::overlay;
use crate::prelaunch_ui;
use core::ffi::{CStr, c_char, c_void};
use core::mem::size_of;
use fots_modloader_abi::{
    ChatSendFn, FOTS_ABI_VERSION, HookApi, HostApi, LOG_ERROR, LOG_INFO, LOG_WARN,
    MainThreadTaskFn, PluginCallbacks, PrelaunchUiDrawFn, UiTabDrawFn,
};
use fots_modloader_il2cpp::Il2CppApi;
use fots_modloader_sdk::generated::MethodRva;
use fots_modloader_sdk::hooks::HookGuard;
use fots_modloader_sdk::log;
use fots_modloader_sdk::queue;
use fots_modloader_sdk::safety::guard_ffi;
use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

struct SyncHostApi(HostApi);
unsafe impl Send for SyncHostApi {}
unsafe impl Sync for SyncHostApi {}

static EXE_DIR_CSTR: OnceLock<CString> = OnceLock::new();
static MODS_DIR_CSTR: OnceLock<CString> = OnceLock::new();
static HOST_API_CELL: OnceLock<SyncHostApi> = OnceLock::new();

static GAME_ASSEMBLY_BASE: AtomicUsize = AtomicUsize::new(0);
static UNITY_PLAYER_BASE: AtomicUsize = AtomicUsize::new(0);

static NEXT_HOOK_HANDLE: AtomicU64 = AtomicU64::new(1);
static HOOK_REGISTRY: OnceLock<Mutex<HashMap<u64, HookGuard>>> = OnceLock::new();

static SHARED_FLAGS: OnceLock<RwLock<HashMap<String, u8>>> = OnceLock::new();

fn hook_registry() -> &'static Mutex<HashMap<u64, HookGuard>> {
    HOOK_REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn shared_flags() -> &'static RwLock<HashMap<String, u8>> {
    SHARED_FLAGS.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Initialize the static [`HostApi`] table once with resolved `exe_dir` and `mods_dir`.
pub fn init_host_api(exe_dir: &Path, mods_dir: &Path) -> *const HostApi {
    let exe_c =
        EXE_DIR_CSTR.get_or_init(|| fots_modloader_sdk::to_cstring(&exe_dir.to_string_lossy()));
    let mods_c =
        MODS_DIR_CSTR.get_or_init(|| fots_modloader_sdk::to_cstring(&mods_dir.to_string_lossy()));
    let holder = HOST_API_CELL.get_or_init(|| {
        SyncHostApi(HostApi {
            abi_version: FOTS_ABI_VERSION,
            struct_size: size_of::<HostApi>() as u32,
            exe_dir: exe_c.as_ptr(),
            mods_dir: mods_c.as_ptr(),
            hooks: hook_api(),
            log: host_log,
            game_assembly_base: host_game_assembly_base,
            unity_player_base: host_unity_player_base,
            enqueue_main_thread: host_enqueue_main_thread,
            register_callbacks: host_register_callbacks,
            register_ui_tab: host_register_ui_tab,
            set_shared_flag: host_set_shared_flag,
            get_shared_flag: host_get_shared_flag,
            show_prelaunch_ui: host_show_prelaunch_ui,
            register_chat_sink: host_register_chat_sink,
            push_chat_line: host_push_chat_line,
        })
    });
    &holder.0 as *const HostApi
}

/// Retrieve the initialized [`HostApi`] pointer (initializes with `"."` fallback if needed).
pub fn host_api_ptr() -> *const HostApi {
    init_host_api(Path::new("."), Path::new("."))
}

/// Return the central [`HookApi`] backed by `fots-loader`'s single `HookGuard` registry.
pub const fn hook_api() -> HookApi {
    HookApi {
        create_raw: hook_create_raw,
        create_rva: hook_create_rva,
        enable: hook_enable,
        disable: hook_disable,
        remove: hook_remove,
    }
}

/// Record the `GameAssembly.dll` base address.
pub fn set_game_assembly_base(base: usize) {
    if base != 0 {
        GAME_ASSEMBLY_BASE.store(base, Ordering::Release);
    }
}

/// Record the `UnityPlayer.dll` base address.
pub fn set_unity_player_base(base: usize) {
    if base != 0 {
        UNITY_PLAYER_BASE.store(base, Ordering::Release);
    }
}

/// Return the currently recorded `GameAssembly.dll` base address.
pub fn get_game_assembly_base() -> usize {
    let base = GAME_ASSEMBLY_BASE.load(Ordering::Acquire);
    if base != 0 {
        return base;
    }
    Il2CppApi::get().map(|a| a.module_base).unwrap_or(0)
}

/// Return the currently recorded `UnityPlayer.dll` base address.
pub fn get_unity_player_base() -> usize {
    UNITY_PLAYER_BASE.load(Ordering::Acquire)
}

/// Return the number of active hooks in the central registry.
pub fn active_hook_count() -> usize {
    hook_registry().try_lock().map(|g| g.len()).unwrap_or(0)
}

// --- HookApi FFI Implementation ---

unsafe fn insert_hook_guard(guard: HookGuard, out_orig: *mut *mut c_void) -> u64 {
    unsafe {
        if !out_orig.is_null() {
            *out_orig = guard.original_ptr();
        }
        let handle = NEXT_HOOK_HANDLE.fetch_add(1, Ordering::Relaxed);
        let mut reg = hook_registry().lock().unwrap_or_else(|e| e.into_inner());
        reg.insert(handle, guard);
        handle
    }
}

unsafe extern "C" fn hook_create_raw(
    target: *mut c_void,
    detour: *mut c_void,
    out_orig: *mut *mut c_void,
) -> u64 {
    unsafe {
        guard_ffi("hook_create_raw", 0, || {
            match HookGuard::create_raw(target, detour) {
                Ok(guard) => insert_hook_guard(guard, out_orig),
                Err(e) => {
                    log::log_error("hook-api", format!("create_raw failed: {e}"));
                    0
                }
            }
        })
    }
}

unsafe extern "C" fn hook_create_rva(
    rva: usize,
    icf_shared: u8,
    detour: *mut c_void,
    out_orig: *mut *mut c_void,
) -> u64 {
    unsafe {
        guard_ffi("hook_create_rva", 0, || {
            if icf_shared != 0 {
                log::log_error(
                    "hook-api",
                    format!("refusing ICF-shared RVA hook at 0x{rva:X} (icf_shared={icf_shared})"),
                );
                return 0;
            }
            if rva == 0 {
                log::log_error("hook-api", "refusing RVA hook with rva == 0");
                return 0;
            }
            let base = get_game_assembly_base();
            if base == 0 {
                log::log_error(
                    "hook-api",
                    format!("create_rva(0x{rva:X}) failed: GameAssembly.dll base not set"),
                );
                return 0;
            }
            let method = MethodRva {
                rva,
                arity: 0,
                icf_shared: false,
            };
            match HookGuard::create_rva_at_base(base, method, detour) {
                Ok(guard) => insert_hook_guard(guard, out_orig),
                Err(e) => {
                    log::log_error("hook-api", format!("create_rva(0x{rva:X}) failed: {e}"));
                    0
                }
            }
        })
    }
}

unsafe extern "C" fn hook_enable(handle: u64) -> i32 {
    guard_ffi("hook_enable", 0, || {
        if handle == 0 {
            return 0;
        }
        let mut reg = hook_registry().lock().unwrap_or_else(|e| e.into_inner());
        match reg.get_mut(&handle) {
            Some(guard) => match guard.enable() {
                Ok(()) => 1,
                Err(e) => {
                    log::log_error("hook-api", format!("enable({handle}) failed: {e}"));
                    0
                }
            },
            None => 0,
        }
    })
}

unsafe extern "C" fn hook_disable(handle: u64) -> i32 {
    guard_ffi("hook_disable", 0, || {
        if handle == 0 {
            return 0;
        }
        let mut reg = hook_registry().lock().unwrap_or_else(|e| e.into_inner());
        match reg.get_mut(&handle) {
            Some(guard) => match guard.disable() {
                Ok(()) => 1,
                Err(e) => {
                    log::log_error("hook-api", format!("disable({handle}) failed: {e}"));
                    0
                }
            },
            None => 0,
        }
    })
}

unsafe extern "C" fn hook_remove(handle: u64) -> i32 {
    guard_ffi("hook_remove", 0, || {
        if handle == 0 {
            return 0;
        }
        let mut reg = hook_registry().lock().unwrap_or_else(|e| e.into_inner());
        i32::from(reg.remove(&handle).is_some())
    })
}

// --- HostApi FFI Functions ---

unsafe extern "C" fn host_log(level: u32, tag: *const c_char, msg: *const c_char) {
    unsafe {
        guard_ffi("host_log", (), || {
            let tag_s = if tag.is_null() {
                std::borrow::Cow::Borrowed("plugin")
            } else {
                CStr::from_ptr(tag).to_string_lossy()
            };
            let msg_s = if msg.is_null() {
                std::borrow::Cow::Borrowed("")
            } else {
                CStr::from_ptr(msg).to_string_lossy()
            };
            let sdk_lvl = match level {
                LOG_ERROR => fots_modloader_sdk::logging::Level::ERROR,
                LOG_WARN => fots_modloader_sdk::logging::Level::WARN,
                LOG_INFO => fots_modloader_sdk::logging::Level::INFO,
                3 => fots_modloader_sdk::logging::Level::DEBUG,
                4 => fots_modloader_sdk::logging::Level::TRACE,
                _ => fots_modloader_sdk::logging::Level::INFO,
            };
            let mod_name = crate::log_store::infer_mod_name(tag_s.as_ref());
            if fots_modloader_sdk::logging::is_initialized() {
                fots_modloader_sdk::logging::log_structured(
                    sdk_lvl,
                    &mod_name,
                    tag_s.as_ref(),
                    msg_s.as_ref(),
                );
            } else {
                let ring_lvl = crate::log_store::level_to_u8(sdk_lvl);
                crate::log_store::push_entry(ring_lvl, tag_s.as_ref(), msg_s.as_ref());
                match level {
                    LOG_WARN => log::log_warn(tag_s.as_ref(), msg_s.as_ref()),
                    LOG_ERROR => log::log_error(tag_s.as_ref(), msg_s.as_ref()),
                    LOG_INFO => log::log_info(tag_s.as_ref(), msg_s.as_ref()),
                    _ => log::log_info(tag_s.as_ref(), msg_s.as_ref()),
                }
            }
        });
    }
}

unsafe extern "C" fn host_game_assembly_base() -> usize {
    get_game_assembly_base()
}

unsafe extern "C" fn host_unity_player_base() -> usize {
    get_unity_player_base()
}

unsafe extern "C" fn host_enqueue_main_thread(cb: MainThreadTaskFn, user_data: *mut c_void) -> u8 {
    unsafe {
        guard_ffi("host_enqueue_main_thread", 0, || {
            let ud = user_data as usize;
            queue::enqueue_main_thread(move || {
                guard_ffi("plugin_main_thread_task", (), || {
                    cb(ud as *mut c_void);
                });
            });
            1
        })
    }
}

unsafe extern "C" fn host_register_callbacks(callbacks: *const PluginCallbacks) -> u32 {
    unsafe {
        guard_ffi("host_register_callbacks", 0, || {
            if callbacks.is_null() {
                return 0;
            }
            lifecycle::register_callbacks(*callbacks)
        })
    }
}

unsafe extern "C" fn host_register_ui_tab(
    title: *const c_char,
    draw_cb: UiTabDrawFn,
    user_data: *mut c_void,
) -> u32 {
    unsafe {
        guard_ffi("host_register_ui_tab", 0, || {
            overlay::register_ui_tab(title, draw_cb, user_data)
        })
    }
}

/// Set a cross-plugin shared flag by string key.
pub fn set_shared_flag_str(key: &str, value: u8) {
    let mut map = shared_flags().write().unwrap_or_else(|e| e.into_inner());
    map.insert(key.to_string(), value);
}

/// Read a cross-plugin shared flag by string key (`0` if unset).
pub fn get_shared_flag_str(key: &str) -> u8 {
    let map = shared_flags().read().unwrap_or_else(|e| e.into_inner());
    map.get(key).copied().unwrap_or(0)
}

unsafe extern "C" fn host_set_shared_flag(key: *const c_char, value: u8) {
    unsafe {
        guard_ffi("host_set_shared_flag", (), || {
            if key.is_null() {
                return;
            }
            let k = CStr::from_ptr(key).to_string_lossy();
            set_shared_flag_str(k.as_ref(), value);
        });
    }
}

unsafe extern "C" fn host_get_shared_flag(key: *const c_char) -> u8 {
    unsafe {
        guard_ffi("host_get_shared_flag", 0, || {
            if key.is_null() {
                return 0;
            }
            let k = CStr::from_ptr(key).to_string_lossy();
            get_shared_flag_str(k.as_ref())
        })
    }
}

unsafe extern "C" fn host_show_prelaunch_ui(
    title: *const c_char,
    width: u32,
    height: u32,
    draw_cb: PrelaunchUiDrawFn,
    user_data: *mut c_void,
) -> i32 {
    unsafe {
        guard_ffi("host_show_prelaunch_ui", 0, || {
            prelaunch_ui::show_prelaunch_ui(title, width, height, draw_cb, user_data)
        })
    }
}

unsafe extern "C" fn host_register_chat_sink(on_send: ChatSendFn, user_data: *mut c_void) {
    unsafe {
        guard_ffi("host_register_chat_sink", (), || {
            overlay::register_chat_sink(on_send, user_data);
        });
    }
}

unsafe extern "C" fn host_push_chat_line(sender_utf8: *const c_char, text_utf8: *const c_char) {
    unsafe {
        guard_ffi("host_push_chat_line", (), || {
            overlay::push_chat_line(sender_utf8, text_utf8);
        });
    }
}
