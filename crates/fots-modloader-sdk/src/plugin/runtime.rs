//! Internal runtime harness backing [`crate::export_plugin!`].

use crate::game::MainThread;
use crate::host_log::{attach_global_host_log, detach_global_host_log};
use crate::plugin::{EarlyContext, Plugin, PluginContext};
use crate::safety::guard_ffi;
use crate::ui::{Ui, with_cstr};
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_void};
use core::mem::size_of;
use fots_modloader_abi::{FOTS_ABI_VERSION, HostApi, PluginCallbacks, UiApi};
use fots_modloader_il2cpp::Il2CppApi;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

thread_local! {
    /// Per-thread re-entrancy guard preventing self-deadlock when a Unity call made inside
    /// `on_update` synchronously triggers `on_scene_*` or `on_application_quit`.
    static IN_MAIN_THREAD_CALLBACK: Cell<bool> = const { Cell::new(false) };
}

struct MainThreadReentrancyGuard;

impl MainThreadReentrancyGuard {
    #[inline]
    fn try_enter() -> Option<Self> {
        IN_MAIN_THREAD_CALLBACK.with(|flag| {
            if flag.get() {
                None
            } else {
                flag.set(true);
                Some(Self)
            }
        })
    }
}

impl Drop for MainThreadReentrancyGuard {
    #[inline]
    fn drop(&mut self) {
        IN_MAIN_THREAD_CALLBACK.with(|flag| flag.set(false));
    }
}

/// Copy a UTF-8 `&str` into a NUL-terminated fixed byte array at compile time.
pub const fn const_cstr_buf<const N: usize>(s: &str) -> [u8; N] {
    let bytes = s.as_bytes();
    assert!(
        bytes.len() < N,
        "PluginMeta string exceeds fixed CStr buffer"
    );
    let mut out = [0u8; N];
    let mut i = 0;
    while i < bytes.len() {
        out[i] = if bytes[i] == 0 { b' ' } else { bytes[i] };
        i += 1;
    }
    out
}

struct ActivePlugin<P: Plugin> {
    plugin: P,
    ctx: PluginContext,
}

/// Process-lifetime runtime harness instantiated inside `export_plugin!(MyMod)`.
pub struct PluginRuntime<P: Plugin> {
    state: OnceLock<Mutex<ActivePlugin<P>>>,
    ctx: OnceLock<PluginContext>,
    shutdown_done: AtomicBool,
}

// SAFETY: `Plugin: Send + 'static` is protected by `Mutex`, `PluginContext: Send + Sync`.
unsafe impl<P: Plugin> Sync for PluginRuntime<P> {}

impl<P: Plugin> Default for PluginRuntime<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Plugin> PluginRuntime<P> {
    #[inline]
    pub const fn new() -> Self {
        Self {
            state: OnceLock::new(),
            ctx: OnceLock::new(),
            shutdown_done: AtomicBool::new(false),
        }
    }

    unsafe fn validate_host(host: *const HostApi) -> Option<HostApi> {
        if host.is_null() {
            return None;
        }
        let table = unsafe { *host };
        if table.abi_version != FOTS_ABI_VERSION {
            return None;
        }
        if (table.struct_size as usize) < size_of::<HostApi>() {
            return None;
        }
        Some(table)
    }

    /// Execute Phase 0 `early_init`. Returns `0` on success, `-1` on error.
    ///
    /// # Safety
    /// `host` must be null or point to a valid [`HostApi`] table.
    pub unsafe fn early_init(&self, host: *const HostApi) -> i32 {
        guard_ffi("plugin::early_init", -1, || {
            let Some(table) = (unsafe { Self::validate_host(host) }) else {
                return -1;
            };
            attach_global_host_log(P::META.name, table.log);
            if !P::META.early_init {
                return 0;
            }
            let ctx = unsafe { PluginContext::from_host(table, P::META.name) };
            crate::mod_dir::set_host_mods_dir(ctx.mods_dir());
            let early = EarlyContext::new(ctx.clone());
            match P::early_init(&early) {
                Ok(()) => 0,
                Err(err) => {
                    ctx.error(format!("early_init failed: {err}"));
                    -1
                }
            }
        })
    }

    /// Execute Phase 1 `runtime_init`. Returns `0` on success, `-1` on error.
    ///
    /// # Safety
    /// `host` must be null or point to a valid [`HostApi`] table that outlives the plugin.
    pub unsafe fn runtime_init(&'static self, host: *const HostApi) -> i32 {
        guard_ffi("plugin::runtime_init", -1, || {
            let Some(table) = (unsafe { Self::validate_host(host) }) else {
                return -1;
            };
            attach_global_host_log(P::META.name, table.log);
            let ctx = unsafe { PluginContext::from_host(table, P::META.name) };
            crate::mod_dir::set_host_mods_dir(ctx.mods_dir());

            if !P::META.runtime_init {
                return 0;
            }

            let ga_base = ctx.game_assembly_base();
            if ga_base != 0
                && let Err(err) = unsafe { Il2CppApi::init_global(ga_base as *mut c_void) }
            {
                ctx.error(format!("failed to initialize Il2CppApi: {err}"));
                return -1;
            }

            let plugin = match P::init(&ctx) {
                Ok(p) => p,
                Err(err) => {
                    ctx.error(format!("init failed: {err}"));
                    return -1;
                }
            };

            let _ = self.ctx.set(ctx.clone());
            let _ = self.state.set(Mutex::new(ActivePlugin {
                plugin,
                ctx: ctx.clone(),
            }));

            let self_ptr = (self as *const Self as *mut Self).cast::<c_void>();
            let callbacks = PluginCallbacks {
                user_data: self_ptr,
                on_il2cpp_init: Some(Self::cb_il2cpp_init),
                on_active_scene_changed: Some(Self::cb_active_scene_changed),
                on_scene_loaded: Some(Self::cb_scene_loaded),
                on_scene_unloaded: Some(Self::cb_scene_unloaded),
                on_update: Some(Self::cb_update),
                on_application_quit: Some(Self::cb_application_quit),
                on_il2cpp_shutdown: Some(Self::cb_il2cpp_shutdown),
                ..PluginCallbacks::default()
            };
            unsafe {
                (table.register_callbacks)(&callbacks);
            }

            if let Some(tab_title) = P::META.ui_tab {
                with_cstr(tab_title, |ptr| unsafe {
                    (table.register_ui_tab)(ptr, Self::cb_draw_ui, self_ptr);
                });
            }

            if P::META.chat_sink {
                unsafe {
                    (table.register_chat_sink)(Self::cb_chat_send, self_ptr);
                }
            }

            0
        })
    }

    /// Execute at-most-once plugin teardown.
    pub fn shutdown(&self) {
        if self
            .shutdown_done
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        guard_ffi("plugin::shutdown", (), || {
            if let Some(lock) = self.state.get() {
                if let Ok(mut guard) = lock.try_lock() {
                    let ActivePlugin { plugin, ctx } = &mut *guard;
                    plugin.shutdown(ctx);
                } else if IN_MAIN_THREAD_CALLBACK.with(Cell::get) {
                    // Already inside a main-thread callback on this thread; avoid self-deadlock.
                } else {
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    let ActivePlugin { plugin, ctx } = &mut *guard;
                    plugin.shutdown(ctx);
                }
            } else if P::META.early_init && !P::META.runtime_init {
                P::early_shutdown();
            }
            detach_global_host_log();
        });
    }

    fn with_main_thread_plugin(
        &self,
        label: &str,
        f: impl FnOnce(&mut P, &MainThread, &PluginContext),
    ) {
        if self.shutdown_done.load(Ordering::Acquire) {
            return;
        }
        let Some(_reentry) = MainThreadReentrancyGuard::try_enter() else {
            return;
        };
        let Some(lock) = self.state.get() else {
            return;
        };
        guard_ffi(label, (), || {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            let ActivePlugin { plugin, ctx } = &mut *guard;
            let game = MainThread::new_unchecked();
            f(plugin, &game, ctx);
        });
    }

    unsafe extern "C" fn cb_il2cpp_init(_ret: i32, ud: *mut c_void) {
        if ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        rt.with_main_thread_plugin("plugin::on_il2cpp_ready", |p, game, ctx| {
            p.on_il2cpp_ready(game, ctx);
        });
    }

    unsafe extern "C" fn cb_update(_gm: *mut c_void, dt_secs: f32, ud: *mut c_void) {
        if ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        rt.with_main_thread_plugin("plugin::on_update", |p, game, ctx| {
            p.on_update(game, dt_secs, ctx);
        });
    }

    unsafe extern "C" fn cb_scene_loaded(scene_handle: i32, mode: i32, ud: *mut c_void) {
        if ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        rt.with_main_thread_plugin("plugin::on_scene_loaded", |p, game, _| {
            p.on_scene_loaded(scene_handle, mode, game);
        });
    }

    unsafe extern "C" fn cb_scene_unloaded(scene_handle: i32, ud: *mut c_void) {
        if ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        rt.with_main_thread_plugin("plugin::on_scene_unloaded", |p, game, _| {
            p.on_scene_unloaded(scene_handle, game);
        });
    }

    unsafe extern "C" fn cb_active_scene_changed(prev: i32, next: i32, ud: *mut c_void) {
        if ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        rt.with_main_thread_plugin("plugin::on_active_scene_changed", |p, game, _| {
            p.on_active_scene_changed(prev, next, game);
        });
    }

    unsafe extern "C" fn cb_application_quit(ud: *mut c_void) {
        if ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        rt.shutdown();
    }

    unsafe extern "C" fn cb_il2cpp_shutdown(ud: *mut c_void) {
        if ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        rt.shutdown();
    }

    unsafe extern "C" fn cb_draw_ui(ui_ptr: *mut c_void, api_ptr: *const UiApi, ud: *mut c_void) {
        if ui_ptr.is_null() || api_ptr.is_null() || ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        if rt.shutdown_done.load(Ordering::Acquire) {
            return;
        }
        // Fast path: allow plugins with decoupled UI snapshots to draw on the DX11 render thread
        // without contending on the Unity main-thread plugin mutex at all (zero frame drops).
        if let Some(ctx) = rt.ctx.get() {
            let handled = guard_ffi("plugin::draw_ui_independent", false, || unsafe {
                let mut ui = Ui::from_raw(ui_ptr, &*api_ptr);
                P::draw_ui_independent(&mut ui, ctx)
            });
            if handled {
                return;
            }
        }
        let Some(lock) = rt.state.get() else {
            return;
        };
        // Bounded try-lock (~6 ms): avoids flickering/dropped UI frames during short `on_update`
        // ticks while still guaranteeing DX11 `Present` never deadlocks if the main thread blocks.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(6);
        let mut spins: u32 = 0;
        let mut guard = loop {
            match lock.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if std::time::Instant::now() >= deadline {
                        return;
                    }
                    if spins < 32 {
                        core::hint::spin_loop();
                    } else {
                        std::thread::yield_now();
                    }
                    spins = spins.saturating_add(1);
                }
            }
        };
        guard_ffi("plugin::on_ui", (), || unsafe {
            let ActivePlugin { plugin, ctx } = &mut *guard;
            let mut ui = Ui::from_raw(ui_ptr, &*api_ptr);
            plugin.on_ui(&mut ui, ctx);
        });
    }

    unsafe extern "C" fn cb_chat_send(text_utf8: *const c_char, ud: *mut c_void) {
        if text_utf8.is_null() || ud.is_null() {
            return;
        }
        let rt = unsafe { &*(ud as *const Self) };
        if rt.shutdown_done.load(Ordering::Acquire) {
            return;
        }
        let Some(ctx) = rt.ctx.get() else {
            return;
        };
        let owned = unsafe { CStr::from_ptr(text_utf8).to_string_lossy().into_owned() };
        let rt_addr = ud as usize;
        ctx.enqueue_main_thread(move |game| {
            let rt = unsafe { &*(rt_addr as *const Self) };
            if rt.shutdown_done.load(Ordering::Acquire) {
                return;
            }
            let Some(_reentry) = MainThreadReentrancyGuard::try_enter() else {
                return;
            };
            let Some(lock) = rt.state.get() else {
                return;
            };
            guard_ffi("plugin::on_chat", (), || {
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                let ActivePlugin { plugin, ctx } = &mut *guard;
                plugin.on_chat(&owned, game, ctx);
            });
        });
    }
}
