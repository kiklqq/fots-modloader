//! Stable `#[repr(C)]` plugin ABI shared between `fots-loader` and `Mods/*.dll` plugins.
//!
//! `fots-loader` owns all process-wide singletons (single `minhook` instance, single
//! `LdrRegisterDllNotification`, single `Il2CppApi` + SHA256 verifier, single `MainThreadQueue`,
//! single DX11 `egui` overlay, single VEH/logger) and exposes them to separate plugin DLLs
//! through [`HostApi`].

#![allow(clippy::missing_safety_doc)]

use core::ffi::{c_char, c_void};

/// ABI contract version checked by `fots-loader` when loading `Mods/*.dll`.
pub const FOTS_ABI_VERSION: u32 = 1;

/// Plugin requests `fots_plugin_early_init` before `UnityMain` executes.
pub const PLUGIN_FLAG_EARLY_INIT: u32 = 1 << 0;
/// Plugin requests `fots_plugin_init` once `GameAssembly.dll` is loaded and SHA256-verified.
pub const PLUGIN_FLAG_RUNTIME_INIT: u32 = 1 << 1;

/// Log severity levels for `HostApi::log`.
pub const LOG_INFO: u32 = 0;
pub const LOG_WARN: u32 = 1;
pub const LOG_ERROR: u32 = 2;

/// Static metadata returned by `fots_plugin_info()`.
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct PluginInfo {
    pub abi_version: u32,
    pub flags: u32,
    /// Lower values initialize first (e.g., `-100` for `fots_portable.dll`, `0` default).
    pub load_order: i32,
    pub name: *const c_char,
    pub version: *const c_char,
}

unsafe impl Sync for PluginInfo {}

/// Single-instance hook API owned by `fots-loader` (`minhook`).
#[repr(C)]
#[derive(Copy, Clone)]
pub struct HookApi {
    /// Create a raw inline hook at `target`. Writes trampoline to `*out_orig`. Returns handle (`0` on error).
    pub create_raw: unsafe extern "C" fn(
        target: *mut c_void,
        detour: *mut c_void,
        out_orig: *mut *mut c_void,
    ) -> u64,
    /// Create a `GameAssembly.dll` RVA hook; rejects `icf_shared != 0`. Returns handle (`0` on error).
    pub create_rva: unsafe extern "C" fn(
        rva: usize,
        icf_shared: u8,
        detour: *mut c_void,
        out_orig: *mut *mut c_void,
    ) -> u64,
    /// Enable a previously created hook handle. Returns `1` on success, `0` on failure.
    pub enable: unsafe extern "C" fn(handle: u64) -> i32,
    /// Disable a hook handle without removing it. Returns `1` on success.
    pub disable: unsafe extern "C" fn(handle: u64) -> i32,
    /// Disable and remove a hook handle. Returns `1` on success.
    pub remove: unsafe extern "C" fn(handle: u64) -> i32,
}

/// Immediate-mode UI widget API backed by `fots-loader`'s single DX11 `egui` overlay.
///
/// Only valid while invoked inside a registered tab's `draw_cb(ui_ctx, ui, user_data)`.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct UiApi {
    pub heading: unsafe extern "C" fn(ui: *mut c_void, text: *const c_char),
    pub label: unsafe extern "C" fn(ui: *mut c_void, text: *const c_char),
    pub colored_label:
        unsafe extern "C" fn(ui: *mut c_void, r: u8, g: u8, b: u8, text: *const c_char),
    pub separator: unsafe extern "C" fn(ui: *mut c_void),
    pub button: unsafe extern "C" fn(ui: *mut c_void, text: *const c_char) -> u8,
    pub checkbox: unsafe extern "C" fn(ui: *mut c_void, text: *const c_char, value: *mut u8) -> u8,
    pub slider_f32: unsafe extern "C" fn(
        ui: *mut c_void,
        label: *const c_char,
        value: *mut f32,
        min: f32,
        max: f32,
    ) -> u8,
    pub slider_i32: unsafe extern "C" fn(
        ui: *mut c_void,
        label: *const c_char,
        value: *mut i32,
        min: i32,
        max: i32,
    ) -> u8,
    pub text_input: unsafe extern "C" fn(
        ui: *mut c_void,
        label: *const c_char,
        buf: *mut u8,
        buf_cap: usize,
        len_out: *mut usize,
    ) -> u8,
    pub sparkline: unsafe extern "C" fn(
        ui: *mut c_void,
        samples: *const f32,
        count: usize,
        max_y: f32,
        height: f32,
    ),
    pub progress_bar:
        unsafe extern "C" fn(ui: *mut c_void, fraction: f32, overlay_text: *const c_char),
    pub horizontal_begin:
        unsafe extern "C" fn(ui: *mut c_void, cb: UiChildFn, user_data: *mut c_void),
    pub collapsing: unsafe extern "C" fn(
        ui: *mut c_void,
        title: *const c_char,
        default_open: u8,
        cb: UiChildFn,
        user_data: *mut c_void,
    ),
    /// Return current DX11 GPU frame time in milliseconds (`0.0` if unavailable).
    pub gpu_frame_ms: unsafe extern "C" fn() -> f32,
    /// Return current Present-to-Present frame time in milliseconds.
    pub present_frame_ms: unsafe extern "C" fn() -> f32,
    /// Flat borderless tab button with fixed width (no hover expansion or bracket shift).
    /// Returns non-zero if clicked.
    pub selectable_tab:
        unsafe extern "C" fn(ui: *mut c_void, text: *const c_char, selected: u8) -> u8,
    /// Dropdown selector (`egui::ComboBox`). `items` is an array of `item_count` NUL-terminated UTF-8 strings.
    /// Updates `*selected_idx` and returns `1` when the selection changed.
    pub combo_box: unsafe extern "C" fn(
        ui: *mut c_void,
        id_and_label: *const c_char,
        items: *const *const c_char,
        item_count: usize,
        selected_idx: *mut usize,
    ) -> u8,
    /// Draw a native DX11 `ID3D11ShaderResourceView*` (e.g. from Unity `Texture::GetNativeTexturePtr()`)
    /// inside the current `egui::Ui` with top-left normalized UV rect `(u0, v0)..(u1, v1)`.
    /// If `srv_ptr` is null (or renderer unavailable in headless tests), draws a clean dark placeholder box.
    pub draw_native_texture: unsafe extern "C" fn(
        ui: *mut c_void,
        srv_ptr: *mut c_void,
        width: f32,
        height: f32,
        u0: f32,
        v0: f32,
        u1: f32,
        v1: f32,
    ),
    /// Lay out `count` equal-width columns (clamped to `1..=8`), invoking `cb` once per column.
    pub columns:
        unsafe extern "C" fn(ui: *mut c_void, count: usize, cb: UiColumnFn, user_data: *mut c_void),
    /// Draw a styled dark bordered card container spanning the column width with centered vertical
    /// layout inside, invoking `cb` for the card contents.
    pub card_begin: unsafe extern "C" fn(ui: *mut c_void, cb: UiChildFn, user_data: *mut c_void),
}

pub type UiChildFn =
    unsafe extern "C" fn(ui: *mut c_void, api: *const UiApi, user_data: *mut c_void);
pub type UiColumnFn = unsafe extern "C" fn(
    ui: *mut c_void,
    api: *const UiApi,
    col_idx: usize,
    user_data: *mut c_void,
);
pub type UiTabDrawFn =
    unsafe extern "C" fn(ui: *mut c_void, api: *const UiApi, user_data: *mut c_void);
pub type PrelaunchUiDrawFn =
    unsafe extern "C" fn(ui: *mut c_void, api: *const UiApi, user_data: *mut c_void) -> u8;
pub type MainThreadTaskFn = unsafe extern "C" fn(user_data: *mut c_void);
pub type ChatSendFn = unsafe extern "C" fn(text_utf8: *const c_char, user_data: *mut c_void);

/// Lifecycle event callbacks a plugin may register via `HostApi::register_callbacks`.
#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct PluginCallbacks {
    pub user_data: *mut c_void,
    /// Invoked synchronously inside `LdrRegisterDllNotification` (under Loader Lock: pure IAT/atomic only!).
    pub on_dll_loaded_sync: Option<
        unsafe extern "C" fn(base_name_utf8: *const c_char, base: usize, user_data: *mut c_void),
    >,
    /// Invoked on a normal worker thread (outside Loader Lock) when `UnityPlayer.dll` loads.
    pub on_unity_player_loaded: Option<unsafe extern "C" fn(base: usize, user_data: *mut c_void)>,
    /// Invoked on a normal worker thread when `GameAssembly.dll` is loaded and SHA256-verified.
    pub on_game_assembly_loaded: Option<unsafe extern "C" fn(base: usize, user_data: *mut c_void)>,
    /// Invoked when `il2cpp_init` completes.
    pub on_il2cpp_init: Option<unsafe extern "C" fn(ret: i32, user_data: *mut c_void)>,
    /// Invoked on Unity main thread on `SceneManager::Internal_ActiveSceneChanged`.
    pub on_active_scene_changed:
        Option<unsafe extern "C" fn(prev_scene: i32, next_scene: i32, user_data: *mut c_void)>,
    /// Invoked on Unity main thread on `SceneManager::Internal_SceneLoaded`.
    pub on_scene_loaded:
        Option<unsafe extern "C" fn(scene_handle: i32, mode: i32, user_data: *mut c_void)>,
    /// Invoked on Unity main thread on `SceneManager::Internal_SceneUnloaded`.
    pub on_scene_unloaded: Option<unsafe extern "C" fn(scene_handle: i32, user_data: *mut c_void)>,
    /// Invoked every frame on Unity main thread inside `Proto.GameManager::Update`.
    pub on_update: Option<
        unsafe extern "C" fn(game_manager: *mut c_void, dt_secs: f32, user_data: *mut c_void),
    >,
    /// Invoked on `Application::Internal_ApplicationQuit`.
    pub on_application_quit: Option<unsafe extern "C" fn(user_data: *mut c_void)>,
    /// Invoked on `il2cpp_shutdown`.
    pub on_il2cpp_shutdown: Option<unsafe extern "C" fn(user_data: *mut c_void)>,
}

/// Host services table passed to every `Mods/*.dll` plugin.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct HostApi {
    pub abi_version: u32,
    pub struct_size: u32,
    pub exe_dir: *const c_char,
    pub mods_dir: *const c_char,
    pub hooks: HookApi,
    pub log: unsafe extern "C" fn(level: u32, tag: *const c_char, msg: *const c_char),
    pub game_assembly_base: unsafe extern "C" fn() -> usize,
    pub unity_player_base: unsafe extern "C" fn() -> usize,
    pub enqueue_main_thread:
        unsafe extern "C" fn(cb: MainThreadTaskFn, user_data: *mut c_void) -> u8,
    pub register_callbacks: unsafe extern "C" fn(callbacks: *const PluginCallbacks) -> u32,
    pub register_ui_tab: unsafe extern "C" fn(
        title: *const c_char,
        draw_cb: UiTabDrawFn,
        user_data: *mut c_void,
    ) -> u32,
    /// Optional shared key-value atomic flags (`"suppress_client_ai"`, etc.) for loose cross-plugin signaling.
    pub set_shared_flag: unsafe extern "C" fn(key: *const c_char, value: u8),
    pub get_shared_flag: unsafe extern "C" fn(key: *const c_char) -> u8,
    /// Show a blocking standalone DX11 `egui` modal window before `UnityMain` runs.
    /// `draw_cb` draws content via `UiApi` and returns non-zero to close the modal.
    /// Returns `1` if closed by `draw_cb`, `0` if closed by `[X]`/`Esc` or on error.
    pub show_prelaunch_ui: unsafe extern "C" fn(
        title: *const c_char,
        width: u32,
        height: u32,
        draw_cb: PrelaunchUiDrawFn,
        user_data: *mut c_void,
    ) -> i32,
    /// Register the active multiplayer chat send callback for the `T` quick-chat HUD.
    pub register_chat_sink: unsafe extern "C" fn(on_send: ChatSendFn, user_data: *mut c_void),
    /// Push a chat line (`sender`, `text`) into the bottom-left quick-chat HUD.
    pub push_chat_line: unsafe extern "C" fn(sender_utf8: *const c_char, text_utf8: *const c_char),
}

/// Required export symbol name for plugin metadata.
pub const EXPORT_PLUGIN_INFO: &[u8] = b"fots_plugin_info\0";
/// Optional export symbol name for pre-Unity early init.
pub const EXPORT_EARLY_INIT: &[u8] = b"fots_plugin_early_init\0";
/// Optional export symbol name for post-`GameAssembly.dll` runtime init.
pub const EXPORT_RUNTIME_INIT: &[u8] = b"fots_plugin_init\0";
/// Optional export symbol name for clean unload/shutdown.
pub const EXPORT_SHUTDOWN: &[u8] = b"fots_plugin_shutdown\0";

pub type FnPluginInfo = unsafe extern "C" fn() -> *const PluginInfo;
pub type FnPluginEarlyInit = unsafe extern "C" fn(host: *const HostApi) -> i32;
pub type FnPluginInit = unsafe extern "C" fn(host: *const HostApi) -> i32;
pub type FnPluginShutdown = unsafe extern "C" fn();

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, offset_of, size_of};

    #[test]
    fn abi_structs_are_non_empty_and_aligned() {
        assert_eq!(FOTS_ABI_VERSION, 1);
        assert!(size_of::<PluginInfo>() >= 24);
        assert!(size_of::<HookApi>() >= 40);
        assert!(size_of::<UiApi>() >= 80);
        assert!(size_of::<HostApi>() >= 64);
        assert_eq!(align_of::<HostApi>(), 8);
        assert!(offset_of!(UiApi, present_frame_ms) < offset_of!(UiApi, selectable_tab));
        assert!(offset_of!(UiApi, selectable_tab) < offset_of!(UiApi, combo_box));
        assert!(offset_of!(UiApi, combo_box) < offset_of!(UiApi, draw_native_texture));
        assert!(offset_of!(UiApi, draw_native_texture) < offset_of!(UiApi, columns));
        assert!(offset_of!(UiApi, columns) < offset_of!(UiApi, card_begin));
        assert_eq!(
            offset_of!(UiApi, card_begin) + size_of::<usize>(),
            size_of::<UiApi>()
        );
        assert!(offset_of!(HostApi, get_shared_flag) < offset_of!(HostApi, show_prelaunch_ui));
        assert!(offset_of!(HostApi, show_prelaunch_ui) < offset_of!(HostApi, register_chat_sink));
        assert!(offset_of!(HostApi, register_chat_sink) < offset_of!(HostApi, push_chat_line));
        assert_eq!(
            offset_of!(HostApi, push_chat_line) + size_of::<usize>(),
            size_of::<HostApi>()
        );
    }
}
