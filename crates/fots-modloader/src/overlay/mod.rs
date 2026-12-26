//! Central DX11 `IDXGISwapChain::Present` / `ResizeBuffers` hook, pure-Rust `egui-directx11`
//! overlay renderer, `GWLP_WNDPROC` input router, triple-buffered GPU timer, and `UiApi`.
//!
//! Thread-safety: `Present` executes on Unity's dedicated render thread. This module never calls
//! IL2CPP or Unity runtime APIs and installs its swapchain hooks through `fots-loader`'s central
//! [`fots_modloader_abi::HookApi`].

mod chat;
pub(crate) mod dx11_state;
mod hud;
mod logs_tab;
#[doc(hidden)]
pub mod preview;
mod tabs;
mod tex_blit;
mod theme;
mod ui_api;
pub(crate) mod wndproc;

#[cfg(test)]
mod tests;

pub use chat::{push_chat_line, register_chat_sink};
pub use tabs::ModLoaderSubtab;
pub use theme::{OverlayTheme, apply_theme};
pub use ui_api::UI_API;

pub(crate) use theme::apply_overlay_theme;

use chat::{chat_hud, clear_chat_sink, draw_chat_hud};
use dx11_state::{
    GpuFrameTimer, NativeTextureCache, SavedD3D11State, create_backbuffer_rtv,
    probe_swapchain_vtable,
};
use tabs::{LoaderUiState, draw_overlay_frame};
use ui_api::NativeTextureBridgeGuard;
use wndproc::{current_win32_modifiers, input_queue, install_wndproc_hook, uninstall_wndproc_hook};

use crate::host_api;
use crate::plugins;
use crate::qpc_now_sec;
use core::ffi::{CStr, c_char, c_void};
use core::mem::size_of;
use egui::{Modifiers, Pos2, RawInput, Rect, Vec2};
use fots_modloader_abi::UiTabDrawFn;
use fots_modloader_sdk::log;
use fots_modloader_sdk::safety::guard_ffi;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, RECT, S_OK};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11ClassInstance, ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::Win32::Graphics::Dxgi::IDXGISwapChain;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{HRESULT, Interface};

type FnPresent =
    unsafe extern "system" fn(this: *mut c_void, sync_interval: u32, flags: u32) -> HRESULT;
type FnResizeBuffers = unsafe extern "system" fn(
    this: *mut c_void,
    buffer_count: u32,
    width: u32,
    height: u32,
    new_format: DXGI_FORMAT,
    swap_chain_flags: u32,
) -> HRESULT;

static PRESENT_HOOK_HANDLE: AtomicU64 = AtomicU64::new(0);
static RESIZE_HOOK_HANDLE: AtomicU64 = AtomicU64::new(0);
static ORIG_PRESENT: AtomicUsize = AtomicUsize::new(0);
static ORIG_RESIZE_BUFFERS: AtomicUsize = AtomicUsize::new(0);

pub(super) static OVERLAY_VISIBLE: AtomicBool = AtomicBool::new(false);
pub(super) static OVERLAY_WANTS_POINTER: AtomicBool = AtomicBool::new(false);
pub(super) static OVERLAY_WANTS_KEYBOARD: AtomicBool = AtomicBool::new(false);
pub(super) static OVERLAY_SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
static PENDING_CLEAR_NATIVE_TEXTURES: AtomicBool = AtomicBool::new(false);
static AUTOTEST_SELECT_SPAWNER_TAB: AtomicBool = AtomicBool::new(false);

/// Pure gate deciding whether `Present` / `ResizeBuffers` detours should execute overlay work
/// or act as lock-free passthroughs during process teardown.
#[inline]
pub(crate) fn should_run_overlay_present_work(shutting_down: bool) -> bool {
    !shutting_down
}

pub(crate) const FLAG_AUTOTEST_OVERLAY_CMD: &str = "autotest_overlay_cmd";
pub(crate) const FLAG_AUTOTEST_OVERLAY_VISIBLE: &str = "autotest_overlay_visible";
pub(crate) const FLAG_AUTOTEST_SPAWNER_TAB_ACTIVE: &str = "autotest_spawner_tab_active";
pub(crate) const AUTOTEST_CMD_OPEN_SPAWNER: u8 = 1;
pub(crate) const AUTOTEST_CMD_CLOSE_OVERLAY: u8 = 2;

/// Schedule clearing the DX11 native texture SRV cache on the render thread before the next frame
/// (called on scene transitions so Unity texture address reuse never hits a stale SRV).
pub fn invalidate_native_textures() {
    PENDING_CLEAR_NATIVE_TEXTURES.store(true, Ordering::Release);
}

/// Unified F9/Insert open/close transition shared between Win32 `WndProc` and `FOTS_AUTOTEST=1`.
pub(super) fn set_overlay_visible_from_hotkey(now_visible: bool) {
    OVERLAY_VISIBLE.store(now_visible, Ordering::Release);
    if !now_visible {
        OVERLAY_WANTS_POINTER.store(false, Ordering::Relaxed);
        OVERLAY_WANTS_KEYBOARD.store(false, Ordering::Release);
    }
    wndproc::reset_overlay_char_decoder();
    chat::close_quick_chat_flags_only();
    let want_blocked = should_block_game_keyboard_input();
    crate::cursor::set_overlay_and_input_state(now_visible, want_blocked);
}

/// Poll `HostApi` shared flag `"autotest_overlay_cmd"` (`1` = open F9 + select `"Spawner"` tab,
/// `2` = close F9 via exact hotkey close path) and update `"autotest_overlay_visible"`.
///
/// Only invoked when `FOTS_AUTOTEST=1`.
pub fn poll_autotest_overlay_cmd() {
    let cmd = host_api::get_shared_flag_str(FLAG_AUTOTEST_OVERLAY_CMD);
    if cmd == AUTOTEST_CMD_OPEN_SPAWNER {
        host_api::set_shared_flag_str(FLAG_AUTOTEST_OVERLAY_CMD, 0);
        host_api::set_shared_flag_str(FLAG_AUTOTEST_SPAWNER_TAB_ACTIVE, 0);
        AUTOTEST_SELECT_SPAWNER_TAB.store(true, Ordering::Release);
        set_overlay_visible_from_hotkey(true);
    } else if cmd == AUTOTEST_CMD_CLOSE_OVERLAY {
        host_api::set_shared_flag_str(FLAG_AUTOTEST_OVERLAY_CMD, 0);
        AUTOTEST_SELECT_SPAWNER_TAB.store(false, Ordering::Release);
        host_api::set_shared_flag_str(FLAG_AUTOTEST_SPAWNER_TAB_ACTIVE, 0);
        set_overlay_visible_from_hotkey(false);
    }
    host_api::set_shared_flag_str(
        FLAG_AUTOTEST_OVERLAY_VISIBLE,
        u8::from(is_overlay_visible()),
    );
}

pub(super) fn is_overlay_visible() -> bool {
    OVERLAY_VISIBLE.load(Ordering::Acquire)
}

pub(super) fn overlay_wants_keyboard() -> bool {
    OVERLAY_WANTS_KEYBOARD.load(Ordering::Acquire)
}

pub(super) fn should_block_game_keyboard_input() -> bool {
    chat::is_chat_input_open() || (is_overlay_visible() && overlay_wants_keyboard())
}

pub(super) fn sync_input_actions_blocked() {
    crate::cursor::set_input_actions_blocked(should_block_game_keyboard_input());
}

pub(super) static GPU_FRAME_MS_BITS: AtomicU32 = AtomicU32::new(0);
pub(super) static PRESENT_FRAME_MS_BITS: AtomicU32 = AtomicU32::new(0);

static NEXT_TAB_ID: AtomicU32 = AtomicU32::new(1);
static UI_TABS: OnceLock<Mutex<Vec<UiTabEntry>>> = OnceLock::new();
static OVERLAY_STATE: OnceLock<Mutex<Option<OverlayRuntime>>> = OnceLock::new();

#[derive(Clone)]
pub(super) struct UiTabEntry {
    pub(super) id: u32,
    pub(super) title: String,
    pub(super) draw_cb: UiTabDrawFn,
    pub(super) user_data: usize,
}

fn ui_tabs() -> &'static Mutex<Vec<UiTabEntry>> {
    UI_TABS.get_or_init(|| Mutex::new(Vec::new()))
}

fn overlay_store() -> &'static Mutex<Option<OverlayRuntime>> {
    OVERLAY_STATE.get_or_init(|| Mutex::new(None))
}

/// Register a dynamic plugin tab in the central overlay window. Returns tab ID (`0` on error).
///
/// # Safety
/// `title` must be null or a valid NUL-terminated C string, `draw_cb` must be a valid function
/// pointer, and `user_data` must remain valid for as long as the tab is registered.
pub unsafe fn register_ui_tab(
    title: *const c_char,
    draw_cb: UiTabDrawFn,
    user_data: *mut c_void,
) -> u32 {
    unsafe {
        if title.is_null() {
            return 0;
        }
        let title_str = CStr::from_ptr(title).to_string_lossy().into_owned();
        if title_str.is_empty() {
            return 0;
        }
        let id = NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed);
        let mut tabs = ui_tabs().lock().unwrap_or_else(|e| e.into_inner());
        tabs.push(UiTabEntry {
            id,
            title: title_str.clone(),
            draw_cb,
            user_data: user_data as usize,
        });
        log::log_info("overlay", format!("registered UI tab #{id}: '{title_str}'"));
        id
    }
}

// --- Overlay Runtime Owned by the Render Thread ---

struct OverlayRuntime {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    rtv: Option<ID3D11RenderTargetView>,
    hwnd: HWND,
    egui_ctx: egui::Context,
    renderer: egui_directx11::Renderer,
    native_textures: NativeTextureCache,
    ui_state: LoaderUiState,
    gpu_timer: Option<GpuFrameTimer>,
    start_time_sec: f64,
    last_present_sec: f64,
}

unsafe impl Send for OverlayRuntime {}

impl OverlayRuntime {
    unsafe fn init_from_swapchain(swap_chain: &IDXGISwapChain) -> windows::core::Result<Self> {
        unsafe {
            let device: ID3D11Device = swap_chain.GetDevice()?;
            let context = device.GetImmediateContext()?;
            let desc = swap_chain.GetDesc()?;
            let hwnd = desc.OutputWindow;

            let rtv = create_backbuffer_rtv(&device, swap_chain).ok();
            let renderer = egui_directx11::Renderer::new(&device)?;
            let gpu_timer = GpuFrameTimer::new(&device).ok();
            let egui_ctx = egui::Context::default();
            apply_overlay_theme(&egui_ctx);

            install_wndproc_hook(hwnd);

            log::log_info(
                "overlay",
                format!(
                    "DX11 egui overlay initialized (hwnd=0x{:X}, gpu_timer={})",
                    hwnd.0 as usize,
                    gpu_timer.is_some()
                ),
            );

            let now = qpc_now_sec();
            Ok(Self {
                device,
                context,
                rtv,
                hwnd,
                egui_ctx,
                renderer,
                native_textures: NativeTextureCache::default(),
                ui_state: LoaderUiState::default(),
                gpu_timer,
                start_time_sec: now,
                last_present_sec: now,
            })
        }
    }

    unsafe fn ensure_rtv(
        &mut self,
        swap_chain: &IDXGISwapChain,
    ) -> Option<&ID3D11RenderTargetView> {
        unsafe {
            if self.rtv.is_none() {
                self.rtv = create_backbuffer_rtv(&self.device, swap_chain).ok();
            }
            self.rtv.as_ref()
        }
    }

    fn release_rtv(&mut self) {
        self.rtv = None;
        self.clear_native_textures();
    }

    fn clear_native_textures(&mut self) {
        self.native_textures.clear_all(&mut self.renderer);
    }

    unsafe fn render_frame(&mut self, swap_chain: &IDXGISwapChain) {
        unsafe {
            let now = qpc_now_sec();
            let dt_ms = ((now - self.last_present_sec) * 1000.0).clamp(0.0, 1000.0) as f32;
            self.last_present_sec = now;
            if dt_ms > 0.0 {
                PRESENT_FRAME_MS_BITS.store(dt_ms.to_bits(), Ordering::Relaxed);
            }

            if let Some(timer) = self.gpu_timer.as_mut() {
                timer.on_present(&self.context);
            }

            let raw_gpu_ms = f32::from_bits(GPU_FRAME_MS_BITS.load(Ordering::Relaxed));
            self.ui_state.hud.update(now, dt_ms, raw_gpu_ms);

            if PENDING_CLEAR_NATIVE_TEXTURES.swap(false, Ordering::AcqRel) {
                self.clear_native_textures();
            }

            let autotest = crate::is_autotest_enabled();
            if autotest {
                poll_autotest_overlay_cmd();
            }

            let now_instant = Instant::now();
            let overlay_visible = is_overlay_visible();
            let show_pinned_hud = self.ui_state.pin_fps_hud;
            let chat_open = chat::is_chat_input_open();
            let has_recent_chat = chat_hud()
                .try_lock()
                .map(|hud| hud.has_visible_lines(now_instant))
                .unwrap_or(false);

            if !overlay_visible && !show_pinned_hud && !chat_open && !has_recent_chat {
                OVERLAY_WANTS_POINTER.store(false, Ordering::Relaxed);
                OVERLAY_WANTS_KEYBOARD.store(false, Ordering::Release);
                sync_input_actions_blocked();
                if let Ok(mut q) = input_queue().try_lock() {
                    q.clear();
                }
                return;
            }

            let tabs = if overlay_visible {
                if let Some(fresh) = plugins::try_snapshot_for_ui() {
                    self.ui_state.cached_plugins = fresh;
                }
                match ui_tabs().try_lock() {
                    Ok(g) => g.clone(),
                    Err(_) => Vec::new(),
                }
            } else {
                Vec::new()
            };

            if autotest
                && overlay_visible
                && AUTOTEST_SELECT_SPAWNER_TAB.load(Ordering::Acquire)
                && let Some(spawner_tab) = tabs
                    .iter()
                    .find(|t| t.title.eq_ignore_ascii_case("Spawner"))
            {
                self.ui_state.detached_tabs.remove(&spawner_tab.title);
                self.ui_state.active_tab_id = spawner_tab.id;
                AUTOTEST_SELECT_SPAWNER_TAB.store(false, Ordering::Release);
            }

            let Some(rtv) = self.ensure_rtv(swap_chain).cloned() else {
                return;
            };

            let mut client_rect = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut client_rect);
            let width = (client_rect.right - client_rect.left).max(1) as f32;
            let height = (client_rect.bottom - client_rect.top).max(1) as f32;

            let capture_input = overlay_visible || chat_open;
            let events = if capture_input {
                match input_queue().try_lock() {
                    Ok(mut q) => core::mem::take(&mut *q),
                    Err(_) => Vec::new(),
                }
            } else {
                if let Ok(mut q) = input_queue().try_lock() {
                    q.clear();
                }
                Vec::new()
            };

            let raw_input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                time: Some((now - self.start_time_sec).max(0.0)),
                modifiers: if capture_input {
                    current_win32_modifiers()
                } else {
                    Modifiers::NONE
                },
                events,
                ..RawInput::default()
            };

            let cursor_forced = crate::cursor::is_cursor_forced();
            let ui_state = &mut self.ui_state;
            let full_output = {
                let _tex_bridge = NativeTextureBridgeGuard::enter(
                    &self.device,
                    &self.context,
                    &mut self.renderer,
                    &mut self.native_textures,
                );
                self.egui_ctx.run_ui(raw_input, |ui| {
                    draw_overlay_frame(ui.ctx(), ui_state, &tabs, overlay_visible, cursor_forced);
                    draw_chat_hud(ui.ctx(), now_instant, ui_state.chat_font_size);
                })
            };

            // Re-read OVERLAY_VISIBLE after `run_ui` so closing F9 mid-frame from WndProc can never
            // be overwritten by stale pointer/keyboard capture flags from the frame that just finished.
            let still_visible = is_overlay_visible();
            let wants_kb = if still_visible {
                self.egui_ctx.egui_wants_keyboard_input()
            } else {
                false
            };
            if still_visible {
                OVERLAY_WANTS_POINTER.store(
                    self.egui_ctx.egui_wants_pointer_input()
                        || self.egui_ctx.is_pointer_over_egui(),
                    Ordering::Relaxed,
                );
            } else {
                // Pinned FPS HUD & fading recent chat lines are strictly non-interactive click-through.
                OVERLAY_WANTS_POINTER.store(false, Ordering::Relaxed);
            }
            OVERLAY_WANTS_KEYBOARD.store(wants_kb, Ordering::Release);
            sync_input_actions_blocked();

            let (renderer_output, platform_output, _viewport_output) =
                egui_directx11::split_output(full_output);

            for cmd in &platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = cmd {
                    copy_utf8_to_win32_clipboard(self.hwnd, text);
                }
            }

            let saved = SavedD3D11State::capture(&self.context);
            let empty_ci: &[Option<ID3D11ClassInstance>] = &[];
            self.context.GSSetShader(None, Some(empty_ci));
            self.context.HSSetShader(None, Some(empty_ci));
            self.context.DSSetShader(None, Some(empty_ci));
            self.context.OMSetDepthStencilState(None, 0);

            let _ = self
                .renderer
                .render(&self.context, &rtv, &self.egui_ctx, renderer_output);

            if autotest {
                let spawner_active = still_visible
                    && tabs.iter().any(|t| {
                        t.title.eq_ignore_ascii_case("Spawner")
                            && (self.ui_state.active_tab_id == t.id
                                || self.ui_state.detached_tabs.contains(&t.title))
                    });
                host_api::set_shared_flag_str(
                    FLAG_AUTOTEST_OVERLAY_VISIBLE,
                    u8::from(still_visible),
                );
                host_api::set_shared_flag_str(
                    FLAG_AUTOTEST_SPAWNER_TAB_ACTIVE,
                    u8::from(spawner_active),
                );
            }

            self.native_textures
                .flush_pending_unregisters(&mut self.renderer);

            saved.restore(&self.context);
        }
    }
}

impl Drop for OverlayRuntime {
    fn drop(&mut self) {
        self.clear_native_textures();
    }
}

unsafe fn copy_utf8_to_win32_clipboard(hwnd: HWND, text: &str) {
    unsafe {
        const CF_UNICODETEXT: u32 = 13;
        const GMEM_MOVEABLE: u32 = 0x0002;

        #[link(name = "user32")]
        unsafe extern "system" {
            fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
            fn EmptyClipboard() -> i32;
            fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
            fn CloseClipboard() -> i32;
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
            fn GlobalLock(mem: *mut c_void) -> *mut c_void;
            fn GlobalUnlock(mem: *mut c_void) -> i32;
            fn GlobalFree(mem: *mut c_void) -> *mut c_void;
        }

        if OpenClipboard(hwnd.0) == 0 {
            return;
        }
        let _ = EmptyClipboard();
        let wide = crate::wide_nul(text);
        let bytes = wide.len() * size_of::<u16>();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !hmem.is_null() {
            let dst = GlobalLock(hmem) as *mut u16;
            if !dst.is_null() {
                core::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                GlobalUnlock(hmem);
                if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                    GlobalFree(hmem);
                }
            } else {
                GlobalFree(hmem);
            }
        }
        let _ = CloseClipboard();
    }
}

pub(super) unsafe fn read_utf8_from_win32_clipboard(hwnd: HWND) -> Option<String> {
    unsafe {
        const CF_UNICODETEXT: u32 = 13;
        const MAX_CLIPBOARD_UTF16_UNITS: usize = 16 * 1024;

        #[link(name = "user32")]
        unsafe extern "system" {
            fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
            fn GetClipboardData(format: u32) -> *mut c_void;
            fn CloseClipboard() -> i32;
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GlobalLock(mem: *mut c_void) -> *mut c_void;
            fn GlobalUnlock(mem: *mut c_void) -> i32;
        }

        if OpenClipboard(hwnd.0) == 0 {
            return None;
        }
        let mut out = None;
        let hmem = GetClipboardData(CF_UNICODETEXT);
        if !hmem.is_null() {
            let src = GlobalLock(hmem) as *const u16;
            if !src.is_null() {
                let mut len = 0usize;
                while len < MAX_CLIPBOARD_UTF16_UNITS && *src.add(len) != 0 {
                    len += 1;
                }
                let slice = core::slice::from_raw_parts(src, len);
                out = Some(String::from_utf16_lossy(slice));
                GlobalUnlock(hmem);
            }
        }
        let _ = CloseClipboard();
        out
    }
}

// --- SwapChain Detours ---

unsafe extern "system" fn detour_present(
    this: *mut c_void,
    sync_interval: u32,
    flags: u32,
) -> HRESULT {
    unsafe {
        if should_run_overlay_present_work(OVERLAY_SHUTTING_DOWN.load(Ordering::Acquire)) {
            guard_ffi("dx11_present", (), || {
                if !this.is_null()
                    && let Some(swap_chain) = IDXGISwapChain::from_raw_borrowed(&this)
                {
                    let mut guard = overlay_store().lock().unwrap_or_else(|e| e.into_inner());
                    if !should_run_overlay_present_work(
                        OVERLAY_SHUTTING_DOWN.load(Ordering::Acquire),
                    ) {
                        return;
                    }
                    if guard.is_none()
                        && let Ok(rt) = OverlayRuntime::init_from_swapchain(swap_chain)
                    {
                        *guard = Some(rt);
                    }
                    if let Some(rt) = guard.as_mut() {
                        rt.render_frame(swap_chain);
                    }
                }
            });
        }

        let orig_addr = ORIG_PRESENT.load(Ordering::Acquire);
        if orig_addr != 0 {
            let orig: FnPresent = core::mem::transmute(orig_addr);
            orig(this, sync_interval, flags)
        } else {
            S_OK
        }
    }
}

unsafe extern "system" fn detour_resize_buffers(
    this: *mut c_void,
    buffer_count: u32,
    width: u32,
    height: u32,
    new_format: DXGI_FORMAT,
    swap_chain_flags: u32,
) -> HRESULT {
    unsafe {
        if should_run_overlay_present_work(OVERLAY_SHUTTING_DOWN.load(Ordering::Acquire)) {
            guard_ffi("dx11_resize_buffers", (), || {
                if let Ok(mut guard) = overlay_store().lock()
                    && let Some(rt) = guard.as_mut()
                {
                    rt.release_rtv();
                }
            });
        }

        let orig_addr = ORIG_RESIZE_BUFFERS.load(Ordering::Acquire);
        if orig_addr != 0 {
            let orig: FnResizeBuffers = core::mem::transmute(orig_addr);
            orig(
                this,
                buffer_count,
                width,
                height,
                new_format,
                swap_chain_flags,
            )
        } else {
            S_OK
        }
    }
}

/// Resolve `IDXGISwapChain::Present` & `ResizeBuffers` and install detours via `HookApi`.
pub fn install() -> Result<(), String> {
    if PRESENT_HOOK_HANDLE.load(Ordering::Acquire) != 0
        && RESIZE_HOOK_HANDLE.load(Ordering::Acquire) != 0
    {
        return Ok(());
    }
    OVERLAY_SHUTTING_DOWN.store(false, Ordering::Release);

    let (present_addr, resize_addr) = unsafe { probe_swapchain_vtable()? };
    let hooks = host_api::hook_api();

    let mut orig_present: *mut c_void = core::ptr::null_mut();
    let p_handle = unsafe {
        (hooks.create_raw)(
            present_addr,
            detour_present as *mut c_void,
            &mut orig_present,
        )
    };
    if p_handle == 0 {
        return Err("HookApi::create_raw failed for IDXGISwapChain::Present".to_string());
    }
    ORIG_PRESENT.store(orig_present as usize, Ordering::Release);
    if unsafe { (hooks.enable)(p_handle) } == 0 {
        unsafe { (hooks.remove)(p_handle) };
        return Err("HookApi::enable failed for IDXGISwapChain::Present".to_string());
    }
    PRESENT_HOOK_HANDLE.store(p_handle, Ordering::Release);

    let mut orig_resize: *mut c_void = core::ptr::null_mut();
    let r_handle = unsafe {
        (hooks.create_raw)(
            resize_addr,
            detour_resize_buffers as *mut c_void,
            &mut orig_resize,
        )
    };
    if r_handle == 0 {
        unsafe { (hooks.remove)(p_handle) };
        PRESENT_HOOK_HANDLE.store(0, Ordering::Release);
        return Err("HookApi::create_raw failed for IDXGISwapChain::ResizeBuffers".to_string());
    }
    ORIG_RESIZE_BUFFERS.store(orig_resize as usize, Ordering::Release);
    if unsafe { (hooks.enable)(r_handle) } == 0 {
        unsafe {
            (hooks.remove)(r_handle);
            (hooks.remove)(p_handle);
        }
        PRESENT_HOOK_HANDLE.store(0, Ordering::Release);
        return Err("HookApi::enable failed for IDXGISwapChain::ResizeBuffers".to_string());
    }
    RESIZE_HOOK_HANDLE.store(r_handle, Ordering::Release);

    log::log_info(
        "overlay",
        format!(
            "hooked IDXGISwapChain::Present (0x{:X}, h={p_handle}) and ResizeBuffers (0x{:X}, h={r_handle})",
            present_addr as usize, resize_addr as usize
        ),
    );
    Ok(())
}

/// Stop overlay rendering, restore `GWLP_WNDPROC`, and release DX11 resources safely.
///
/// SwapChain detours intentionally transition to lock-free passthrough mode (`OVERLAY_SHUTTING_DOWN`)
/// rather than freeing their MinHook trampolines while Unity's render thread may still be mid-call
/// inside `detour_present` / `detour_resize_buffers` during `Application::Quit`.
pub fn shutdown() {
    OVERLAY_SHUTTING_DOWN.store(true, Ordering::Release);
    OVERLAY_VISIBLE.store(false, Ordering::Release);
    OVERLAY_WANTS_POINTER.store(false, Ordering::Relaxed);
    OVERLAY_WANTS_KEYBOARD.store(false, Ordering::Release);
    clear_chat_sink();

    unsafe {
        uninstall_wndproc_hook();
    }

    if let Some(rt_store) = OVERLAY_STATE.get() {
        let mut guard = rt_store.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }
}
