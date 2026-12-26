//! Native `F8` cursor & camera-input toggle plus Unity New Input System action blocking
//! backed by the game's own `Proto.UIManager`.
//!
//! - Hooks `Proto.UIManager::ShowCursor` (`0x86BC40`) to capture the live `UIManager` instance
//!   and override cursor locking while `F8` or the `F9` overlay is active.
//! - Hooks `Proto.UIManager::RefreshEnableActions` (`0x86A240`, non-ICF) to block mid-chat or
//!   focused-overlay-textbox re-enables and disables all 16 action maps via
//!   `UnityEngine.InputSystem.InputActionAsset::Disable` (`0x2551D10`).

use crate::host_api;
use core::ffi::c_void;
use fots_modloader_il2cpp::{Il2CppApi, Il2CppObject, MethodInfo};
use fots_modloader_sdk::generated::{offsets, rvas};
use fots_modloader_sdk::il2cpp::invoke::invoke_raw;
use fots_modloader_sdk::log;
use fots_modloader_sdk::safety::guard_ffi;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

const RVA_CURSOR_GET_LOCK_STATE: usize = 0x2B0C200;
/// `UnityEngine.Cursor::get_visible()` (`0x182B0C230`).
pub(crate) const RVA_CURSOR_GET_VISIBLE: usize = 0x2B0C230;
/// `UnityEngine.Cursor::set_lockState(CursorLockMode)` (`0x182B0C260`).
pub(crate) const RVA_CURSOR_SET_LOCK_STATE: usize = 0x2B0C260;
/// `UnityEngine.Cursor::set_visible(bool)` (`0x182B0C2A0`).
pub(crate) const RVA_CURSOR_SET_VISIBLE: usize = 0x2B0C2A0;
/// `UnityEngine.InputSystem.InputActionAsset::Disable()` (non-ICF) fallback RVA.
pub(crate) const RVA_INPUT_ACTION_ASSET_DISABLE: usize = 0x2551D10;
/// `UnityEngine.InputSystem.InputActionMap.m_EnabledActionsCount` (`cmpl $0, 0x48(%rcx)` in `0x182145E60`).
pub(crate) const OFF_INPUT_ACTION_MAP_ENABLED_COUNT: usize = 0x48;

pub(crate) const FLAG_AUTOTEST_CURSOR_VISIBLE: &str = "autotest_cursor_visible";
pub(crate) const FLAG_AUTOTEST_ACTIONS_ENABLED: &str = "autotest_actions_enabled";

type FnShowCursor =
    unsafe extern "C" fn(this: *mut c_void, show: u8, restore_pos: u8, mi: *const MethodInfo);
type FnRefreshShowCursor =
    unsafe extern "C" fn(this: *mut c_void, restore_pos: u8, mi: *const MethodInfo);
type FnRefreshEnableActions = unsafe extern "C-unwind" fn(this: *mut c_void, mi: *const MethodInfo);
type FnInputActionAssetDisable =
    unsafe extern "C-unwind" fn(this: *mut c_void, mi: *const MethodInfo);
type FnCameraControllerEnableActions =
    unsafe extern "C-unwind" fn(this: *mut c_void, enable: u8, mi: *const MethodInfo);
type FnCursorGetLockState = unsafe extern "C" fn(mi: *const MethodInfo) -> i32;
type FnCursorGetVisible = unsafe extern "C" fn(mi: *const MethodInfo) -> u8;
type FnCursorSetVisible = unsafe extern "C" fn(visible: u8, mi: *const MethodInfo);
type FnCursorSetLockState = unsafe extern "C" fn(lock_state: i32, mi: *const MethodInfo);

static F8_FORCED: AtomicBool = AtomicBool::new(false);
static OVERLAY_OPEN: AtomicBool = AtomicBool::new(false);
static INPUT_ACTIONS_BLOCKED: AtomicBool = AtomicBool::new(false);
static UI_MANAGER_PTR: AtomicUsize = AtomicUsize::new(0);
static ORIG_SHOW_CURSOR: AtomicUsize = AtomicUsize::new(0);
static HOOK_HANDLE: AtomicU64 = AtomicU64::new(0);
static ORIG_REFRESH_ENABLE_ACTIONS: AtomicUsize = AtomicUsize::new(0);
static REFRESH_ACTIONS_HOOK_HANDLE: AtomicU64 = AtomicU64::new(0);
static INPUT_ACTION_ASSET_DISABLE_METHOD: AtomicUsize = AtomicUsize::new(0);

#[inline]
unsafe fn read_ptr(base: *mut c_void, offset: usize) -> *mut c_void {
    unsafe {
        fots_modloader_sdk::il2cpp::read_ptr(base as *const Il2CppObject, offset) as *mut c_void
    }
}

#[inline]
unsafe fn is_unity_object_alive(ptr: *mut c_void) -> bool {
    unsafe { fots_modloader_sdk::unity::is_unity_object_alive(ptr as *const Il2CppObject) }
}

/// Resolve the live `Proto.UIManager` on the Unity main thread, validating the cached pointer
/// with `is_unity_object_alive` and falling back to `GameManager::instance()` after scene loads.
unsafe fn resolve_live_ui_manager() -> *mut c_void {
    unsafe {
        let cached = UI_MANAGER_PTR.load(Ordering::Acquire) as *mut c_void;
        if is_unity_object_alive(cached) {
            return cached;
        }
        let Ok(Some(gm)) = fots_modloader_sdk::unity::GameManager::instance() else {
            return core::ptr::null_mut();
        };
        let gm_ptr = gm.as_ptr() as *mut c_void;
        if !is_unity_object_alive(gm_ptr) {
            return core::ptr::null_mut();
        }
        let player = read_ptr(gm_ptr, offsets::proto::game_manager::instance::LOCAL_PLAYER);
        if is_unity_object_alive(player) {
            let ui = read_ptr(player, offsets::proto::player_manager::instance::UI);
            if is_unity_object_alive(ui) {
                UI_MANAGER_PTR.store(ui as usize, Ordering::Release);
                return ui;
            }
        }
        let default_ui = read_ptr(
            gm_ptr,
            offsets::proto::game_manager::instance::DEFAULT_UI_MANAGER,
        );
        if is_unity_object_alive(default_ui) {
            UI_MANAGER_PTR.store(default_ui as usize, Ordering::Release);
            return default_ui;
        }
        core::ptr::null_mut()
    }
}

unsafe fn resolve_input_action_asset(ui_mgr: *mut c_void) -> *mut c_void {
    unsafe {
        if !is_unity_object_alive(ui_mgr) {
            return core::ptr::null_mut();
        }
        let player = read_ptr(ui_mgr, offsets::proto::ui_manager::instance::PLAYER);
        if !is_unity_object_alive(player) {
            return core::ptr::null_mut();
        }
        let action_mgr = read_ptr(
            player,
            offsets::proto::player_manager::instance::ACTION_MANAGER_BACKING,
        );
        if !is_unity_object_alive(action_mgr) {
            return core::ptr::null_mut();
        }
        let player_actions = read_ptr(
            action_mgr,
            offsets::proto::action_manager::instance::ACTIONS,
        );
        if player_actions.is_null() {
            return core::ptr::null_mut();
        }
        read_ptr(
            player_actions,
            offsets::proto::player_actions::instance::ASSET_BACKING,
        )
    }
}

unsafe fn disable_input_action_asset(ga_base: usize, ui_mgr: *mut c_void) {
    unsafe {
        let asset = resolve_input_action_asset(ui_mgr);
        if asset.is_null() {
            return;
        }
        if let Some(api) = Il2CppApi::get() {
            let mut method_addr = INPUT_ACTION_ASSET_DISABLE_METHOD.load(Ordering::Acquire);
            if method_addr == 0 {
                let klass = (api.il2cpp_object_get_class)(asset as *const Il2CppObject);
                if !klass.is_null() {
                    let mi = (api.il2cpp_class_get_method_from_name)(klass, c"Disable".as_ptr(), 0);
                    if !mi.is_null() {
                        method_addr = mi as usize;
                        INPUT_ACTION_ASSET_DISABLE_METHOD.store(method_addr, Ordering::Release);
                    }
                }
            }
            if method_addr != 0 {
                if let Err(err) = invoke_raw(
                    api,
                    method_addr as *const MethodInfo,
                    asset,
                    &mut [],
                    "InputActionAsset::Disable",
                ) {
                    log::log_warn("cursor", err);
                }
                return;
            }
        }
        let disable_fn: FnInputActionAssetDisable =
            core::mem::transmute((ga_base + RVA_INPUT_ACTION_ASSET_DISABLE) as *const c_void);
        disable_fn(asset, core::ptr::null());
    }
}

unsafe fn restore_free_cam_actions_if_needed(ga_base: usize, ui_mgr: *mut c_void) {
    unsafe {
        // Free-cam restore: when no Character is bound, RefreshEnableActions leaves CameraController
        // actions disabled. Re-enable CameraController actions unless cursor is forced free (F8/F9)
        // or keyboard actions are blocked (T-chat / overlay text input).
        if is_cursor_forced() || INPUT_ACTIONS_BLOCKED.load(Ordering::Acquire) {
            return;
        }
        if !is_unity_object_alive(ui_mgr) {
            return;
        }
        let player = read_ptr(ui_mgr, offsets::proto::ui_manager::instance::PLAYER);
        if !is_unity_object_alive(player) {
            return;
        }
        let character = read_ptr(
            player,
            offsets::proto::player_manager::instance::CHARACTER_BACKING,
        );
        let cam_ctrl = read_ptr(
            player,
            offsets::proto::player_manager::instance::CAMERA_CONTROLLER_BACKING,
        );
        if !is_unity_object_alive(character) && is_unity_object_alive(cam_ctrl) {
            let rva = rvas::proto::camera_controller::ENABLE_ACTIONS.rva;
            let enable_cam: FnCameraControllerEnableActions =
                core::mem::transmute((ga_base + rva) as *const c_void);
            enable_cam(cam_ctrl, 1, core::ptr::null());
        }
    }
}

unsafe fn restore_input_actions(ga_base: usize, ui_mgr: *mut c_void) {
    unsafe {
        if !is_unity_object_alive(ui_mgr) {
            return;
        }
        let orig = ORIG_REFRESH_ENABLE_ACTIONS.load(Ordering::Acquire);
        if orig != 0 {
            let f: FnRefreshEnableActions = core::mem::transmute(orig);
            f(ui_mgr, core::ptr::null());
        } else {
            let rva = rvas::proto::ui_manager::REFRESH_ENABLE_ACTIONS.rva;
            let f: FnRefreshEnableActions = core::mem::transmute((ga_base + rva) as *const c_void);
            f(ui_mgr, core::ptr::null());
        }
        restore_free_cam_actions_if_needed(ga_base, ui_mgr);
    }
}

unsafe extern "C" fn detour_show_cursor(
    this: *mut c_void,
    show: u8,
    restore_pos: u8,
    mi: *const MethodInfo,
) {
    unsafe {
        if !this.is_null() {
            UI_MANAGER_PTR.store(this as usize, Ordering::Release);
        }
        let effective_show = if is_cursor_forced() { 1u8 } else { show };
        let orig = ORIG_SHOW_CURSOR.load(Ordering::Acquire);
        if orig != 0 {
            let f: FnShowCursor = core::mem::transmute(orig);
            f(this, effective_show, restore_pos, mi);
        }
    }
}

unsafe extern "C-unwind" fn detour_refresh_enable_actions(
    this: *mut c_void,
    mi: *const MethodInfo,
) {
    unsafe {
        if !this.is_null() {
            UI_MANAGER_PTR.store(this as usize, Ordering::Release);
        }
        if INPUT_ACTIONS_BLOCKED.load(Ordering::Acquire) {
            let ga_base = host_api::get_game_assembly_base();
            if ga_base != 0 && !this.is_null() {
                disable_input_action_asset(ga_base, this);
            }
            return;
        }
        let orig = ORIG_REFRESH_ENABLE_ACTIONS.load(Ordering::Acquire);
        if orig != 0 {
            let f: FnRefreshEnableActions = core::mem::transmute(orig);
            f(this, mi);
        }
    }
}

/// Install the `Proto.UIManager::ShowCursor` and `Proto.UIManager::RefreshEnableActions` hooks
/// through `fots-loader`'s central `HookApi`.
pub fn install_hook() {
    install_show_cursor_hook();
    install_refresh_enable_actions_hook();
}

fn install_show_cursor_hook() {
    if HOOK_HANDLE.load(Ordering::Acquire) != 0 {
        return;
    }
    let meta = rvas::proto::ui_manager::SHOW_CURSOR;
    let host = unsafe { &*host_api::host_api_ptr() };
    let mut orig: *mut c_void = core::ptr::null_mut();
    let handle = unsafe {
        (host.hooks.create_rva)(
            meta.rva,
            u8::from(meta.icf_shared),
            detour_show_cursor as *mut c_void,
            &mut orig,
        )
    };
    if handle == 0 {
        log::log_error("cursor", "failed to hook Proto.UIManager::ShowCursor");
        return;
    }
    ORIG_SHOW_CURSOR.store(orig as usize, Ordering::Release);
    if unsafe { (host.hooks.enable)(handle) } != 0 {
        HOOK_HANDLE.store(handle, Ordering::Release);
        log::log_info(
            "cursor",
            format!(
                "native F8 cursor toggle ready (ShowCursor RVA 0x{:X})",
                meta.rva
            ),
        );
    } else {
        let _ = unsafe { (host.hooks.remove)(handle) };
        log::log_error(
            "cursor",
            "failed to enable Proto.UIManager::ShowCursor hook",
        );
    }
}

fn install_refresh_enable_actions_hook() {
    if REFRESH_ACTIONS_HOOK_HANDLE.load(Ordering::Acquire) != 0 {
        return;
    }
    let meta = rvas::proto::ui_manager::REFRESH_ENABLE_ACTIONS;
    let host = unsafe { &*host_api::host_api_ptr() };
    let mut orig: *mut c_void = core::ptr::null_mut();
    let handle = unsafe {
        (host.hooks.create_rva)(
            meta.rva,
            u8::from(meta.icf_shared),
            detour_refresh_enable_actions as *mut c_void,
            &mut orig,
        )
    };
    if handle == 0 {
        log::log_error(
            "cursor",
            "failed to hook Proto.UIManager::RefreshEnableActions",
        );
        return;
    }
    ORIG_REFRESH_ENABLE_ACTIONS.store(orig as usize, Ordering::Release);
    if unsafe { (host.hooks.enable)(handle) } != 0 {
        REFRESH_ACTIONS_HOOK_HANDLE.store(handle, Ordering::Release);
        log::log_info(
            "cursor",
            format!(
                "input action gate ready (RefreshEnableActions RVA 0x{:X}, Disable RVA 0x{:X})",
                meta.rva, RVA_INPUT_ACTION_ASSET_DISABLE
            ),
        );
    } else {
        let _ = unsafe { (host.hooks.remove)(handle) };
        log::log_error(
            "cursor",
            "failed to enable Proto.UIManager::RefreshEnableActions hook",
        );
    }
}

/// Update `INPUT_ACTIONS_BLOCKED` atomically and return `true` only on an edge transition.
pub(crate) fn update_input_actions_blocked_flag(blocked: bool) -> bool {
    INPUT_ACTIONS_BLOCKED.swap(blocked, Ordering::AcqRel) != blocked
}

/// Return whether Unity Input System actions are currently blocked for chat or overlay text entry.
pub fn is_input_actions_blocked() -> bool {
    INPUT_ACTIONS_BLOCKED.load(Ordering::Acquire)
}

/// Ordered main-thread operations emitted when cursor/overlay or input-block state changes.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum MainThreadCursorInputStep {
    ApplyCursorState(bool),
    DisableInputActions,
    RestoreInputActions,
}

/// Plan the exact main-thread execution order for a combined overlay/input state transition.
///
/// Critical invariant (Bug #1A): when closing the F9 overlay (`overlay_changed && !cursor_forced`)
/// while input actions are simultaneously unblocking, `ApplyCursorState(false)` MUST run strictly
/// BEFORE `RestoreInputActions` so `Cursor::get_visible()` is already `false` when
/// `UIManager::RefreshEnableActions()` runs `Character::EnableActions(char, !Cursor.visible)`.
pub(crate) fn plan_cursor_and_input_steps(
    overlay_changed: bool,
    input_changed: bool,
    cursor_forced: bool,
    input_blocked: bool,
) -> Vec<MainThreadCursorInputStep> {
    let mut steps = Vec::with_capacity(2);
    if overlay_changed {
        steps.push(MainThreadCursorInputStep::ApplyCursorState(cursor_forced));
    }
    if input_blocked {
        if input_changed || overlay_changed {
            steps.push(MainThreadCursorInputStep::DisableInputActions);
        }
    } else if input_changed || (overlay_changed && !cursor_forced) {
        steps.push(MainThreadCursorInputStep::RestoreInputActions);
    }
    steps
}

/// Atomically update BOTH `OVERLAY_OPEN` and `INPUT_ACTIONS_BLOCKED` and enqueue a single
/// strictly-ordered Unity main-thread sync task (cursor state ALWAYS applied before input restore).
pub fn set_overlay_and_input_state(overlay_open: bool, input_blocked: bool) {
    let overlay_changed = update_overlay_open_flag(overlay_open);
    let input_changed = update_input_actions_blocked_flag(input_blocked);
    if !overlay_changed && !input_changed {
        return;
    }
    fots_modloader_sdk::enqueue_main_thread(move || {
        let forced = is_cursor_forced();
        let blocked = INPUT_ACTIONS_BLOCKED.load(Ordering::Acquire);
        let steps = plan_cursor_and_input_steps(overlay_changed, input_changed, forced, blocked);
        for step in steps {
            match step {
                MainThreadCursorInputStep::ApplyCursorState(is_forced) => {
                    apply_cursor_state_on_main_thread(is_forced);
                    log::log_info(
                        "cursor",
                        format!(
                            "F9 overlay cursor state -> {}",
                            if is_forced {
                                "FREE (camera locked)"
                            } else {
                                "GAME (camera active)"
                            }
                        ),
                    );
                }
                MainThreadCursorInputStep::DisableInputActions => {
                    apply_input_actions_state_on_main_thread(true);
                }
                MainThreadCursorInputStep::RestoreInputActions => {
                    apply_input_actions_state_on_main_thread(false);
                }
            }
        }
        if crate::is_autotest_enabled() {
            refresh_autotest_status_on_main_thread();
        }
    });
}

/// Block or restore all Unity New Input System action maps via `InputActionAsset::Disable` and
/// `Proto.UIManager::RefreshEnableActions`. Enqueues main-thread work only on state transitions.
pub fn set_input_actions_blocked(blocked: bool) {
    if !update_input_actions_blocked_flag(blocked) {
        return;
    }
    fots_modloader_sdk::enqueue_main_thread(move || {
        apply_input_actions_state_on_main_thread(blocked);
    });
}

fn apply_input_actions_state_on_main_thread(blocked: bool) {
    guard_ffi("apply_input_actions_state_on_main_thread", (), || unsafe {
        if Il2CppApi::get().is_none() {
            return;
        }
        let ga_base = host_api::get_game_assembly_base();
        if ga_base == 0 {
            return;
        }
        let ui_mgr = resolve_live_ui_manager();
        if !is_unity_object_alive(ui_mgr) {
            return;
        }
        // Skip stale queued transitions if another edge arrived before this task ran.
        if INPUT_ACTIONS_BLOCKED.load(Ordering::Acquire) != blocked {
            return;
        }
        if blocked {
            disable_input_action_asset(ga_base, ui_mgr);
        } else {
            restore_input_actions(ga_base, ui_mgr);
        }
    });
}

/// Toggle forced cursor unlock + camera action lock (`F8`), reading the game's actual
/// `Cursor.lockState` on the main thread when the F9 overlay is closed so state never drifts.
pub fn toggle_forced_cursor() -> bool {
    fots_modloader_sdk::enqueue_main_thread(|| {
        toggle_based_on_actual_lock_state_on_main_thread();
    });
    !F8_FORCED.load(Ordering::Acquire) || OVERLAY_OPEN.load(Ordering::Acquire)
}

/// Update `OVERLAY_OPEN` atomically and return `true` if the state changed.
fn update_overlay_open_flag(open: bool) -> bool {
    OVERLAY_OPEN.swap(open, Ordering::AcqRel) != open
}

/// Update whether the F9/Insert overlay is open, automatically unlocking the cursor and pausing
/// camera input while open and restoring game cursor/camera state cleanly on close.
pub fn set_overlay_open(open: bool) {
    if !update_overlay_open_flag(open) {
        return;
    }
    fots_modloader_sdk::enqueue_main_thread(|| {
        let forced = is_cursor_forced();
        apply_cursor_state_on_main_thread(forced);
        log::log_info(
            "cursor",
            format!(
                "F9 overlay cursor state -> {}",
                if forced {
                    "FREE (camera locked)"
                } else {
                    "GAME (camera active)"
                }
            ),
        );
    });
}

/// Clear `F8_FORCED` only while the F9 overlay is closed; returns `true` if `F8_FORCED` was cleared.
fn clear_f8_if_overlay_closed() -> bool {
    if OVERLAY_OPEN.load(Ordering::Acquire) {
        return false;
    }
    F8_FORCED.swap(false, Ordering::AcqRel)
}

/// Clear `F8` forced cursor unlock when the user clicks back into the game canvas (only while
/// the F9 overlay is closed, so clicking around with the overlay open never re-locks the cursor).
pub fn release_forced_cursor_on_game_click() {
    if clear_f8_if_overlay_closed() {
        fots_modloader_sdk::enqueue_main_thread(|| {
            apply_cursor_state_on_main_thread(is_cursor_forced());
        });
    }
}

/// Return whether cursor unlock is currently forced by either `F8` or the open `F9` overlay.
pub fn is_cursor_forced() -> bool {
    F8_FORCED.load(Ordering::Acquire) || OVERLAY_OPEN.load(Ordering::Acquire)
}

fn toggle_based_on_actual_lock_state_on_main_thread() {
    guard_ffi(
        "toggle_based_on_actual_lock_state_on_main_thread",
        (),
        || unsafe {
            if OVERLAY_OPEN.load(Ordering::Acquire) {
                let new_f8 = !F8_FORCED.fetch_xor(true, Ordering::AcqRel);
                apply_cursor_state_on_main_thread(is_cursor_forced());
                log::log_info(
                    "cursor",
                    format!(
                        "F8 cursor toggle while overlay open -> F8={} (cursor stays FREE)",
                        if new_f8 { "ON" } else { "OFF" }
                    ),
                );
                return;
            }
            let ga_base = host_api::get_game_assembly_base();
            if ga_base == 0 {
                return;
            }
            let get_lock: FnCursorGetLockState =
                core::mem::transmute((ga_base + RVA_CURSOR_GET_LOCK_STATE) as *const c_void);
            let actual_lock = get_lock(core::ptr::null());
            // If currently locked (!= 0), unlock & force; if currently free (== 0), release & relock.
            let want_forced = actual_lock != 0;
            F8_FORCED.store(want_forced, Ordering::Release);
            let effective_forced = is_cursor_forced();
            apply_cursor_state_on_main_thread(effective_forced);
            log::log_info(
                "cursor",
                format!(
                    "F8 cursor toggle (prev_lock={actual_lock}) -> {}",
                    if effective_forced {
                        "FREE (camera locked)"
                    } else {
                        "GAME (camera active)"
                    }
                ),
            );
        },
    );
}

fn apply_cursor_state_on_main_thread(forced: bool) {
    guard_ffi("apply_cursor_state_on_main_thread", (), || unsafe {
        if Il2CppApi::get().is_none() {
            return;
        }
        let ga_base = host_api::get_game_assembly_base();
        if ga_base == 0 {
            return;
        }
        let ui_mgr = resolve_live_ui_manager();
        if is_unity_object_alive(ui_mgr) {
            if forced {
                let orig = ORIG_SHOW_CURSOR.load(Ordering::Acquire);
                if orig != 0 {
                    let f: FnShowCursor = core::mem::transmute(orig);
                    f(ui_mgr, 1, 1, core::ptr::null());
                    return;
                }
                let show_rva = rvas::proto::ui_manager::SHOW_CURSOR.rva;
                let f: FnShowCursor = core::mem::transmute((ga_base + show_rva) as *const c_void);
                f(ui_mgr, 1, 1, core::ptr::null());
                return;
            } else {
                let refresh_rva = rvas::proto::ui_manager::REFRESH_SHOW_CURSOR.rva;
                let f: FnRefreshShowCursor =
                    core::mem::transmute((ga_base + refresh_rva) as *const c_void);
                f(ui_mgr, 1, core::ptr::null());
                restore_free_cam_actions_if_needed(ga_base, ui_mgr);
                return;
            }
        }

        // Fallback before GameManager/UIManager exist: UnityEngine.Cursor directly.
        let set_vis: FnCursorSetVisible =
            core::mem::transmute((ga_base + RVA_CURSOR_SET_VISIBLE) as *const c_void);
        let set_lock: FnCursorSetLockState =
            core::mem::transmute((ga_base + RVA_CURSOR_SET_LOCK_STATE) as *const c_void);
        if forced {
            set_lock(0 /* CursorLockMode.None */, core::ptr::null());
            set_vis(1, core::ptr::null());
        } else {
            set_vis(0, core::ptr::null());
            set_lock(1 /* CursorLockMode.Locked */, core::ptr::null());
        }
    });
}

#[inline]
unsafe fn is_action_map_enabled(action_map: *mut c_void) -> bool {
    unsafe {
        !action_map.is_null()
            && *(action_map
                .cast::<u8>()
                .add(OFF_INPUT_ACTION_MAP_ENABLED_COUNT) as *const i32)
                > 0
    }
}

/// Read live `UnityEngine.Cursor::get_visible()` and `Proto.PlayerActions` `InputActionMap`
/// enabled status on the Unity main thread and publish to shared flags for `FOTS_AUTOTEST=1`.
pub fn refresh_autotest_status_on_main_thread() {
    guard_ffi("refresh_autotest_status_on_main_thread", (), || unsafe {
        if Il2CppApi::get().is_none() {
            return;
        }
        let ga_base = host_api::get_game_assembly_base();
        if ga_base == 0 {
            return;
        }
        let get_vis: FnCursorGetVisible =
            core::mem::transmute((ga_base + RVA_CURSOR_GET_VISIBLE) as *const c_void);
        let cursor_visible = get_vis(core::ptr::null()) != 0;
        host_api::set_shared_flag_str(FLAG_AUTOTEST_CURSOR_VISIBLE, u8::from(cursor_visible));

        let mut actions_enabled = false;
        let ui_mgr = resolve_live_ui_manager();
        if is_unity_object_alive(ui_mgr) {
            let player = read_ptr(ui_mgr, offsets::proto::ui_manager::instance::PLAYER);
            if is_unity_object_alive(player) {
                let action_mgr = read_ptr(
                    player,
                    offsets::proto::player_manager::instance::ACTION_MANAGER_BACKING,
                );
                if is_unity_object_alive(action_mgr) {
                    let player_actions = read_ptr(
                        action_mgr,
                        offsets::proto::action_manager::instance::ACTIONS,
                    );
                    if !player_actions.is_null() {
                        let character = read_ptr(
                            player,
                            offsets::proto::player_manager::instance::CHARACTER_BACKING,
                        );
                        if is_unity_object_alive(character) {
                            let char_map = read_ptr(
                                player_actions,
                                offsets::proto::player_actions::instance::M_CHARACTER,
                            );
                            let stand_map = read_ptr(
                                player_actions,
                                offsets::proto::player_actions::instance::M_STANDING,
                            );
                            let ragdoll_map = read_ptr(
                                player_actions,
                                offsets::proto::player_actions::instance::M_RAGDOLL,
                            );
                            actions_enabled = is_action_map_enabled(char_map)
                                && (is_action_map_enabled(stand_map)
                                    || is_action_map_enabled(ragdoll_map));
                        } else {
                            let cam_map = read_ptr(
                                player_actions,
                                offsets::proto::player_actions::instance::M_PLAYER_CAMERA,
                            );
                            actions_enabled = is_action_map_enabled(cam_map);
                        }
                    }
                }
            }
        }
        host_api::set_shared_flag_str(FLAG_AUTOTEST_ACTIONS_ENABLED, u8::from(actions_enabled));
    });
}

/// Remove the `ShowCursor` and `RefreshEnableActions` hooks cleanly on shutdown.
pub fn shutdown() {
    F8_FORCED.store(false, Ordering::Release);
    OVERLAY_OPEN.store(false, Ordering::Release);
    INPUT_ACTIONS_BLOCKED.store(false, Ordering::Release);
    let host = unsafe { &*host_api::host_api_ptr() };
    let handle = HOOK_HANDLE.swap(0, Ordering::AcqRel);
    if handle != 0 {
        let _ = unsafe { (host.hooks.remove)(handle) };
    }
    let refresh_handle = REFRESH_ACTIONS_HOOK_HANDLE.swap(0, Ordering::AcqRel);
    if refresh_handle != 0 {
        let _ = unsafe { (host.hooks.remove)(refresh_handle) };
    }
    UI_MANAGER_PTR.store(0, Ordering::Release);
    ORIG_SHOW_CURSOR.store(0, Ordering::Release);
    ORIG_REFRESH_ENABLE_ACTIONS.store(0, Ordering::Release);
    INPUT_ACTION_ASSET_DISABLE_METHOD.store(0, Ordering::Release);
}

#[cfg(test)]
pub(crate) static INPUT_GATE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_open_and_f8_cursor_states_compose_cleanly() {
        let _guard = INPUT_GATE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        F8_FORCED.store(false, Ordering::Release);
        OVERLAY_OPEN.store(false, Ordering::Release);
        assert!(!is_cursor_forced());

        // Opening F9 overlay forces cursor unlock.
        assert!(update_overlay_open_flag(true));
        assert!(!update_overlay_open_flag(true));
        assert!(is_cursor_forced());

        // Clicking game canvas while overlay is open must NOT clear F8_FORCED or unlock state.
        F8_FORCED.store(true, Ordering::Release);
        assert!(!clear_f8_if_overlay_closed());
        assert!(F8_FORCED.load(Ordering::Acquire));
        assert!(is_cursor_forced());

        // Closing overlay keeps cursor forced while F8 is still ON.
        assert!(update_overlay_open_flag(false));
        assert!(is_cursor_forced());

        // Clicking game canvas while overlay is closed clears F8_FORCED.
        assert!(clear_f8_if_overlay_closed());
        assert!(!F8_FORCED.load(Ordering::Acquire));
        assert!(!is_cursor_forced());

        // Opening then closing overlay without F8 returns cleanly to unforced.
        assert!(update_overlay_open_flag(true));
        assert!(is_cursor_forced());
        assert!(update_overlay_open_flag(false));
        assert!(!is_cursor_forced());
    }

    #[test]
    fn input_actions_blocked_transitions_only_on_edges() {
        let _guard = INPUT_GATE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        INPUT_ACTIONS_BLOCKED.store(false, Ordering::Release);
        assert!(!is_input_actions_blocked());

        assert!(update_input_actions_blocked_flag(true));
        assert!(is_input_actions_blocked());
        assert!(!update_input_actions_blocked_flag(true));

        assert!(update_input_actions_blocked_flag(false));
        assert!(!is_input_actions_blocked());
        assert!(!update_input_actions_blocked_flag(false));

        // set_input_actions_blocked must update the atomic flag and remain idempotent.
        set_input_actions_blocked(true);
        assert!(is_input_actions_blocked());
        set_input_actions_blocked(false);
        assert!(!is_input_actions_blocked());
    }

    #[test]
    fn closing_overlay_always_restores_cursor_before_input_actions() {
        // Bug #1A regression: closing F9 while a text box held focus (both overlay_open and
        // input_blocked transitioning true -> false) MUST hide/lock cursor BEFORE restoring actions.
        assert_eq!(
            plan_cursor_and_input_steps(true, true, false, false),
            vec![
                MainThreadCursorInputStep::ApplyCursorState(false),
                MainThreadCursorInputStep::RestoreInputActions,
            ]
        );

        // Closing F9 when no text box was focused still restores cursor first, then actions
        // (covers free-cam CameraController::EnableActions restore).
        assert_eq!(
            plan_cursor_and_input_steps(true, false, false, false),
            vec![
                MainThreadCursorInputStep::ApplyCursorState(false),
                MainThreadCursorInputStep::RestoreInputActions,
            ]
        );

        // Opening F9 with no text box focused only frees cursor.
        assert_eq!(
            plan_cursor_and_input_steps(true, false, true, false),
            vec![MainThreadCursorInputStep::ApplyCursorState(true)]
        );

        // Closing F9 while F8 cursor lock is still ON keeps cursor forced free and does NOT
        // prematurely restore free-cam while cursor is forced.
        assert_eq!(
            plan_cursor_and_input_steps(true, false, true, false),
            vec![MainThreadCursorInputStep::ApplyCursorState(true)]
        );

        // T-chat open/close while overlay stays closed only toggles input actions.
        assert_eq!(
            plan_cursor_and_input_steps(false, true, false, true),
            vec![MainThreadCursorInputStep::DisableInputActions]
        );
        assert_eq!(
            plan_cursor_and_input_steps(false, true, false, false),
            vec![MainThreadCursorInputStep::RestoreInputActions]
        );

        // Combined setter updates both atomic flags cleanly.
        let _guard = INPUT_GATE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        F8_FORCED.store(false, Ordering::Release);
        OVERLAY_OPEN.store(false, Ordering::Release);
        INPUT_ACTIONS_BLOCKED.store(false, Ordering::Release);

        set_overlay_and_input_state(true, true);
        assert!(is_cursor_forced());
        assert!(is_input_actions_blocked());

        set_overlay_and_input_state(false, false);
        assert!(!is_cursor_forced());
        assert!(!is_input_actions_blocked());
    }

    #[test]
    fn input_action_gate_rvas_and_offsets_match_verified_re_layout() {
        assert_eq!(RVA_CURSOR_GET_LOCK_STATE, 0x2B0C200);
        assert_eq!(RVA_CURSOR_GET_VISIBLE, 0x2B0C230);
        assert_eq!(RVA_CURSOR_SET_LOCK_STATE, 0x2B0C260);
        assert_eq!(RVA_CURSOR_SET_VISIBLE, 0x2B0C2A0);

        let refresh = rvas::proto::ui_manager::REFRESH_ENABLE_ACTIONS;
        assert_eq!(refresh.rva, 0x86A240);
        assert!(!refresh.icf_shared);
        assert_eq!(RVA_INPUT_ACTION_ASSET_DISABLE, 0x2551D10);

        let cam_enable = rvas::proto::camera_controller::ENABLE_ACTIONS;
        assert_eq!(cam_enable.rva, 0x76CF10);
        assert!(!cam_enable.icf_shared);

        assert_eq!(offsets::proto::game_manager::instance::LOCAL_PLAYER, 0x370);
        assert_eq!(
            offsets::proto::game_manager::instance::DEFAULT_UI_MANAGER,
            0x400
        );
        assert_eq!(offsets::proto::player_manager::instance::UI, 0x328);
        assert_eq!(offsets::proto::ui_manager::instance::PLAYER, 0x2C8);
        assert_eq!(
            offsets::proto::player_manager::instance::ACTION_MANAGER_BACKING,
            0x308
        );
        assert_eq!(
            offsets::proto::player_manager::instance::CAMERA_CONTROLLER_BACKING,
            0x310
        );
        assert_eq!(
            offsets::proto::player_manager::instance::CHARACTER_BACKING,
            0x318
        );
        assert_eq!(offsets::proto::action_manager::instance::ACTIONS, 0x18);
        assert_eq!(
            offsets::proto::player_actions::instance::ASSET_BACKING,
            0x10
        );
        assert_eq!(
            offsets::proto::player_actions::instance::M_PLAYER_CAMERA,
            0xB0
        );
        assert_eq!(offsets::proto::player_actions::instance::M_CHARACTER, 0x100);
        assert_eq!(offsets::proto::player_actions::instance::M_STANDING, 0x1C8);
        assert_eq!(offsets::proto::player_actions::instance::M_RAGDOLL, 0x2F0);
        assert_eq!(OFF_INPUT_ACTION_MAP_ENABLED_COUNT, 0x48);
    }
}
