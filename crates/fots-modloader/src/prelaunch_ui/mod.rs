//! Standalone pre-Unity Win32 + DX11 + `egui` modal window host for early plugins.
//!
//! Exposed via [`fots_modloader_abi::HostApi::show_prelaunch_ui`] so any early plugin can render
//! a modal dialog in the loader's unified dark `egui` theme using [`fots_modloader_abi::UiApi`].
//! All DX11 COM objects, `HWND`, and window class registrations are strictly destroyed
//! before returning so Unity's subsequent DX11 initialization has zero conflicts.

#[cfg(test)]
mod tests;

use crate::overlay::dx11_state::create_dx11_device_and_swapchain;
use crate::overlay::wndproc::{
    Utf16CharDecoder, current_win32_modifiers, translate_pointer_msg, translate_vk,
};
use crate::overlay::{self, UI_API};
use crate::{qpc_now_sec, wide_nul};
use core::ffi::{CStr, c_char, c_void};
use core::mem::size_of;
use egui::{Color32, Event, Key, Pos2, RawInput, Rect, Vec2};
use fots_modloader_abi::{PrelaunchUiDrawFn, UiApi};
use fots_modloader_sdk::log;
use fots_modloader_sdk::safety::guard_ffi;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, IDXGISwapChain};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW,
    DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect, GetSystemMetrics,
    GetWindowLongPtrW, HTCLIENT, IDC_ARROW, LoadCursorW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNORMAL, SetCursor, SetForegroundWindow,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, UnregisterClassW, WINDOW_EX_STYLE, WM_CHAR,
    WM_CLOSE, WM_KEYDOWN, WM_KEYUP, WM_NCCREATE, WM_SETCURSOR, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WNDCLASSEXW, WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU,
};
use windows::core::PCWSTR;

const DEFAULT_WIDTH: u32 = 580;
const DEFAULT_HEIGHT: u32 = 420;
const MIN_WIDTH: u32 = 240;
const MIN_HEIGHT: u32 = 160;
const MAX_WIDTH: u32 = 3840;
const MAX_HEIGHT: u32 = 2160;
const DEFAULT_TITLE: &str = "Flight of the Swallow";

/// Matches `overlay::apply_overlay_theme` dark panel fill (`rgb(16, 19, 25)`).
const PANEL_BG_RGB: [u8; 3] = [16, 19, 25];

static WINDOW_CLASS_SEQ: AtomicU64 = AtomicU64::new(1);

/// Result of running a single pre-launch modal frame.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum FrameOutcome {
    /// Keep the modal open for another frame.
    Continue,
    /// `draw_cb` returned non-zero to close the modal (`show_prelaunch_ui` returns `1`).
    ClosedByCallback,
    /// User pressed `Esc` or `draw_cb` panicked (`show_prelaunch_ui` returns `0`).
    Dismissed,
}

impl FrameOutcome {
    /// Convert a terminal frame outcome into the `HostApi::show_prelaunch_ui` return code.
    pub(crate) fn to_exit_code(self) -> i32 {
        match self {
            FrameOutcome::ClosedByCallback => 1,
            FrameOutcome::Continue | FrameOutcome::Dismissed => 0,
        }
    }
}

struct ModalWindowState {
    events: Vec<Event>,
    char_decoder: Utf16CharDecoder,
    dismissed: bool,
}

impl ModalWindowState {
    fn new() -> Self {
        Self {
            events: Vec::with_capacity(64),
            char_decoder: Utf16CharDecoder::new(),
            dismissed: false,
        }
    }
}

fn sanitize_dimension(value: u32, default: u32, min: u32, max: u32) -> i32 {
    let raw = if value == 0 { default } else { value };
    raw.clamp(min, max) as i32
}

unsafe extern "system" fn prelaunch_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = lparam.0 as *const CREATESTRUCTW;
            if !cs.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }

        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ModalWindowState;
        if !state_ptr.is_null() {
            let state = &mut *state_ptr;
            let modifiers = current_win32_modifiers();

            if let Some(mouse_ev) = translate_pointer_msg(msg, wparam, lparam, modifiers) {
                state.events.push(mouse_ev);
                return LRESULT(0);
            }

            match msg {
                WM_CLOSE => {
                    state.dismissed = true;
                    return LRESULT(0);
                }
                WM_SETCURSOR => {
                    if (lparam.0 as u32 & 0xFFFF) == HTCLIENT
                        && let Ok(arrow) = LoadCursorW(None, IDC_ARROW)
                    {
                        SetCursor(Some(arrow));
                        return LRESULT(1);
                    }
                }
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    let vk = (wparam.0 & 0xFFFF) as u16;
                    let repeat = (lparam.0 & (1isize << 30)) != 0;
                    if vk == VK_ESCAPE.0 && !repeat {
                        state.dismissed = true;
                        return LRESULT(0);
                    }
                    if let Some(key) = translate_vk(vk) {
                        state.events.push(Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat,
                            modifiers,
                        });
                    }
                    return LRESULT(0);
                }
                WM_KEYUP | WM_SYSKEYUP => {
                    let vk = (wparam.0 & 0xFFFF) as u16;
                    if let Some(key) = translate_vk(vk) {
                        state.events.push(Event::Key {
                            key,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers,
                        });
                    }
                    return LRESULT(0);
                }
                WM_CHAR => {
                    if let Some(ch) = state.char_decoder.decode_unit((wparam.0 & 0xFFFF) as u16) {
                        state.events.push(Event::Text(ch.to_string()));
                    }
                    return LRESULT(0);
                }
                _ => {}
            }
        }

        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

unsafe fn create_dx11_for_window(
    hwnd: HWND,
    width: u32,
    height: u32,
) -> Result<
    (
        IDXGISwapChain,
        ID3D11Device,
        ID3D11DeviceContext,
        ID3D11RenderTargetView,
    ),
    String,
> {
    unsafe {
        let (swap_chain, device, context) = create_dx11_device_and_swapchain(hwnd, width, height)?;

        let back_buffer: ID3D11Texture2D = swap_chain
            .GetBuffer(0)
            .map_err(|e| format!("GetBuffer(0) failed: {e}"))?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        device
            .CreateRenderTargetView(&back_buffer, None, Some(&mut rtv))
            .map_err(|e| format!("CreateRenderTargetView failed: {e}"))?;
        let rtv = rtv.ok_or_else(|| "ID3D11RenderTargetView was null".to_string())?;

        Ok((swap_chain, device, context, rtv))
    }
}

/// Run a single `egui` pre-launch modal frame, dispatching `draw_cb` with `&UI_API`.
///
/// Separated from Win32/DX11 so it can be exercised headlessly in unit tests.
pub(crate) unsafe fn run_prelaunch_frame(
    egui_ctx: &egui::Context,
    raw_input: RawInput,
    draw_cb: PrelaunchUiDrawFn,
    user_data: *mut c_void,
) -> (egui::FullOutput, FrameOutcome) {
    unsafe {
        let mut outcome = FrameOutcome::Continue;
        let full_output = egui_ctx.run_ui(raw_input, |ui| {
            let ctx = ui.ctx();
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                outcome = FrameOutcome::Dismissed;
                return;
            }

            let screen_size = ctx.content_rect().size();
            let panel_frame = egui::Frame::central_panel(&ctx.global_style())
                .fill(Color32::from_rgb(
                    PANEL_BG_RGB[0],
                    PANEL_BG_RGB[1],
                    PANEL_BG_RGB[2],
                ))
                .inner_margin(egui::Margin::same(18));

            egui::Area::new(egui::Id::new("fots_prelaunch_modal_panel"))
                .fixed_pos(Pos2::ZERO)
                .movable(false)
                .show(ctx, |ui| {
                    ui.set_min_size(screen_size);
                    ui.set_max_size(screen_size);
                    egui::CentralPanel::default()
                        .frame(panel_frame)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let cb_result = guard_ffi("prelaunch_ui_draw_cb", None, || {
                                        Some(draw_cb(
                                            (ui as *mut egui::Ui) as *mut c_void,
                                            &UI_API as *const UiApi,
                                            user_data,
                                        ))
                                    });
                                    match cb_result {
                                        Some(0) => {}
                                        Some(_) => outcome = FrameOutcome::ClosedByCallback,
                                        None => outcome = FrameOutcome::Dismissed,
                                    }
                                });
                        });
                });
        });

        (full_output, outcome)
    }
}

/// Show a blocking standalone DX11 `egui` modal window before `UnityMain` runs.
///
/// Returns `1` if closed by `draw_cb` returning non-zero, or `0` if closed by `[X]`/`Esc`
/// or on error. Destroys all DX11 resources, the `HWND`, and the registered window class
/// before returning so Unity's subsequent DX11 initialization has zero conflict.
///
/// # Safety
/// `title` must be null or a valid NUL-terminated C string, `draw_cb` must be a valid callback
/// function pointer, and `user_data` must remain valid for the duration of the modal loop.
pub unsafe fn show_prelaunch_ui(
    title: *const c_char,
    width: u32,
    height: u32,
    draw_cb: PrelaunchUiDrawFn,
    user_data: *mut c_void,
) -> i32 {
    unsafe {
        if crate::is_autotest_enabled() {
            log::log_info(
                "prelaunch-ui",
                "FOTS_AUTOTEST=1: skipping prelaunch modal (returning 1)",
            );
            return 1;
        }
        let title_owned = if title.is_null() {
            DEFAULT_TITLE.to_string()
        } else {
            let s = CStr::from_ptr(title).to_string_lossy();
            if s.is_empty() {
                DEFAULT_TITLE.to_string()
            } else {
                s.into_owned()
            }
        };
        let client_w = sanitize_dimension(width, DEFAULT_WIDTH, MIN_WIDTH, MAX_WIDTH);
        let client_h = sanitize_dimension(height, DEFAULT_HEIGHT, MIN_HEIGHT, MAX_HEIGHT);

        match show_prelaunch_ui_inner(&title_owned, client_w, client_h, draw_cb, user_data) {
            Ok(outcome) => outcome.to_exit_code(),
            Err(e) => {
                log::log_warn(
                    "prelaunch-ui",
                    format!("show_prelaunch_ui failed (title=\"{title_owned}\"): {e}"),
                );
                0
            }
        }
    }
}

unsafe fn show_prelaunch_ui_inner(
    title: &str,
    client_w: i32,
    client_h: i32,
    draw_cb: PrelaunchUiDrawFn,
    user_data: *mut c_void,
) -> Result<FrameOutcome, String> {
    unsafe {
        let hmodule =
            GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW(None) failed: {e}"))?;
        let hinstance = HINSTANCE(hmodule.0);

        let seq = WINDOW_CLASS_SEQ.fetch_add(1, Ordering::Relaxed);
        let class_name = format!("FotsPrelaunchModalWindowClass_{seq}");
        let class_w = wide_nul(&class_name);
        let title_w = wide_nul(title);
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(prelaunch_wndproc),
            hInstance: hinstance,
            hCursor: cursor,
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };

        let atom = RegisterClassExW(&wc);
        if atom == 0 {
            return Err("RegisterClassExW failed".to_string());
        }

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        let ex_style = WINDOW_EX_STYLE(0);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: client_w,
            bottom: client_h,
        };
        let _ = AdjustWindowRectEx(&mut rect, style, false, ex_style);
        let win_w = rect.right - rect.left;
        let win_h = rect.bottom - rect.top;

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let x = ((screen_w - win_w) / 2).max(0);
        let y = ((screen_h - win_h) / 2).max(0);

        let mut state = Box::new(ModalWindowState::new());
        let state_raw = (&mut *state) as *mut ModalWindowState as *const c_void;

        let hwnd = match CreateWindowExW(
            ex_style,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            style,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            Some(hinstance),
            Some(state_raw),
        ) {
            Ok(h) => h,
            Err(e) => {
                let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance));
                return Err(format!("CreateWindowExW failed: {e}"));
            }
        };

        let dx_init = create_dx11_for_window(hwnd, client_w as u32, client_h as u32);
        let (swap_chain, device, context, rtv) = match dx_init {
            Ok(bundle) => bundle,
            Err(e) => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(hwnd);
                let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance));
                return Err(e);
            }
        };

        let mut renderer = match egui_directx11::Renderer::new(&device) {
            Ok(r) => r,
            Err(e) => {
                context.ClearState();
                context.Flush();
                drop(rtv);
                drop(swap_chain);
                drop(context);
                drop(device);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(hwnd);
                let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance));
                return Err(format!("egui_directx11::Renderer::new failed: {e}"));
            }
        };

        let egui_ctx = egui::Context::default();
        overlay::apply_overlay_theme(&egui_ctx);
        let start_sec = qpc_now_sec();

        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);

        let clear_color = [
            f32::from(PANEL_BG_RGB[0]) / 255.0,
            f32::from(PANEL_BG_RGB[1]) / 255.0,
            f32::from(PANEL_BG_RGB[2]) / 255.0,
            1.0f32,
        ];
        let mut msg = MSG::default();

        let final_outcome = loop {
            while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if state.dismissed {
                break FrameOutcome::Dismissed;
            }

            let mut client_rect = RECT::default();
            let _ = GetClientRect(hwnd, &mut client_rect);
            let width = (client_rect.right - client_rect.left).max(1) as f32;
            let height = (client_rect.bottom - client_rect.top).max(1) as f32;

            let events = core::mem::take(&mut state.events);
            let raw_input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                time: Some((qpc_now_sec() - start_sec).max(0.0)),
                modifiers: current_win32_modifiers(),
                events,
                ..RawInput::default()
            };

            let (full_output, frame_outcome) =
                run_prelaunch_frame(&egui_ctx, raw_input, draw_cb, user_data);

            if frame_outcome != FrameOutcome::Continue {
                break frame_outcome;
            }

            context.ClearRenderTargetView(&rtv, &clear_color);
            let (renderer_output, _platform_output, _viewport_output) =
                egui_directx11::split_output(full_output);
            let _ = renderer.render(&context, &rtv, &egui_ctx, renderer_output);
            let _ = swap_chain.Present(1, DXGI_PRESENT(0));
        };

        // Strict teardown order: egui renderer -> D3D11 state/RTV -> swapchain -> context ->
        // device -> detach WndProc state -> DestroyWindow -> drain messages -> UnregisterClassW.
        drop(renderer);
        context.ClearState();
        context.Flush();
        drop(rtv);
        drop(swap_chain);
        drop(context);
        drop(device);

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance));
        drop(state);

        Ok(final_outcome)
    }
}
