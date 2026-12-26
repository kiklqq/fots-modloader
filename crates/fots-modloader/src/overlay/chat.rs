//! Bottom-left multiplayer `T` quick-chat HUD, `/me` & `*` action parser, and chat key routing.

use super::wndproc::{
    Utf16CharDecoder, push_clipboard_paste_event, push_input_event, translate_vk,
};
use crate::host_api;
use core::ffi::{CStr, c_char, c_void};
use egui::{Color32, CornerRadius, Event, Frame, Key, Margin, Modifiers, RichText, Stroke, Vec2};
use fots_modloader_abi::ChatSendFn;
use fots_modloader_sdk::log;
use fots_modloader_sdk::safety::guard_ffi;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub(super) const VK_T: u16 = 0x54;
pub(super) const FLAG_MP_CONNECTED: &str = "mp_connected";
const CHAT_HUD_MAX_LINES: usize = 12;
const CHAT_LINE_FADE_START_SECS: f32 = 6.0;
const CHAT_LINE_VISIBLE_SECS: f32 = 8.0;
pub(super) const DEFAULT_CHAT_FONT_SIZE: f32 = 14.5;
pub(super) const CHAT_FONT_SIZE_MIN: f32 = 11.0;
pub(super) const CHAT_FONT_SIZE_MAX: f32 = 20.0;

/// Visual color category for bottom-left quick-chat HUD lines.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum ChatLineStyle {
    Ooc,
    DoNarrator,
    Emote,
    Whisper,
    Shout,
    Speech,
    System,
}

impl ChatLineStyle {
    #[inline]
    pub(crate) const fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Ooc => (138, 168, 214),
            Self::DoNarrator => (198, 168, 232),
            Self::Emote => (198, 168, 232),
            Self::Whisper => (138, 144, 156),
            Self::Shout => (248, 196, 118),
            Self::Speech => (236, 238, 242),
            Self::System => (160, 210, 160),
        }
    }
}

/// Resolved rendering representation for a single quick-chat HUD line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StyledChatLine {
    pub(crate) style: ChatLineStyle,
    /// Optional `[sender]` badge (omitted for pre-formatted RP lines where `sender` is empty).
    pub(crate) badge: Option<String>,
    pub(crate) body: String,
}

/// Classify and format a chat HUD line for both pre-formatted Advanced RP Chat lines
/// (`sender == ""`, e.g. `"Sandy says: Hello!"`, `"[OOC] Sandy: (( brb ))"`,
/// `"* The door creaks (( Sandy ))"`) and legacy `[Sender] text` / `/me` lines.
pub(crate) fn classify_chat_line(sender: &str, text: &str) -> StyledChatLine {
    let sender_trimmed = sender.trim();
    let trimmed = text.trim();

    // 1. System notices (`sender == "System"` or `[System]` prefix).
    if sender_trimmed.eq_ignore_ascii_case("System") {
        let already_prefixed = trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("[System]"));
        return StyledChatLine {
            style: ChatLineStyle::System,
            badge: (!already_prefixed).then(|| "System".to_string()),
            body: trimmed.to_string(),
        };
    }
    if trimmed
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("[System]"))
    {
        return StyledChatLine {
            style: ChatLineStyle::System,
            badge: None,
            body: trimmed.to_string(),
        };
    }

    // 2. Out-of-character `[OOC] ...`.
    if trimmed
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("[OOC]"))
    {
        return StyledChatLine {
            style: ChatLineStyle::Ooc,
            badge: None,
            body: trimmed.to_string(),
        };
    }

    // 3. Narrator `/do` lines: `* <text> (( <Name> ))` (checked BEFORE generic `* ` emote!).
    // Also accept legacy `** ` prefix if emitted by an older peer.
    if (trimmed.starts_with("* ") && trimmed.contains("(( ") && trimmed.ends_with("))"))
        || trimmed.starts_with("** ")
    {
        return StyledChatLine {
            style: ChatLineStyle::DoNarrator,
            badge: None,
            body: trimmed.to_string(),
        };
    }

    // 4. `/me` emotes, `*action*`, `/roll`, `/coin`, unconscious mumble lines.
    if let Some(action) = parse_chat_action(trimmed) {
        return StyledChatLine {
            style: ChatLineStyle::Emote,
            badge: None,
            body: format_chat_action(sender_trimmed, action),
        };
    }

    // 5. Pre-formatted IC speech verbs (`whispers:`, `mumbles quietly:`, `shouts:`, `yells muffledly:`, `says:`, `mumbles:`).
    let style = if trimmed.contains(" whispers: ")
        || trimmed.ends_with(" whispers:")
        || trimmed.contains(" mumbles quietly: ")
        || trimmed.ends_with(" mumbles quietly:")
    {
        ChatLineStyle::Whisper
    } else if trimmed.contains(" shouts: ")
        || trimmed.ends_with(" shouts:")
        || trimmed.contains(" yells muffledly: ")
        || trimmed.ends_with(" yells muffledly:")
    {
        ChatLineStyle::Shout
    } else {
        ChatLineStyle::Speech
    };

    StyledChatLine {
        style,
        badge: (!sender_trimmed.is_empty()).then(|| sender_trimmed.to_string()),
        body: text.to_string(),
    }
}

pub(super) static CHAT_INPUT_OPEN: AtomicBool = AtomicBool::new(false);
pub(super) static CHAT_JUST_OPENED: AtomicBool = AtomicBool::new(false);
pub(super) static SWALLOW_NEXT_T_CHAR: AtomicBool = AtomicBool::new(false);
pub(super) static CHAT_SINK_FN: AtomicUsize = AtomicUsize::new(0);
static CHAT_SINK_USER_DATA: AtomicUsize = AtomicUsize::new(0);
static CHAT_HUD: OnceLock<Mutex<ChatHudState>> = OnceLock::new();
static CHAT_CHAR_DECODER: Utf16CharDecoder = Utf16CharDecoder::new();

#[derive(Clone, Debug)]
struct ChatHudLine {
    sender: String,
    text: String,
    received_at: Instant,
}

#[derive(Debug, Default)]
pub(super) struct ChatHudState {
    pub(super) input_open: bool,
    pub(super) input_buf: String,
    pub(super) just_opened: bool,
    recent_lines: VecDeque<ChatHudLine>,
}

impl ChatHudState {
    pub(super) fn push_line(&mut self, sender: String, text: String, now: Instant) {
        if text.trim().is_empty() {
            return;
        }
        if self.recent_lines.len() >= CHAT_HUD_MAX_LINES {
            self.recent_lines.pop_front();
        }
        self.recent_lines.push_back(ChatHudLine {
            sender,
            text,
            received_at: now,
        });
    }

    pub(super) fn has_visible_lines(&self, now: Instant) -> bool {
        self.recent_lines
            .iter()
            .any(|line| chat_line_alpha(line.received_at, now) > 0.0)
    }

    #[cfg(test)]
    pub(super) fn clear_lines(&mut self) {
        self.recent_lines.clear();
    }
}

pub(super) fn chat_line_alpha(received_at: Instant, now: Instant) -> f32 {
    let age = now.saturating_duration_since(received_at).as_secs_f32();
    if age <= CHAT_LINE_FADE_START_SECS {
        1.0
    } else if age < CHAT_LINE_VISIBLE_SECS {
        let fade_window = CHAT_LINE_VISIBLE_SECS - CHAT_LINE_FADE_START_SECS;
        ((CHAT_LINE_VISIBLE_SECS - age) / fade_window).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Parse `/me <action>` (case-insensitive) or `*<action>` / `*<action>*` RP action text.
pub(crate) fn parse_chat_action(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("/me "))
    {
        let action = trimmed[4..].trim();
        if !action.is_empty() {
            return Some(action);
        }
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('*') {
        let mut body = rest.trim();
        if let Some(unwrapped) = body.strip_suffix('*') {
            body = unwrapped.trim();
        }
        if !body.is_empty() {
            return Some(body);
        }
    }
    None
}

/// Format a parsed RP action line as `* <Sender> <action>` (or `* <action>` when sender is empty).
pub(crate) fn format_chat_action(sender: &str, action: &str) -> String {
    let sender = sender.trim();
    if sender.is_empty() {
        format!("* {action}")
    } else {
        format!("* {sender} {action}")
    }
}

pub(super) fn chat_hud() -> &'static Mutex<ChatHudState> {
    CHAT_HUD.get_or_init(|| Mutex::new(ChatHudState::default()))
}

fn chat_sink_registered() -> bool {
    CHAT_SINK_FN.load(Ordering::Acquire) != 0
}

fn can_open_quick_chat() -> bool {
    chat_sink_registered() && host_api::get_shared_flag_str(FLAG_MP_CONNECTED) != 0
}

pub(super) fn is_chat_input_open() -> bool {
    CHAT_INPUT_OPEN.load(Ordering::Acquire)
}

/// Clear quick-chat open/swallow flags without independently enqueuing a main-thread task
/// (used by F9 toggle / shutdown so cursor state is applied strictly before action restore).
pub(super) fn close_quick_chat_flags_only() {
    CHAT_INPUT_OPEN.store(false, Ordering::Release);
    CHAT_JUST_OPENED.store(false, Ordering::Release);
    SWALLOW_NEXT_T_CHAR.store(false, Ordering::Release);
    CHAT_CHAR_DECODER.reset();
}

pub(super) fn close_quick_chat_input() {
    close_quick_chat_flags_only();
    super::sync_input_actions_blocked();
}

pub(super) fn clear_chat_sink() {
    close_quick_chat_flags_only();
    CHAT_SINK_FN.store(0, Ordering::Release);
    CHAT_SINK_USER_DATA.store(0, Ordering::Release);
}

/// Register the multiplayer quick-chat send callback invoked when the user presses `Enter`.
///
/// # Safety
/// `on_send` must be a valid function pointer and `user_data` must remain valid for the lifetime
/// of the registration (until shutdown or re-registration).
pub unsafe fn register_chat_sink(on_send: ChatSendFn, user_data: *mut c_void) {
    CHAT_SINK_USER_DATA.store(user_data as usize, Ordering::Release);
    CHAT_SINK_FN.store(on_send as usize, Ordering::Release);
    log::log_info("overlay", "registered quick-chat send sink");
}

/// Push a formatted chat message into the bottom-left quick-chat HUD.
///
/// # Safety
/// Non-null `sender_utf8` and `text_utf8` pointers must reference valid NUL-terminated C strings.
pub unsafe fn push_chat_line(sender_utf8: *const c_char, text_utf8: *const c_char) {
    unsafe {
        if text_utf8.is_null() {
            return;
        }
        let sender = if sender_utf8.is_null() {
            String::new()
        } else {
            CStr::from_ptr(sender_utf8).to_string_lossy().into_owned()
        };
        let text = CStr::from_ptr(text_utf8).to_string_lossy().into_owned();
        let mut hud = chat_hud().lock().unwrap_or_else(|e| e.into_inner());
        hud.push_line(sender, text, Instant::now());
    }
}

fn invoke_chat_send(text: &str) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let fn_addr = CHAT_SINK_FN.load(Ordering::Acquire);
    if fn_addr == 0 {
        return;
    }
    let user_data = CHAT_SINK_USER_DATA.load(Ordering::Acquire) as *mut c_void;
    let cstr = fots_modloader_sdk::to_cstring(trimmed);
    guard_ffi("quick_chat_send_cb", (), || unsafe {
        let on_send: ChatSendFn = core::mem::transmute(fn_addr);
        on_send(cstr.as_ptr(), user_data);
    });
}

pub(super) fn draw_chat_hud_with_state(
    ctx: &egui::Context,
    hud: &mut ChatHudState,
    now: Instant,
    chat_font_size: f32,
) -> Option<String> {
    let font_size = chat_font_size.clamp(CHAT_FONT_SIZE_MIN, CHAT_FONT_SIZE_MAX);
    let visible_lines: Vec<(&str, &str, f32)> = hud
        .recent_lines
        .iter()
        .filter_map(|line| {
            let alpha = if hud.input_open {
                1.0
            } else {
                chat_line_alpha(line.received_at, now)
            };
            if alpha > 0.0 {
                Some((line.sender.as_str(), line.text.as_str(), alpha))
            } else {
                None
            }
        })
        .collect();

    if !hud.input_open && visible_lines.is_empty() {
        return None;
    }

    let max_alpha = if hud.input_open {
        1.0
    } else {
        visible_lines
            .iter()
            .map(|(_, _, a)| *a)
            .fold(0.0f32, f32::max)
    };
    let bg_alpha = if hud.input_open {
        215u8
    } else {
        (165.0 * max_alpha).round().clamp(0.0, 255.0) as u8
    };
    let border_alpha = if hud.input_open {
        180u8
    } else {
        (95.0 * max_alpha).round().clamp(0.0, 255.0) as u8
    };

    let frame = Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(0x14, 0x14, 0x17, bg_alpha))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(0x2A, 0x2A, 0x32, border_alpha),
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(10, 7));

    let mut outgoing: Option<String> = None;

    egui::Area::new(egui::Id::new("fots_quick_chat_hud"))
        .anchor(egui::Align2::LEFT_BOTTOM, Vec2::new(16.0, -16.0))
        .order(egui::Order::Foreground)
        .interactable(hud.input_open)
        .show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.set_max_width(490.0);
                for (sender, text, alpha) in &visible_lines {
                    let a_u8 = (245.0 * *alpha).round().clamp(0.0, 255.0) as u8;
                    let styled = classify_chat_line(sender, text);
                    let (r, g, b) = styled.style.rgb();
                    let body_color = Color32::from_rgba_unmultiplied(r, g, b, a_u8);

                    if let Some(badge) = styled.badge {
                        let badge_color = if styled.style == ChatLineStyle::System {
                            body_color
                        } else {
                            Color32::from_rgba_unmultiplied(0x6C, 0x9B, 0xFF, a_u8)
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(
                                RichText::new(format!("[{badge}]"))
                                    .size(font_size)
                                    .color(badge_color),
                            );
                            ui.label(
                                RichText::new(&styled.body)
                                    .size(font_size)
                                    .color(body_color),
                            );
                        });
                    } else {
                        ui.label(
                            RichText::new(&styled.body)
                                .size(font_size)
                                .color(body_color),
                        );
                    }
                }

                if hud.input_open {
                    if !visible_lines.is_empty() {
                        ui.add_space(4.0);
                    }
                    let input_id = egui::Id::new("fots_quick_chat_input");
                    let was_just_opened = hud.just_opened;
                    if was_just_opened {
                        // Request focus BEFORE adding TextEdit so characters typed between pressing
                        // `T` and the first rendered frame are captured instead of dropped.
                        ctx.memory_mut(|m| m.request_focus(input_id));
                        hud.just_opened = false;
                    }
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut hud.input_buf)
                            .id(input_id)
                            .font(egui::FontId::proportional(font_size))
                            .desired_width(460.0)
                            .hint_text("Chat... (/me, /do, /o, /w, /s, /roll, /help)")
                            .lock_focus(true),
                    );
                    if was_just_opened {
                        resp.request_focus();
                    }

                    let escape_pressed = ctx.input(|i| i.key_pressed(Key::Escape));
                    let enter_pressed = ctx.input(|i| i.key_pressed(Key::Enter));

                    if escape_pressed {
                        hud.input_buf.clear();
                        hud.input_open = false;
                        hud.just_opened = false;
                        ctx.memory_mut(|m| m.surrender_focus(resp.id));
                    } else if enter_pressed {
                        let trimmed = hud.input_buf.trim().to_string();
                        hud.input_buf.clear();
                        hud.input_open = false;
                        hud.just_opened = false;
                        ctx.memory_mut(|m| m.surrender_focus(resp.id));
                        if !trimmed.is_empty() {
                            outgoing = Some(trimmed);
                        }
                    }
                }
            });
        });

    outgoing
}

pub(super) fn draw_chat_hud(ctx: &egui::Context, now: Instant, chat_font_size: f32) {
    let input_open = CHAT_INPUT_OPEN.load(Ordering::Acquire);
    let just_opened = CHAT_JUST_OPENED.swap(false, Ordering::AcqRel);

    let (outgoing, still_open) = {
        let mut hud = chat_hud().lock().unwrap_or_else(|e| e.into_inner());
        hud.input_open = input_open;
        if just_opened {
            hud.just_opened = true;
        }
        let msg = draw_chat_hud_with_state(ctx, &mut hud, now, chat_font_size);
        (msg, hud.input_open)
    };

    if input_open && !still_open {
        close_quick_chat_input();
    }

    if let Some(msg) = outgoing {
        invoke_chat_send(&msg);
    }
}

/// Handle `T` quick-chat opening and keyboard capture when the F9 main overlay is hidden.
/// Returns `true` if the Win32 message was consumed and must not reach the game window.
pub(super) fn handle_quick_chat_key_msg(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    modifiers: Modifiers,
) -> bool {
    if !CHAT_INPUT_OPEN.load(Ordering::Acquire) {
        if msg == WM_KEYDOWN {
            let vk = (wparam.0 & 0xFFFF) as u16;
            let is_repeat = (lparam.0 & (1isize << 30)) != 0;
            if !is_repeat
                && vk == VK_T
                && !modifiers.ctrl
                && !modifiers.alt
                && can_open_quick_chat()
            {
                CHAT_INPUT_OPEN.store(true, Ordering::Release);
                CHAT_JUST_OPENED.store(true, Ordering::Release);
                SWALLOW_NEXT_T_CHAR.store(true, Ordering::Release);
                CHAT_CHAR_DECODER.reset();
                super::sync_input_actions_blocked();
                return true;
            }
        }
        return false;
    }

    match msg {
        WM_CHAR => {
            if SWALLOW_NEXT_T_CHAR.swap(false, Ordering::AcqRel) {
                CHAT_CHAR_DECODER.reset();
                return true;
            }
            if let Some(c) = CHAT_CHAR_DECODER.decode_unit((wparam.0 & 0xFFFF) as u16) {
                push_input_event(Event::Text(c.to_string()));
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            SWALLOW_NEXT_T_CHAR.store(false, Ordering::Release);
            let vk = (wparam.0 & 0xFFFF) as u16;
            let repeat = (lparam.0 & (1isize << 30)) != 0;
            if !repeat && modifiers.ctrl && !modifiers.alt && vk == b'V' as u16 && !hwnd.0.is_null()
            {
                push_clipboard_paste_event(hwnd);
            }
            if let Some(key) = translate_vk(vk) {
                push_input_event(Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat,
                    modifiers,
                });
            }
            true
        }
        WM_KEYUP | WM_SYSKEYUP => {
            let vk = (wparam.0 & 0xFFFF) as u16;
            if vk == VK_T {
                SWALLOW_NEXT_T_CHAR.store(false, Ordering::Release);
            }
            if let Some(key) = translate_vk(vk) {
                push_input_event(Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                });
            }
            true
        }
        _ => false,
    }
}
