//! Panic-isolated plugin lifecycle callback registry and broadcasters.

use core::ffi::{c_char, c_void};
use fots_modloader_abi::PluginCallbacks;
use fots_modloader_sdk::log;
use fots_modloader_sdk::safety::guard_ffi;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

const MAX_SYNC_DLL_CALLBACKS: usize = 64;

struct SendCallbacks(PluginCallbacks);
unsafe impl Send for SendCallbacks {}
unsafe impl Sync for SendCallbacks {}

struct RegisteredCallbacks {
    id: u32,
    callbacks: SendCallbacks,
    unity_notified: bool,
    ga_notified: bool,
}

struct SyncDllSlot {
    cb: AtomicUsize,
    user_data: AtomicUsize,
}

impl SyncDllSlot {
    const fn empty() -> Self {
        Self {
            cb: AtomicUsize::new(0),
            user_data: AtomicUsize::new(0),
        }
    }
}

static SYNC_DLL_COUNT: AtomicUsize = AtomicUsize::new(0);
static SYNC_DLL_SLOTS: [SyncDllSlot; MAX_SYNC_DLL_CALLBACKS] =
    [const { SyncDllSlot::empty() }; MAX_SYNC_DLL_CALLBACKS];

static NEXT_CALLBACK_ID: AtomicU32 = AtomicU32::new(1);
static CALLBACK_REGISTRY: OnceLock<Mutex<Vec<RegisteredCallbacks>>> = OnceLock::new();

fn callback_registry() -> &'static Mutex<Vec<RegisteredCallbacks>> {
    CALLBACK_REGISTRY.get_or_init(|| Mutex::new(Vec::new()))
}

pub(super) fn register_callbacks(cb: PluginCallbacks) -> u32 {
    let id = NEXT_CALLBACK_ID.fetch_add(1, Ordering::Relaxed);

    if let Some(sync_fn) = cb.on_dll_loaded_sync {
        let slot_idx = SYNC_DLL_COUNT.fetch_add(1, Ordering::AcqRel);
        if slot_idx < MAX_SYNC_DLL_CALLBACKS {
            SYNC_DLL_SLOTS[slot_idx]
                .user_data
                .store(cb.user_data as usize, Ordering::Release);
            SYNC_DLL_SLOTS[slot_idx]
                .cb
                .store(sync_fn as usize, Ordering::Release);
        } else {
            log::log_warn(
                "host-api",
                "max synchronous DLL notification callbacks reached",
            );
        }
    }

    let mut reg = callback_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reg.push(RegisteredCallbacks {
        id,
        callbacks: SendCallbacks(cb),
        unity_notified: false,
        ga_notified: false,
    });
    id
}

/// Wait-free synchronous DLL load fan-out safe to invoke under the Windows Loader Lock.
///
/// # Safety
/// `base_name_utf8` must be a valid NUL-terminated UTF-8 C string for the duration of the call.
pub unsafe fn broadcast_dll_loaded_sync(base_name_utf8: *const c_char, base: usize) {
    unsafe {
        let count = SYNC_DLL_COUNT
            .load(Ordering::Acquire)
            .min(MAX_SYNC_DLL_CALLBACKS);
        for slot in &SYNC_DLL_SLOTS[..count] {
            let fn_addr = slot.cb.load(Ordering::Acquire);
            if fn_addr == 0 {
                continue;
            }
            let ud = slot.user_data.load(Ordering::Acquire) as *mut c_void;
            type FnSync = unsafe extern "C" fn(*const c_char, usize, *mut c_void);
            let f: FnSync = core::mem::transmute(fn_addr);
            guard_ffi("plugin_on_dll_loaded_sync", (), || {
                f(base_name_utf8, base, ud);
            });
        }
    }
}

type FnModuleLoaded = unsafe extern "C" fn(usize, *mut c_void);

fn broadcast_module_loaded_once(
    base: usize,
    guard_tag: &str,
    mark_and_get: fn(&mut RegisteredCallbacks) -> Option<FnModuleLoaded>,
) {
    if base == 0 {
        return;
    }
    let targets: Vec<(u32, FnModuleLoaded, usize)> = {
        let mut reg = callback_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for entry in reg.iter_mut() {
            if let Some(f) = mark_and_get(entry) {
                out.push((entry.id, f, entry.callbacks.0.user_data as usize));
            }
        }
        out
    };
    for (id, f, ud) in targets {
        guard_ffi(&format!("{guard_tag}#{id}"), (), || unsafe {
            f(base, ud as *mut c_void);
        });
    }
}

/// Broadcast `on_unity_player_loaded` once per registered callback entry (outside Loader Lock).
pub fn broadcast_unity_player_loaded(base: usize) {
    broadcast_module_loaded_once(base, "plugin_on_unity_player_loaded", |entry| {
        if entry.unity_notified {
            return None;
        }
        entry.unity_notified = true;
        entry.callbacks.0.on_unity_player_loaded
    });
}

/// Broadcast `on_game_assembly_loaded` once per registered callback entry after SHA256 verification.
pub fn broadcast_game_assembly_loaded(base: usize) {
    broadcast_module_loaded_once(base, "plugin_on_game_assembly_loaded", |entry| {
        if entry.ga_notified {
            return None;
        }
        entry.ga_notified = true;
        entry.callbacks.0.on_game_assembly_loaded
    });
}

fn snapshot_callbacks() -> Vec<(u32, PluginCallbacks)> {
    let reg = callback_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reg.iter().map(|e| (e.id, e.callbacks.0)).collect()
}

pub fn broadcast_il2cpp_init(ret: i32) {
    for (id, cb) in snapshot_callbacks() {
        if let Some(f) = cb.on_il2cpp_init {
            guard_ffi(&format!("plugin_on_il2cpp_init#{id}"), (), || unsafe {
                f(ret, cb.user_data);
            });
        }
    }
}

pub fn broadcast_active_scene_changed(prev_scene: i32, next_scene: i32) {
    for (id, cb) in snapshot_callbacks() {
        if let Some(f) = cb.on_active_scene_changed {
            guard_ffi(
                &format!("plugin_on_active_scene_changed#{id}"),
                (),
                || unsafe {
                    f(prev_scene, next_scene, cb.user_data);
                },
            );
        }
    }
}

pub fn broadcast_scene_loaded(scene_handle: i32, mode: i32) {
    for (id, cb) in snapshot_callbacks() {
        if let Some(f) = cb.on_scene_loaded {
            guard_ffi(&format!("plugin_on_scene_loaded#{id}"), (), || unsafe {
                f(scene_handle, mode, cb.user_data);
            });
        }
    }
}

pub fn broadcast_scene_unloaded(scene_handle: i32) {
    for (id, cb) in snapshot_callbacks() {
        if let Some(f) = cb.on_scene_unloaded {
            guard_ffi(&format!("plugin_on_scene_unloaded#{id}"), (), || unsafe {
                f(scene_handle, cb.user_data);
            });
        }
    }
}

/// Broadcast `on_update` to all registered plugins on the Unity main thread.
///
/// # Safety
/// `game_manager` must be a valid `GameManager` pointer (or null if unavailable) for the call.
pub unsafe fn broadcast_update(game_manager: *mut c_void, dt_secs: f32) {
    unsafe {
        for (id, cb) in snapshot_callbacks() {
            if let Some(f) = cb.on_update {
                guard_ffi(&format!("plugin_on_update#{id}"), (), || {
                    f(game_manager, dt_secs, cb.user_data);
                });
            }
        }
    }
}

/// Broadcast `on_application_quit` in reverse registration order.
pub fn broadcast_application_quit() {
    for (id, cb) in snapshot_callbacks().into_iter().rev() {
        if let Some(f) = cb.on_application_quit {
            guard_ffi(&format!("plugin_on_application_quit#{id}"), (), || unsafe {
                f(cb.user_data);
            });
        }
    }
}

/// Broadcast `on_il2cpp_shutdown` in reverse registration order.
pub fn broadcast_il2cpp_shutdown() {
    for (id, cb) in snapshot_callbacks().into_iter().rev() {
        if let Some(f) = cb.on_il2cpp_shutdown {
            guard_ffi(&format!("plugin_on_il2cpp_shutdown#{id}"), (), || unsafe {
                f(cb.user_data);
            });
        }
    }
}
