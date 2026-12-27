//! Safe, zero-`unsafe` plugin framework over `fots_modloader_abi` v1.
//!
//! Implement [`Plugin`] and invoke [`export_plugin!`] at the crate root so your mod compiles
//! cleanly with `#![deny(unsafe_code)]`, while the SDK owns ABI validation, `HostLog` binding,
//! `Il2CppApi` initialization, re-entrancy guards, non-blocking `try_lock` UI dispatch, and
//! at-most-once shutdown.

pub(crate) mod runtime;
#[cfg(test)]
mod tests;

use crate::error::SdkError;
use crate::game::MainThread;
use crate::hooks::HookManager;
use crate::host_log::{FnHostLog, HOST_LOG_ERROR, HOST_LOG_INFO, HOST_LOG_WARN};
use crate::safety::guard_ffi;
use crate::ui::{Ui, with_cstr};
use core::ffi::{CStr, c_char, c_void};
use core::ops::Deref;
use fots_modloader_abi::{
    HostApi, PLUGIN_FLAG_EARLY_INIT, PLUGIN_FLAG_RUNTIME_INIT, PluginCallbacks, UiApi,
};
use std::path::{Path, PathBuf};

/// Compile-time metadata describing a `fots-modloader` plugin.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct PluginMeta {
    pub name: &'static str,
    pub version: &'static str,
    pub load_order: i32,
    pub early_init: bool,
    pub runtime_init: bool,
    pub ui_tab: Option<&'static str>,
    pub chat_sink: bool,
}

impl PluginMeta {
    /// Create metadata for a runtime-initialized plugin with default `load_order = 0`.
    #[inline]
    pub const fn new(name: &'static str, version: &'static str) -> Self {
        Self {
            name,
            version,
            load_order: 0,
            early_init: false,
            runtime_init: true,
            ui_tab: None,
            chat_sink: false,
        }
    }

    /// Set initialization priority (lower values initialize earlier; e.g. `-100` for portable).
    #[inline]
    pub const fn load_order(mut self, order: i32) -> Self {
        self.load_order = order;
        self
    }

    /// Automatically register a tab in the `F9` DX11 `egui` overlay backed by [`Plugin::on_ui`].
    #[inline]
    pub const fn with_ui_tab(mut self, title: &'static str) -> Self {
        self.ui_tab = Some(title);
        self
    }

    /// Automatically register [`Plugin::on_chat`] as the `T` quick-chat send sink.
    #[inline]
    pub const fn with_chat_sink(mut self) -> Self {
        self.chat_sink = true;
        self
    }

    /// Request Phase 0 [`Plugin::early_init`] before `UnityMain` executes.
    #[inline]
    pub const fn with_early_init(mut self) -> Self {
        self.early_init = true;
        self
    }

    /// Opt out of Phase 1 runtime initialization (`fots_plugin_init`).
    #[inline]
    pub const fn without_runtime_init(mut self) -> Self {
        self.runtime_init = false;
        self
    }

    /// Compute the `fots_modloader_abi::PluginInfo::flags` bitmask.
    #[inline]
    pub const fn flags(self) -> u32 {
        let mut f = 0u32;
        if self.early_init {
            f |= PLUGIN_FLAG_EARLY_INIT;
        }
        if self.runtime_init {
            f |= PLUGIN_FLAG_RUNTIME_INIT;
        }
        f
    }
}

/// Trait implemented by every safe `fots-modloader` plugin.
pub trait Plugin: Send + 'static {
    /// Static plugin metadata (name, version, load order, UI tab, lifecycle flags).
    const META: PluginMeta;

    /// Phase 1 runtime initialization invoked once `GameAssembly.dll` is loaded and verified.
    ///
    /// Note: runs on the loader bootstrap thread **before `il2cpp_init`** — do not call Unity/IL2CPP
    /// methods here; defer those to [`Plugin::on_il2cpp_ready`] or [`Plugin::on_update`].
    fn init(ctx: &PluginContext) -> Result<Self, Box<dyn std::error::Error>>
    where
        Self: Sized;

    /// Optional Phase 0 initialization invoked before `UnityMain` starts (requires
    /// [`PluginMeta::with_early_init`]).
    fn early_init(_ctx: &EarlyContext) -> Result<(), Box<dyn std::error::Error>> {
        Ok(())
    }

    /// Optional Phase 0 teardown invoked at most once when a plugin uses
    /// [`PluginMeta::with_early_init`] + [`PluginMeta::without_runtime_init`].
    fn early_shutdown() {}

    /// Invoked once `il2cpp_init` completes.
    fn on_il2cpp_ready(&mut self, _game: &MainThread, _ctx: &PluginContext) {}

    /// Invoked every frame on the Unity main thread inside `Proto.GameManager::Update`.
    fn on_update(&mut self, _game: &MainThread, _dt_secs: f32, _ctx: &PluginContext) {}

    /// Invoked on the Unity main thread when a scene finishes loading.
    fn on_scene_loaded(&mut self, _scene_handle: i32, _mode: i32, _game: &MainThread) {}

    /// Invoked on the Unity main thread when a scene unloads.
    fn on_scene_unloaded(&mut self, _scene_handle: i32, _game: &MainThread) {}

    /// Invoked on the Unity main thread when the active scene changes.
    fn on_active_scene_changed(&mut self, _prev: i32, _next: i32, _game: &MainThread) {}

    /// Optional lock-free render-thread `F9` tab entry point invoked **without** acquiring the
    /// main-thread plugin mutex.
    ///
    /// Override this and return `true` when your plugin's UI renders from its own snapshot /
    /// dedicated UI state (preventing any frame-drop flicker when [`Plugin::on_update`] runs heavy
    /// work concurrently on the Unity main thread). Return `false` (default) to delegate to
    /// [`Plugin::on_ui`].
    fn draw_ui_independent(_ui: &mut Ui<'_>, _ctx: &PluginContext) -> bool {
        false
    }

    /// Invoked on the DX11 render thread when the plugin's `F9` overlay tab is visible.
    ///
    /// Never perform Unity/IL2CPP calls here; queue main-thread work via
    /// [`PluginContext::enqueue_main_thread`] or store state for [`Plugin::on_update`].
    fn on_ui(&mut self, _ui: &mut Ui<'_>, _ctx: &PluginContext) {}

    /// Invoked safely on the Unity main thread when the user submits a `T` quick-chat line
    /// (requires [`PluginMeta::with_chat_sink`]).
    fn on_chat(&mut self, _text: &str, _game: &MainThread, _ctx: &PluginContext) {}

    /// Invoked at most once during application quit / plugin teardown.
    fn shutdown(&mut self, _ctx: &PluginContext) {}
}

/// Safe handle to `modloader.dll`'s host services (logging, paths, flags, main-thread queue,
/// pre-launch UI, chat HUD, and shared `HookManager`).
#[derive(Clone)]
pub struct PluginContext {
    host: HostApi,
    tag: &'static str,
    exe_dir: PathBuf,
    mods_dir: PathBuf,
}

// SAFETY: `HostApi` consists strictly of thread-safe function pointers and immutable static C strings
// owned by `modloader.dll` for the lifetime of the process.
unsafe impl Send for PluginContext {}
unsafe impl Sync for PluginContext {}

impl PluginContext {
    /// Construct a [`PluginContext`] from a validated [`HostApi`] table.
    ///
    /// # Safety
    /// `host` must be a valid `HostApi` table provided by `modloader.dll` whose `exe_dir` and
    /// `mods_dir` pointers remain valid for the duration of this call.
    pub(crate) unsafe fn from_host(host: HostApi, tag: &'static str) -> Self {
        let exe_dir = if host.exe_dir.is_null() {
            PathBuf::new()
        } else {
            PathBuf::from(unsafe { CStr::from_ptr(host.exe_dir).to_string_lossy().into_owned() })
        };
        let mods_dir = if host.mods_dir.is_null() {
            PathBuf::new()
        } else {
            PathBuf::from(unsafe { CStr::from_ptr(host.mods_dir).to_string_lossy().into_owned() })
        };
        Self {
            host,
            tag,
            exe_dir,
            mods_dir,
        }
    }

    /// Log an `INFO` message through `modloader.dll` under this plugin's default tag.
    #[inline]
    pub fn info(&self, msg: impl AsRef<str>) {
        self.log_tag(HOST_LOG_INFO, self.tag, msg);
    }

    /// Log a `WARN` message through `modloader.dll` under this plugin's default tag.
    #[inline]
    pub fn warn(&self, msg: impl AsRef<str>) {
        self.log_tag(HOST_LOG_WARN, self.tag, msg);
    }

    /// Log an `ERROR` message through `modloader.dll` under this plugin's default tag.
    #[inline]
    pub fn error(&self, msg: impl AsRef<str>) {
        self.log_tag(HOST_LOG_ERROR, self.tag, msg);
    }

    /// Log a message at `level` (`HOST_LOG_INFO` / `WARN` / `ERROR`) with a custom component `tag`.
    pub fn log_tag(&self, level: u32, tag: &str, msg: impl AsRef<str>) {
        with_cstr(tag, |tag_ptr| {
            with_cstr(msg.as_ref(), |msg_ptr| unsafe {
                (self.host.log)(level, tag_ptr, msg_ptr);
            });
        });
    }

    /// Return the underlying `HostApi::log` callback for manual [`crate::HostLog`] binding.
    #[inline]
    pub fn raw_log_fn(&self) -> FnHostLog {
        self.host.log
    }

    /// Directory containing `Flight of the Swallow.exe`.
    #[inline]
    pub fn exe_dir(&self) -> &Path {
        &self.exe_dir
    }

    /// Directory containing loaded `Mods/*.dll` plugins.
    #[inline]
    pub fn mods_dir(&self) -> &Path {
        &self.mods_dir
    }

    /// Resolve and create `<mods_dir>/data/<subdir>`, returning the directory path.
    pub fn mod_data_dir(&self, subdir: &str) -> Result<PathBuf, SdkError> {
        let dir = self.mods_dir.join("data").join(subdir);
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Read a process-wide shared atomic flag (e.g. `"mp_connected"`, `"suppress_client_ai"`).
    pub fn shared_flag(&self, key: &str) -> u8 {
        with_cstr(key, |ptr| unsafe { (self.host.get_shared_flag)(ptr) })
    }

    /// Write a process-wide shared atomic flag.
    pub fn set_shared_flag(&self, key: &str, value: u8) {
        with_cstr(key, |ptr| unsafe {
            (self.host.set_shared_flag)(ptr, value);
        });
    }

    /// Push a line into the bottom-left quick-chat HUD. Pass `sender = None` for pre-formatted RP lines.
    pub fn push_chat_line(&self, sender: Option<&str>, text: &str) {
        let sender_str = sender.unwrap_or("");
        with_cstr(sender_str, |sender_ptr| {
            with_cstr(text, |text_ptr| unsafe {
                (self.host.push_chat_line)(sender_ptr, text_ptr);
            });
        });
    }

    /// Enqueue a closure to execute on the Unity main thread with a valid [`MainThread`] token.
    ///
    /// Returns `true` if queued successfully.
    pub fn enqueue_main_thread<F>(&self, task: F) -> bool
    where
        F: FnOnce(&MainThread) + Send + 'static,
    {
        unsafe extern "C" fn trampoline<F>(ud: *mut c_void)
        where
            F: FnOnce(&MainThread) + Send + 'static,
        {
            if ud.is_null() {
                return;
            }
            guard_ffi("plugin::enqueue_main_thread", (), || {
                let boxed = unsafe { Box::from_raw(ud as *mut F) };
                let game = MainThread::new_unchecked();
                boxed(&game);
            });
        }

        let ptr = Box::into_raw(Box::new(task)).cast::<c_void>();
        let queued = unsafe { (self.host.enqueue_main_thread)(trampoline::<F>, ptr) != 0 };
        if !queued {
            // Reclaim allocation if the host rejected the task.
            unsafe {
                drop(Box::from_raw(ptr as *mut F));
            }
        }
        queued
    }

    /// Display a blocking standalone DX11 `egui` modal before `UnityMain` runs.
    ///
    /// Return `true` from `draw` to dismiss the modal cleanly. Returns `true` if closed by `draw`,
    /// or `false` if closed via `[X]`/`Esc` or on error.
    pub fn show_prelaunch_ui<F>(&self, title: &str, width: u32, height: u32, mut draw: F) -> bool
    where
        F: FnMut(&mut Ui<'_>) -> bool,
    {
        unsafe extern "C" fn trampoline<F>(
            ui_ptr: *mut c_void,
            api_ptr: *const UiApi,
            ud: *mut c_void,
        ) -> u8
        where
            F: FnMut(&mut Ui<'_>) -> bool,
        {
            if ui_ptr.is_null() || api_ptr.is_null() || ud.is_null() {
                return 0;
            }
            guard_ffi("plugin::show_prelaunch_ui", 0, || unsafe {
                let f = &mut *(ud as *mut F);
                let mut ui = Ui::from_raw(ui_ptr, &*api_ptr);
                u8::from(f(&mut ui))
            })
        }

        with_cstr(title, |title_ptr| unsafe {
            (self.host.show_prelaunch_ui)(
                title_ptr,
                width,
                height,
                trampoline::<F>,
                (&raw mut draw).cast::<c_void>(),
            ) != 0
        })
    }

    /// Access `modloader.dll`'s single-instance [`HookManager`].
    #[inline]
    pub fn hooks(&self) -> HookManager {
        HookManager::from_host(self.host.hooks)
    }

    /// Base address of `GameAssembly.dll` (`0` if not loaded yet).
    #[inline]
    pub fn game_assembly_base(&self) -> usize {
        unsafe { (self.host.game_assembly_base)() }
    }

    /// Base address of `UnityPlayer.dll` (`0` if not loaded yet).
    #[inline]
    pub fn unity_player_base(&self) -> usize {
        unsafe { (self.host.unity_player_base)() }
    }

    /// Escape hatch returning the raw [`HostApi`] table for advanced interop.
    #[inline]
    pub const fn raw_host(&self) -> HostApi {
        self.host
    }
}

/// Context passed to Phase 0 [`Plugin::early_init`] before `UnityMain` runs.
///
/// Dereferences to [`PluginContext`] and additionally allows registering a lock-free
/// `LdrRegisterDllNotification` callback for early IAT patching (e.g. `portable-rs`).
pub struct EarlyContext {
    inner: PluginContext,
}

impl Deref for EarlyContext {
    type Target = PluginContext;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl EarlyContext {
    #[inline]
    pub(crate) fn new(inner: PluginContext) -> Self {
        Self { inner }
    }

    /// Register safe worker-thread notifications invoked when `UnityPlayer.dll` and/or
    /// `GameAssembly.dll` finish loading (outside the Windows Loader Lock).
    pub fn register_module_loaded_callbacks(
        &self,
        on_unity_player: Option<fn(usize)>,
        on_game_assembly: Option<fn(usize)>,
    ) -> u32 {
        struct ModuleCbs {
            on_unity: Option<fn(usize)>,
            on_ga: Option<fn(usize)>,
        }
        unsafe extern "C" fn tramp_unity(base: usize, ud: *mut c_void) {
            if ud.is_null() {
                return;
            }
            guard_ffi("early::on_unity_player_loaded", (), || {
                let cbs = unsafe { &*(ud as *const ModuleCbs) };
                if let Some(f) = cbs.on_unity {
                    f(base);
                }
            });
        }
        unsafe extern "C" fn tramp_ga(base: usize, ud: *mut c_void) {
            if ud.is_null() {
                return;
            }
            guard_ffi("early::on_game_assembly_loaded", (), || {
                let cbs = unsafe { &*(ud as *const ModuleCbs) };
                if let Some(f) = cbs.on_ga {
                    f(base);
                }
            });
        }

        // Process-lifetime callback descriptor (registered once during Phase 0 early_init).
        let ud = Box::into_raw(Box::new(ModuleCbs {
            on_unity: on_unity_player,
            on_ga: on_game_assembly,
        }))
        .cast::<c_void>();
        let callbacks = PluginCallbacks {
            user_data: ud,
            on_unity_player_loaded: on_unity_player.map(|_| tramp_unity as _),
            on_game_assembly_loaded: on_game_assembly.map(|_| tramp_ga as _),
            ..PluginCallbacks::default()
        };
        unsafe { (self.inner.host.register_callbacks)(&callbacks) }
    }

    /// Register a synchronous `LdrRegisterDllNotification` callback invoked **under the Windows
    /// Loader Lock** whenever a DLL loads (must perform only pure atomic/IAT operations; never
    /// acquire a `Mutex` or allocate!).
    ///
    /// # Safety
    /// `cb` must strictly obey Windows Loader Lock rules and `user_data` must outlive the process.
    pub unsafe fn register_sync_dll_hook(
        &self,
        cb: unsafe extern "C" fn(
            base_name_utf8: *const c_char,
            base: usize,
            user_data: *mut c_void,
        ),
        user_data: *mut c_void,
    ) -> u32 {
        let callbacks = PluginCallbacks {
            user_data,
            on_dll_loaded_sync: Some(cb),
            ..PluginCallbacks::default()
        };
        unsafe { (self.inner.host.register_callbacks)(&callbacks) }
    }
}

/// Export a [`Plugin`] implementation as a `Mods/*.dll` binary compatible with `fots-modloader-abi` v1.
///
/// Emits all `#[unsafe(no_mangle)]` C ABI shims inside a private `#[allow(unsafe_code)]` submodule
/// so the plugin crate itself can enforce `#![deny(unsafe_code)]`.
#[macro_export]
macro_rules! export_plugin {
    ($plugin_ty:ty) => {
        mod __fots_plugin_abi {
            #![allow(unsafe_code)]

            use super::*;
            use $crate::__private::{HostApi, Plugin, PluginInfo, PluginRuntime, const_cstr_buf};

            const NAME_BUF: [u8; 64] = const_cstr_buf::<64>(<$plugin_ty as Plugin>::META.name);
            const VERSION_BUF: [u8; 32] =
                const_cstr_buf::<32>(<$plugin_ty as Plugin>::META.version);

            static PLUGIN_INFO: PluginInfo = PluginInfo {
                abi_version: $crate::__private::FOTS_ABI_VERSION,
                flags: <$plugin_ty as Plugin>::META.flags(),
                load_order: <$plugin_ty as Plugin>::META.load_order,
                name: NAME_BUF.as_ptr().cast(),
                version: VERSION_BUF.as_ptr().cast(),
            };

            static RUNTIME: PluginRuntime<$plugin_ty> = PluginRuntime::new();

            #[unsafe(no_mangle)]
            pub extern "C" fn fots_plugin_info() -> *const PluginInfo {
                &PLUGIN_INFO
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn fots_plugin_early_init(host: *const HostApi) -> i32 {
                unsafe { RUNTIME.early_init(host) }
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn fots_plugin_init(host: *const HostApi) -> i32 {
                unsafe { RUNTIME.runtime_init(host) }
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn fots_plugin_shutdown() {
                RUNTIME.shutdown();
            }
        }
    };
}
