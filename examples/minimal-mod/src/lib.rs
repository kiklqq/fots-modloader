//! Minimal drop-in `Mods/minimal_mod.dll` plugin built on `fots-modloader-abi` v1
//! and `fots-modloader-sdk`.
//!
//! Demonstrates:
//! - Exporting `fots_plugin_info`, `fots_plugin_init`, and `fots_plugin_shutdown`
//! - Routing logs across the DLL boundary through `HostLog`
//! - Registering main-thread `GameManager::Update` lifecycle callbacks
//! - Probing IL2CPP types safely on the Unity main thread (`GameManager`, `ProtoCharacter`)
//! - Rendering a custom tab inside the `F9` DX11 `egui` overlay

use core::ffi::{c_char, c_void};
use fots_modloader_abi::{
    FOTS_ABI_VERSION, HostApi, PLUGIN_FLAG_RUNTIME_INIT, PluginCallbacks, PluginInfo, UiApi,
};
use fots_modloader_il2cpp::Il2CppApi;
use fots_modloader_sdk::safety::guard_ffi;
use fots_modloader_sdk::{GameManager, HostLog, Object, ProtoCharacter, to_cstring};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

static HOST_LOG: HostLog = HostLog::new("minimal-mod");
static PROBE_DONE: AtomicBool = AtomicBool::new(false);
static UPDATE_FRAMES: AtomicU64 = AtomicU64::new(0);
static LAST_CHAR_COUNT: AtomicUsize = AtomicUsize::new(0);

static PLUGIN_INFO: PluginInfo = PluginInfo {
    abi_version: FOTS_ABI_VERSION,
    flags: PLUGIN_FLAG_RUNTIME_INIT,
    load_order: 100,
    name: c"Minimal Mod".as_ptr(),
    version: c"0.0.1".as_ptr(),
};

/// Required ABI v1 metadata export.
#[unsafe(no_mangle)]
pub extern "C" fn fots_plugin_info() -> *const PluginInfo {
    &PLUGIN_INFO
}

/// Runtime initialization called once `GameAssembly.dll` is loaded and verified.
///
/// # Safety
/// `host` must be a valid `HostApi` pointer provided by `modloader.dll`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fots_plugin_init(host: *const HostApi) -> i32 {
    if host.is_null() {
        return 0;
    }
    let host = unsafe { &*host };
    if host.abi_version != FOTS_ABI_VERSION {
        return 0;
    }

    HOST_LOG.attach(host.log);
    let ga_base = unsafe { (host.game_assembly_base)() };
    if ga_base == 0 {
        HOST_LOG.error("GameAssembly.dll base is null");
        return 0;
    }
    if let Err(err) = unsafe { Il2CppApi::init_global(ga_base as *mut c_void) } {
        HOST_LOG.error(format!("failed to bind Il2CppApi: {err}"));
        return 0;
    }

    let callbacks = PluginCallbacks {
        on_update: Some(on_update),
        on_application_quit: Some(on_application_quit),
        ..PluginCallbacks::default()
    };
    unsafe {
        (host.register_callbacks)(&callbacks);
        (host.register_ui_tab)(c"Minimal Mod".as_ptr(), draw_tab, core::ptr::null_mut());
    }

    HOST_LOG.info("initialized minimal-mod example plugin");
    1
}

/// Optional shutdown hook invoked on game exit.
#[unsafe(no_mangle)]
pub extern "C" fn fots_plugin_shutdown() {
    HOST_LOG.info("shutting down minimal-mod");
    HOST_LOG.detach();
}

unsafe extern "C" fn on_update(gm_ptr: *mut c_void, _dt_secs: f32, _user_data: *mut c_void) {
    guard_ffi("minimal_mod::on_update", (), || {
        let frame = UPDATE_FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
        if PROBE_DONE.swap(true, Ordering::AcqRel) {
            return;
        }
        HOST_LOG.info(format!(
            "first GameManager::Update (frame={frame}, gm=0x{:X})",
            gm_ptr as usize
        ));

        match unsafe { GameManager::instance() } {
            Ok(Some(gm)) => {
                if let Ok(down) = unsafe { gm.get_down() } {
                    HOST_LOG.info(format!(
                        "GameManager::get_down() = ({:.2}, {:.2}, {:.2})",
                        down.x, down.y, down.z
                    ));
                }
            }
            Ok(None) => HOST_LOG.warn("GameManager::instance() returned null"),
            Err(e) => HOST_LOG.error(format!("GameManager::instance() failed: {e}")),
        }

        if let Ok(chars) = unsafe { Object::find_objects_of_type::<ProtoCharacter>(true) } {
            let count = unsafe { chars.len() };
            LAST_CHAR_COUNT.store(count, Ordering::Relaxed);
            HOST_LOG.info(format!("found {count} Proto.Character object(s)"));
        }
    });
}

unsafe extern "C" fn on_application_quit(_user_data: *mut c_void) {
    let frames = UPDATE_FRAMES.load(Ordering::Relaxed);
    HOST_LOG.info(format!("application quit after {frames} update frame(s)"));
}

unsafe extern "C" fn draw_tab(ui: *mut c_void, api: *const UiApi, _user_data: *mut c_void) {
    if ui.is_null() || api.is_null() {
        return;
    }
    guard_ffi("minimal_mod::draw_tab", (), || unsafe {
        let api = &*api;
        (api.heading)(ui, c"Minimal Mod Example".as_ptr());
        let status = to_cstring(&format!(
            "Update frames: {} | Last character count: {}",
            UPDATE_FRAMES.load(Ordering::Relaxed),
            LAST_CHAR_COUNT.load(Ordering::Relaxed),
        ));
        (api.label)(ui, status.as_ptr() as *const c_char);
        if (api.button)(ui, c"Re-run IL2CPP probe".as_ptr()) != 0 {
            PROBE_DONE.store(false, Ordering::Release);
        }
    });
}
