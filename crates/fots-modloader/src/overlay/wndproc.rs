//! `GWLP_WNDPROC` input subclassing, Win32-to-`egui` event translation, and hotkey dispatch.

use super::chat::handle_quick_chat_key_msg;
use super::{
    OVERLAY_WANTS_POINTER, is_overlay_visible, overlay_wants_keyboard,
    read_utf8_from_win32_clipboard, set_overlay_visible_from_hotkey,
    should_block_game_keyboard_input,
};
use core::ffi::c_void;
use core::mem::size_of;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use std::sync::atomic::{AtomicIsize, AtomicU16, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F8, VK_F9, VK_HOME,
    VK_INSERT, VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUTHEADER, RID_HEADER, RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, IDC_ARROW, LoadCursorW, SetCursor,
    SetWindowLongPtrW, WHEEL_DELTA, WM_CHAR, WM_INPUT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDPROC,
};

static SUBCLASSED_HWND: AtomicIsize = AtomicIsize::new(0);
static ORIG_WNDPROC: AtomicIsize = AtomicIsize::new(0);
static INPUT_EVENTS: OnceLock<Mutex<Vec<Event>>> = OnceLock::new();
static OVERLAY_CHAR_DECODER: Utf16CharDecoder = Utf16CharDecoder::new();

/// Stateful UTF-16 `WM_CHAR` code-unit decoder supporting BMP characters (ASCII, full Cyrillic
/// `U+0400..U+04FF`, etc.) and supplementary-plane surrogate pairs (`0xD800..=0xDBFF` followed by
/// `0xDC00..=0xDFFF`).
pub(crate) struct Utf16CharDecoder {
    pending_high: AtomicU16,
}

impl Utf16CharDecoder {
    pub(crate) const fn new() -> Self {
        Self {
            pending_high: AtomicU16::new(0),
        }
    }

    pub(crate) fn reset(&self) {
        self.pending_high.store(0, Ordering::Release);
    }

    /// Feed a single 16-bit `WM_CHAR` code unit and return a printable Unicode scalar if complete.
    pub(crate) fn decode_unit(&self, code_unit: u16) -> Option<char> {
        if (0xD800..=0xDBFF).contains(&code_unit) {
            self.pending_high.store(code_unit, Ordering::Release);
            return None;
        }
        let high = self.pending_high.swap(0, Ordering::AcqRel);
        if (0xDC00..=0xDFFF).contains(&code_unit) {
            if (0xD800..=0xDBFF).contains(&high) {
                let cp = 0x10000u32
                    + (((u32::from(high) - 0xD800) << 10) | (u32::from(code_unit) - 0xDC00));
                return char::from_u32(cp).filter(|c| !c.is_control());
            }
            return None;
        }
        char::from_u32(u32::from(code_unit)).filter(|c| !c.is_control())
    }
}

pub(super) fn reset_overlay_char_decoder() {
    OVERLAY_CHAR_DECODER.reset();
}

pub(super) fn push_clipboard_paste_event(hwnd: HWND) {
    if let Some(text) = unsafe { read_utf8_from_win32_clipboard(hwnd) }
        && !text.is_empty()
    {
        push_input_event(Event::Paste(text));
    }
}

pub(super) fn input_queue() -> &'static Mutex<Vec<Event>> {
    INPUT_EVENTS.get_or_init(|| Mutex::new(Vec::with_capacity(64)))
}

pub(super) fn push_input_event(event: Event) {
    if let Ok(mut q) = input_queue().try_lock()
        && q.len() < 256
    {
        q.push(event);
    }
}

pub(super) unsafe fn install_wndproc_hook(hwnd: HWND) {
    unsafe {
        if hwnd.0.is_null() {
            return;
        }
        let raw_hwnd = hwnd.0 as isize;
        if SUBCLASSED_HWND
            .compare_exchange(0, raw_hwnd, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, overlay_wndproc as *const () as isize);
        if prev != 0 {
            ORIG_WNDPROC.store(prev, Ordering::Release);
        } else {
            SUBCLASSED_HWND.store(0, Ordering::Release);
        }
    }
}

pub(super) unsafe fn uninstall_wndproc_hook() {
    unsafe {
        let raw_hwnd = SUBCLASSED_HWND.swap(0, Ordering::AcqRel);
        let prev = ORIG_WNDPROC.swap(0, Ordering::AcqRel);
        if raw_hwnd != 0 && prev != 0 {
            let hwnd = HWND(raw_hwnd as *mut c_void);
            let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, prev);
        }
    }
}

pub(crate) unsafe fn current_win32_modifiers() -> Modifiers {
    unsafe {
        let down = |vk: u16| (GetKeyState(vk as i32) as u16 & 0x8000) != 0;
        let ctrl = down(VK_CONTROL.0);
        Modifiers {
            alt: down(VK_MENU.0),
            ctrl,
            shift: down(VK_SHIFT.0),
            mac_cmd: false,
            command: ctrl,
        }
    }
}

pub(crate) fn lparam_pos(lparam: LPARAM) -> Pos2 {
    let x = (lparam.0 as i32 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 as i32 >> 16) & 0xFFFF) as i16 as f32;
    Pos2::new(x, y)
}

pub(crate) fn translate_vk(vk: u16) -> Option<Key> {
    if (b'A' as u16..=b'Z' as u16).contains(&vk) {
        return Key::from_name(&((vk as u8) as char).to_string());
    }
    if (b'0' as u16..=b'9' as u16).contains(&vk) {
        return Key::from_name(&((vk as u8) as char).to_string());
    }
    match vk {
        x if x == VK_TAB.0 => Some(Key::Tab),
        x if x == VK_LEFT.0 => Some(Key::ArrowLeft),
        x if x == VK_RIGHT.0 => Some(Key::ArrowRight),
        x if x == VK_UP.0 => Some(Key::ArrowUp),
        x if x == VK_DOWN.0 => Some(Key::ArrowDown),
        x if x == VK_PRIOR.0 => Some(Key::PageUp),
        x if x == VK_NEXT.0 => Some(Key::PageDown),
        x if x == VK_HOME.0 => Some(Key::Home),
        x if x == VK_END.0 => Some(Key::End),
        x if x == VK_INSERT.0 => Some(Key::Insert),
        x if x == VK_DELETE.0 => Some(Key::Delete),
        x if x == VK_BACK.0 => Some(Key::Backspace),
        x if x == VK_SPACE.0 => Some(Key::Space),
        x if x == VK_RETURN.0 => Some(Key::Enter),
        x if x == VK_ESCAPE.0 => Some(Key::Escape),
        _ => None,
    }
}

/// Translate Win32 mouse movement, button press/release, and wheel messages into `egui::Event`.
pub(crate) fn translate_pointer_msg(
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    modifiers: Modifiers,
) -> Option<Event> {
    match msg {
        WM_MOUSEMOVE => Some(Event::PointerMoved(lparam_pos(lparam))),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Some(Event::PointerButton {
            pos: lparam_pos(lparam),
            button: PointerButton::Primary,
            pressed: true,
            modifiers,
        }),
        WM_LBUTTONUP => Some(Event::PointerButton {
            pos: lparam_pos(lparam),
            button: PointerButton::Primary,
            pressed: false,
            modifiers,
        }),
        WM_RBUTTONDOWN => Some(Event::PointerButton {
            pos: lparam_pos(lparam),
            button: PointerButton::Secondary,
            pressed: true,
            modifiers,
        }),
        WM_RBUTTONUP => Some(Event::PointerButton {
            pos: lparam_pos(lparam),
            button: PointerButton::Secondary,
            pressed: false,
            modifiers,
        }),
        WM_MBUTTONDOWN => Some(Event::PointerButton {
            pos: lparam_pos(lparam),
            button: PointerButton::Middle,
            pressed: true,
            modifiers,
        }),
        WM_MBUTTONUP => Some(Event::PointerButton {
            pos: lparam_pos(lparam),
            button: PointerButton::Middle,
            pressed: false,
            modifiers,
        }),
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16 as f32) / (WHEEL_DELTA as f32);
            Some(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(0.0, delta * 3.0),
                phase: egui::TouchPhase::Move,
                modifiers,
            })
        }
        _ => None,
    }
}

pub(crate) fn should_swallow_raw_input_type(dw_type: u32) -> bool {
    dw_type == RIM_TYPEKEYBOARD.0 && should_block_game_keyboard_input()
}

unsafe fn should_swallow_raw_input(lparam: LPARAM) -> bool {
    unsafe {
        if !should_block_game_keyboard_input() {
            return false;
        }
        let mut hdr = RAWINPUTHEADER::default();
        let mut size = size_of::<RAWINPUTHEADER>() as u32;
        let res = GetRawInputData(
            HRAWINPUT(lparam.0 as *mut c_void),
            RID_HEADER,
            Some((&mut hdr as *mut RAWINPUTHEADER).cast::<c_void>()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        res != u32::MAX && should_swallow_raw_input_type(hdr.dwType)
    }
}

unsafe extern "system" fn overlay_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        // Zero-latency Raw Input keyboard gate for Unity's New Input System (`WM_INPUT`).
        // Keyboard Raw Input is swallowed via `DefWindowProcW` (freeing `HRAWINPUT`) while Quick Chat
        // is open or an `egui` text box inside the `F9` overlay holds keyboard focus; mouse Raw Input
        // (`RIM_TYPEMOUSE`) stays untouched.
        if msg == WM_INPUT && should_swallow_raw_input(lparam) {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }

        if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let vk = (wparam.0 & 0xFFFF) as u16;
            let is_repeat = (lparam.0 & (1isize << 30)) != 0;
            if !is_repeat && vk == VK_F8.0 {
                crate::cursor::toggle_forced_cursor();
                return LRESULT(0);
            }
            if !is_repeat && (vk == VK_F9.0 || vk == VK_INSERT.0) {
                let now_visible = !is_overlay_visible();
                set_overlay_visible_from_hotkey(now_visible);
                return LRESULT(0);
            }
        }

        if !is_overlay_visible()
            && matches!(
                msg,
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP | WM_CHAR
            )
        {
            let modifiers = current_win32_modifiers();
            if handle_quick_chat_key_msg(hwnd, msg, wparam, lparam, modifiers) {
                return LRESULT(0);
            }
        }

        if is_overlay_visible() {
            let modifiers = current_win32_modifiers();
            let mut is_mouse_msg = false;
            let mut is_key_msg = false;

            let ev = if let Some(mouse_ev) = translate_pointer_msg(msg, wparam, lparam, modifiers) {
                is_mouse_msg = true;
                Some(mouse_ev)
            } else {
                match msg {
                    WM_KEYDOWN | WM_SYSKEYDOWN => {
                        is_key_msg = true;
                        let vk = (wparam.0 & 0xFFFF) as u16;
                        let repeat = (lparam.0 & (1isize << 30)) != 0;
                        if !repeat && modifiers.ctrl && !modifiers.alt && vk == b'V' as u16 {
                            push_clipboard_paste_event(hwnd);
                        }
                        translate_vk(vk).map(|key| Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat,
                            modifiers,
                        })
                    }
                    WM_KEYUP | WM_SYSKEYUP => {
                        is_key_msg = true;
                        let vk = (wparam.0 & 0xFFFF) as u16;
                        translate_vk(vk).map(|key| Event::Key {
                            key,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers,
                        })
                    }
                    WM_CHAR => {
                        is_key_msg = true;
                        OVERLAY_CHAR_DECODER
                            .decode_unit((wparam.0 & 0xFFFF) as u16)
                            .map(|c| Event::Text(c.to_string()))
                    }
                    WM_SETCURSOR => {
                        if OVERLAY_WANTS_POINTER.load(Ordering::Relaxed)
                            && let Ok(arrow) = LoadCursorW(None, IDC_ARROW)
                        {
                            SetCursor(Some(arrow));
                            return LRESULT(1);
                        }
                        None
                    }
                    _ => None,
                }
            };

            if let Some(event) = ev {
                push_input_event(event);
            }

            if is_mouse_msg && OVERLAY_WANTS_POINTER.load(Ordering::Relaxed) {
                return LRESULT(0);
            }
            if is_key_msg && overlay_wants_keyboard() {
                return LRESULT(0);
            }
        }

        // If the user clicks directly onto the game canvas (not captured by egui), release F8 cursor lock
        // so the game regains camera control without needing a double F8 press.
        if msg == WM_LBUTTONDOWN
            && (!is_overlay_visible() || !OVERLAY_WANTS_POINTER.load(Ordering::Relaxed))
        {
            crate::cursor::release_forced_cursor_on_game_click();
        }

        let orig_addr = ORIG_WNDPROC.load(Ordering::Acquire);
        if orig_addr != 0 {
            let orig: WNDPROC = core::mem::transmute(orig_addr);
            CallWindowProcW(orig, hwnd, msg, wparam, lparam)
        } else {
            LRESULT(0)
        }
    }
}
