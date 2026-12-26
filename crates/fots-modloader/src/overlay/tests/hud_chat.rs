use super::{find_text_rect_in_shapes, primary_click_events};
use crate::cursor::{self, INPUT_GATE_TEST_LOCK};
use crate::host_api;
use crate::overlay::chat::{
    CHAT_INPUT_OPEN, CHAT_JUST_OPENED, CHAT_SINK_FN, ChatHudState, ChatLineStyle,
    DEFAULT_CHAT_FONT_SIZE, FLAG_MP_CONNECTED, SWALLOW_NEXT_T_CHAR, VK_T, chat_hud,
    chat_line_alpha, classify_chat_line, close_quick_chat_input, draw_chat_hud,
    draw_chat_hud_with_state, format_chat_action, handle_quick_chat_key_msg, parse_chat_action,
    register_chat_sink,
};
use crate::overlay::tabs::{LoaderUiState, ModLoaderSubtab, draw_overlay_frame};
use crate::overlay::theme::{
    MONOSPACE_FALLBACK_FONT_NAME, MONOSPACE_FONT_CANDIDATES, OverlayTheme,
    PROPORTIONAL_FALLBACK_FONT_NAME, PROPORTIONAL_FONT_CANDIDATES, apply_overlay_theme,
    apply_theme, build_overlay_font_definitions, draw_flat_tab,
};
use crate::overlay::wndproc::{Utf16CharDecoder, input_queue, should_swallow_raw_input_type};
use crate::overlay::{
    OVERLAY_VISIBLE, OVERLAY_WANTS_KEYBOARD, UiTabEntry, should_block_game_keyboard_input,
    sync_input_actions_blocked,
};
use core::ffi::{CStr, c_char, c_void};
use egui::{Color32, Event, Key, Modifiers, Pos2, RawInput, Rect, Shadow, Stroke, Vec2, Visuals};
use fots_modloader_abi::UiApi;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_ESCAPE};
use windows::Win32::UI::Input::{RIM_TYPEHID, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE};
use windows::Win32::UI::WindowsAndMessaging::{WM_CHAR, WM_KEYDOWN};

#[test]
fn headless_egui_pinned_fps_hud_when_overlay_hidden_is_non_interactive() {
    unsafe extern "C" fn fail_if_called(
        _ui: *mut c_void,
        _api: *const UiApi,
        user_data: *mut c_void,
    ) {
        unsafe {
            let called = &*(user_data as *const AtomicU32);
            called.fetch_add(1, Ordering::Relaxed);
        }
    }

    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);

    let tab_calls = AtomicU32::new(0);
    let tabs = vec![UiTabEntry {
        id: 20,
        title: "Overview".to_string(),
        draw_cb: fail_if_called,
        user_data: (&tab_calls as *const AtomicU32) as usize,
    }];

    let mut state = LoaderUiState {
        active_tab_id: 20,
        pin_fps_hud: true,
        ..LoaderUiState::default()
    };
    state.detached_tabs.insert("Overview".to_string());
    state.hud.update(1.0, 16.0, 5.5);

    // Warmup sizing pass + steady frame while overlay is hidden (F9 closed) and Pin FPS HUD ON.
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..RawInput::default()
        },
        |ui| {
            draw_overlay_frame(ui.ctx(), &mut state, &tabs, false, false);
        },
    );
    let raw_hidden = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
        events: vec![Event::PointerMoved(Pos2::new(30.0, 24.0))],
        ..RawInput::default()
    };
    let out_hidden = ctx.run_ui(raw_hidden, |ui| {
        draw_overlay_frame(ui.ctx(), &mut state, &tabs, false, false);
    });
    assert!(
        !out_hidden.shapes.is_empty(),
        "pinned FPS HUD must render even when F9 main overlay is hidden"
    );
    assert_eq!(
        tab_calls.load(Ordering::Relaxed),
        0,
        "main and detached tabs must NOT render when F9 overlay is hidden"
    );
    assert!(
        !ctx.egui_wants_pointer_input() && !ctx.is_pointer_over_egui(),
        "pinned FPS HUD must be non-interactive click-through when F9 overlay is hidden"
    );
    assert!(
        find_text_rect_in_shapes(&out_hidden.shapes, "62").is_some()
            || find_text_rect_in_shapes(&out_hidden.shapes, "63").is_some(),
        "pinned FPS HUD must display smoothed FPS readout"
    );

    // With Pin FPS HUD OFF and overlay hidden, emit zero shapes.
    state.pin_fps_hud = false;
    let out_off = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..RawInput::default()
        },
        |ui| {
            draw_overlay_frame(ui.ctx(), &mut state, &tabs, false, false);
        },
    );
    assert!(
        out_off.shapes.is_empty(),
        "no shapes should render when both overlay and Pin FPS HUD are off"
    );
}

#[test]
fn theme_toggle_and_flat_tabs_have_zero_expansion_and_stable_width() {
    let ctx = egui::Context::default();

    apply_theme(&ctx, OverlayTheme::MinimalDark);
    let min_style = ctx.global_style();
    assert_eq!(min_style.visuals.widgets.hovered.expansion, 0.0);
    assert_eq!(min_style.visuals.widgets.active.expansion, 0.0);
    assert_eq!(min_style.visuals.widgets.inactive.expansion, 0.0);
    assert_eq!(min_style.visuals.widgets.open.expansion, 0.0);
    assert_eq!(min_style.visuals.window_shadow, Shadow::NONE);
    assert_eq!(
        min_style.visuals.window_fill,
        Color32::from_rgba_unmultiplied(0x14, 0x14, 0x17, 238)
    );
    assert_eq!(
        min_style.visuals.widgets.inactive.bg_stroke,
        Stroke::new(1.0, Color32::from_rgb(76, 82, 98))
    );
    assert_eq!(
        min_style.text_styles[&egui::TextStyle::Heading],
        egui::FontId::proportional(14.0)
    );
    assert_eq!(
        min_style.text_styles[&egui::TextStyle::Body],
        egui::FontId::proportional(12.5)
    );
    assert_eq!(
        min_style.text_styles[&egui::TextStyle::Button],
        egui::FontId::proportional(12.5)
    );
    assert_eq!(
        min_style.text_styles[&egui::TextStyle::Monospace],
        egui::FontId::monospace(11.5)
    );
    assert_eq!(
        min_style.text_styles[&egui::TextStyle::Small],
        egui::FontId::proportional(10.5)
    );

    let mut state = LoaderUiState {
        modloader_subtab: ModLoaderSubtab::Settings,
        ..LoaderUiState::default()
    };
    assert_eq!(state.theme, OverlayTheme::MinimalDark);
    assert!(!state.pin_fps_hud);
    assert!((state.chat_font_size - 14.5).abs() < 1e-3);

    // Render ModLoader -> Settings and click "egui Default" to switch theme live.
    let run = |ctx: &egui::Context, state: &mut LoaderUiState, events: Vec<Event>| {
        ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                events,
                ..RawInput::default()
            },
            |ui| {
                draw_overlay_frame(ui.ctx(), state, &[], true, false);
            },
        )
    };
    let _ = run(&ctx, &mut state, Vec::new());
    let out = run(&ctx, &mut state, Vec::new());
    assert!(
        find_text_rect_in_shapes(&out.shapes, "Show FPS HUD").is_some(),
        "Settings sub-tab must display Show FPS HUD checkbox"
    );
    assert!(
        find_text_rect_in_shapes(&out.shapes, "Chat Font Size").is_some(),
        "Settings sub-tab must display Chat Font Size slider"
    );
    let egui_btn_rect = find_text_rect_in_shapes(&out.shapes, "egui Default")
        .expect("Settings sub-tab must show egui Default theme button");
    let _ = run(
        &ctx,
        &mut state,
        primary_click_events(egui_btn_rect.center()),
    );
    assert_eq!(state.theme, OverlayTheme::EguiDefault);
    assert_eq!(state.applied_theme, OverlayTheme::EguiDefault);

    let def_style = ctx.global_style();
    assert_eq!(def_style.visuals.widgets.hovered.expansion, 0.0);
    assert_eq!(def_style.visuals.widgets.active.expansion, 0.0);
    assert_eq!(def_style.visuals.window_fill, Visuals::dark().window_fill);
    assert_eq!(
        def_style.text_styles[&egui::TextStyle::Body],
        egui::FontId::proportional(12.5)
    );

    // Verify draw_flat_tab allocates identical width when active vs inactive.
    let mut active_w = 0.0f32;
    let mut inactive_w = 0.0f32;
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 200.0))),
            ..RawInput::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                active_w = draw_flat_tab(ui, "Multiplayer", true).rect.width();
                inactive_w = draw_flat_tab(ui, "Multiplayer", false).rect.width();
            });
        },
    );
    assert!((active_w - inactive_w).abs() < 1e-3);
}

#[test]
fn quick_chat_t_key_open_swallows_t_char_sends_on_enter_and_cancels_on_esc() {
    let _gate_guard = INPUT_GATE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    static SENT_MESSAGES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    unsafe extern "C" fn capture_send(text: *const c_char, _ud: *mut c_void) {
        unsafe {
            let s = CStr::from_ptr(text).to_string_lossy().into_owned();
            SENT_MESSAGES
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .unwrap()
                .push(s);
        }
    }

    // Reset global quick-chat state for deterministic test execution.
    CHAT_INPUT_OPEN.store(false, Ordering::Release);
    CHAT_JUST_OPENED.store(false, Ordering::Release);
    SWALLOW_NEXT_T_CHAR.store(false, Ordering::Release);
    input_queue().lock().unwrap().clear();
    chat_hud().lock().unwrap().clear_lines();
    SENT_MESSAGES
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .clear();

    // While offline (`mp_connected == 0`), pressing T must NOT hijack game input.
    host_api::set_shared_flag_str(FLAG_MP_CONNECTED, 0);
    unsafe {
        register_chat_sink(capture_send, core::ptr::null_mut());
    }
    assert!(!handle_quick_chat_key_msg(
        HWND::default(),
        WM_KEYDOWN,
        WPARAM(VK_T as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    assert!(!CHAT_INPUT_OPEN.load(Ordering::Acquire));

    // When multiplayer is connected (`mp_connected == 1`), T opens quick-chat and consumes WM_CHAR('t').
    host_api::set_shared_flag_str(FLAG_MP_CONNECTED, 1);
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_KEYDOWN,
        WPARAM(VK_T as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    assert!(CHAT_INPUT_OPEN.load(Ordering::Acquire));
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_CHAR,
        WPARAM('t' as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    assert!(
        input_queue().lock().unwrap().is_empty(),
        "opening T keystroke must NOT inject 't' into chat input"
    );

    // Next typed characters ARE queued and game keys are consumed.
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_CHAR,
        WPARAM('h' as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_CHAR,
        WPARAM('i' as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));

    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);
    let t0 = Instant::now();

    // Frame 1: open & focus input, process typed "hi"
    let queued = core::mem::take(&mut *input_queue().lock().unwrap());
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events: queued,
            ..RawInput::default()
        },
        |ui| {
            draw_chat_hud(ui.ctx(), t0, DEFAULT_CHAT_FONT_SIZE);
        },
    );
    // Frame 2: TextEdit now holds focus; send text + Enter.
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events: vec![
                Event::Text("hello!".to_string()),
                Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
            ],
            ..RawInput::default()
        },
        |ui| {
            draw_chat_hud(ui.ctx(), t0, DEFAULT_CHAT_FONT_SIZE);
        },
    );
    assert!(
        !CHAT_INPUT_OPEN.load(Ordering::Acquire),
        "Enter must close quick-chat input"
    );
    let sent = SENT_MESSAGES.get().unwrap().lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].ends_with("hello!"),
        "unexpected sent chat: {:?}",
        sent
    );

    // Re-open with T, type text, press Escape -> must cancel & close without sending.
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_KEYDOWN,
        WPARAM(VK_T as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    let _ = handle_quick_chat_key_msg(
        HWND::default(),
        WM_CHAR,
        WPARAM('t' as usize),
        LPARAM(0),
        Modifiers::NONE,
    );
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..RawInput::default()
        },
        |ui| {
            draw_chat_hud(ui.ctx(), t0, DEFAULT_CHAT_FONT_SIZE);
        },
    );
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events: vec![
                Event::Text("cancelled".to_string()),
                Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
            ],
            ..RawInput::default()
        },
        |ui| {
            draw_chat_hud(ui.ctx(), t0, DEFAULT_CHAT_FONT_SIZE);
        },
    );
    assert!(
        !CHAT_INPUT_OPEN.load(Ordering::Acquire),
        "Escape must cancel and close quick-chat input"
    );
    assert_eq!(
        SENT_MESSAGES.get().unwrap().lock().unwrap().len(),
        1,
        "Escape must not invoke ChatSendFn"
    );

    // Verify recent chat line fade curve: 1.0 at <=6s, 0.5 at 7s, 0.0 at >=8s.
    let mut local_hud = ChatHudState::default();
    local_hud.push_line("Host".to_string(), "Ready!".to_string(), t0);
    assert_eq!(chat_line_alpha(t0, t0 + Duration::from_secs(5)), 1.0);
    assert!((chat_line_alpha(t0, t0 + Duration::from_secs(7)) - 0.5).abs() < 1e-3);
    assert_eq!(chat_line_alpha(t0, t0 + Duration::from_secs(8)), 0.0);
    assert!(local_hud.has_visible_lines(t0 + Duration::from_secs(7)));
    assert!(!local_hud.has_visible_lines(t0 + Duration::from_secs(9)));

    // Clean up shared flag so sibling tests remain isolated.
    host_api::set_shared_flag_str(FLAG_MP_CONNECTED, 0);
    CHAT_SINK_FN.store(0, Ordering::Release);
}

#[test]
fn chat_action_commands_parse_format_and_render() {
    assert_eq!(parse_chat_action("/me waves"), Some("waves"));
    assert_eq!(
        parse_chat_action("  /ME   opens the airlock  "),
        Some("opens the airlock")
    );
    assert_eq!(parse_chat_action("*waves"), Some("waves"));
    assert_eq!(parse_chat_action("*waves*"), Some("waves"));
    assert_eq!(
        parse_chat_action("* opens the door *"),
        Some("opens the door")
    );
    assert_eq!(parse_chat_action("/me   "), None);
    assert_eq!(parse_chat_action("*"), None);
    assert_eq!(parse_chat_action("**"), None);
    assert_eq!(parse_chat_action("normal message"), None);
    assert_eq!(parse_chat_action("/meow"), None);

    assert_eq!(format_chat_action("Mina", "waves"), "* Mina waves");
    assert_eq!(format_chat_action("", "nods"), "* nods");

    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);
    let t0 = Instant::now();
    let mut hud = ChatHudState::default();
    hud.push_line("Host".to_string(), "Heading to lab B2".to_string(), t0);
    hud.push_line("Mina".to_string(), "/me waves".to_string(), t0);
    hud.push_line("Kai".to_string(), "*opens the door*".to_string(), t0);
    hud.input_open = true;

    let mut run_chat = || {
        ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                ..RawInput::default()
            },
            |ui| {
                let _ = draw_chat_hud_with_state(ui.ctx(), &mut hud, t0, DEFAULT_CHAT_FONT_SIZE);
            },
        )
    };
    let _ = run_chat();
    let out = run_chat();
    assert!(find_text_rect_in_shapes(&out.shapes, "[Host]").is_some());
    assert!(find_text_rect_in_shapes(&out.shapes, "* Mina waves").is_some());
    assert!(find_text_rect_in_shapes(&out.shapes, "* Kai opens the door").is_some());
}

#[test]
fn rp_chat_line_classification_and_preformatted_empty_sender_rendering() {
    let ooc = classify_chat_line("", "[OOC] Sandy: (( brb 2 мин ))");
    assert_eq!(ooc.style, ChatLineStyle::Ooc);
    assert_eq!(ooc.style.rgb(), (138, 168, 214));
    assert_eq!(ooc.badge, None);
    assert_eq!(ooc.body, "[OOC] Sandy: (( brb 2 мин ))");

    let do_line = classify_chat_line("", "* The lock clicks open. (( Alice ))");
    assert_eq!(do_line.style, ChatLineStyle::DoNarrator);
    assert_eq!(do_line.style.rgb(), ChatLineStyle::Emote.rgb());
    assert_eq!(do_line.style.rgb(), (198, 168, 232));
    assert_eq!(do_line.badge, None);
    assert_eq!(do_line.body, "* The lock clicks open. (( Alice ))");

    let legacy_do_line = classify_chat_line("", "** The ventilation hums softly (( Sandy ))");
    assert_eq!(legacy_do_line.style, ChatLineStyle::DoNarrator);
    assert_eq!(legacy_do_line.style.rgb(), (198, 168, 232));
    assert_eq!(legacy_do_line.badge, None);

    let emote = classify_chat_line("", "* Sandy rolls 73/100");
    assert_eq!(emote.style, ChatLineStyle::Emote);
    assert_eq!(emote.style.rgb(), (198, 168, 232));
    assert_eq!(emote.badge, None);
    assert_eq!(emote.body, "* Sandy rolls 73/100");

    let me_emote = classify_chat_line("", "* Alice stretches her arms");
    assert_eq!(me_emote.style, ChatLineStyle::Emote);
    assert_eq!(me_emote.style.rgb(), (198, 168, 232));
    assert_eq!(me_emote.badge, None);

    let whisper = classify_chat_line("", "Virginia whispers: Quiet, the drone is close...");
    assert_eq!(whisper.style, ChatLineStyle::Whisper);
    assert_eq!(whisper.style.rgb(), (138, 144, 156));
    assert_eq!(whisper.badge, None);

    let gagged_whisper = classify_chat_line("", "Virginia mumbles quietly: Mmmf...");
    assert_eq!(gagged_whisper.style, ChatLineStyle::Whisper);
    assert_eq!(gagged_whisper.style.rgb(), (138, 144, 156));
    assert_eq!(gagged_whisper.badge, None);

    let shout = classify_chat_line("", "Sandy shouts: Осторожно!");
    assert_eq!(shout.style, ChatLineStyle::Shout);
    assert_eq!(shout.style.rgb(), (248, 196, 118));
    assert_eq!(shout.badge, None);

    let muffled_shout = classify_chat_line("", "Sandy yells muffledly: Мммфгх!");
    assert_eq!(muffled_shout.style, ChatLineStyle::Shout);
    assert_eq!(muffled_shout.badge, None);

    let says = classify_chat_line("", "Sandy says: Привет!");
    assert_eq!(says.style, ChatLineStyle::Speech);
    assert_eq!(says.style.rgb(), (236, 238, 242));
    assert_eq!(says.badge, None);

    let mumbles = classify_chat_line("", "Sandy mumbles: Мммф ммм!");
    assert_eq!(mumbles.style, ChatLineStyle::Speech);
    assert_eq!(mumbles.badge, None);

    let sys_badge = classify_chat_line("System", "Connected to room");
    assert_eq!(sys_badge.style, ChatLineStyle::System);
    assert_eq!(sys_badge.style.rgb(), (160, 210, 160));
    assert_eq!(sys_badge.badge.as_deref(), Some("System"));

    let sys_prefixed = classify_chat_line("", "[System] Commands: /o, /me, /do, /w, /s, /roll");
    assert_eq!(sys_prefixed.style, ChatLineStyle::System);
    assert_eq!(sys_prefixed.badge, None);

    let legacy = classify_chat_line("Host", "Plain message");
    assert_eq!(legacy.style, ChatLineStyle::Speech);
    assert_eq!(legacy.badge.as_deref(), Some("Host"));
    assert_eq!(legacy.body, "Plain message");

    // Verify pre-formatted empty-sender RP lines render without prepending empty "[]" badge.
    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);
    let t0 = Instant::now();
    let mut hud = ChatHudState::default();
    hud.push_line(String::new(), "Sandy says: Hello!".to_string(), t0);
    hud.push_line(String::new(), "[OOC] Sandy: (( brb ))".to_string(), t0);
    hud.push_line(
        String::new(),
        "* The door hisses (( Virginia ))".to_string(),
        t0,
    );
    hud.input_open = true;

    let mut run = || {
        ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                ..RawInput::default()
            },
            |ui| {
                let _ = draw_chat_hud_with_state(ui.ctx(), &mut hud, t0, DEFAULT_CHAT_FONT_SIZE);
            },
        )
    };
    let _ = run();
    let out = run();
    assert!(find_text_rect_in_shapes(&out.shapes, "Sandy says: Hello!").is_some());
    assert!(find_text_rect_in_shapes(&out.shapes, "[OOC] Sandy: (( brb ))").is_some());
    assert!(find_text_rect_in_shapes(&out.shapes, "* The door hisses (( Virginia ))").is_some());
    assert!(
        find_text_rect_in_shapes(&out.shapes, "[]").is_none(),
        "empty sender must never render an empty [] badge"
    );
}

#[test]
fn raw_input_keyboard_gate_tracks_overlay_focus_and_quick_chat_escape() {
    let _gate_guard = INPUT_GATE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    OVERLAY_VISIBLE.store(false, Ordering::Release);
    OVERLAY_WANTS_KEYBOARD.store(false, Ordering::Release);
    close_quick_chat_input();
    input_queue().lock().unwrap().clear();

    // Baseline: neither chat nor focused overlay text box -> keyboard Raw Input flows to Unity.
    assert!(!should_block_game_keyboard_input());
    assert!(!should_swallow_raw_input_type(RIM_TYPEKEYBOARD.0));
    assert!(!should_swallow_raw_input_type(RIM_TYPEMOUSE.0));
    assert!(!cursor::is_input_actions_blocked());

    // Stale OVERLAY_WANTS_KEYBOARD while overlay is hidden must NOT block game input.
    OVERLAY_WANTS_KEYBOARD.store(true, Ordering::Release);
    sync_input_actions_blocked();
    assert!(!should_block_game_keyboard_input());
    assert!(!cursor::is_input_actions_blocked());

    // Visible F9 overlay with focused text box blocks keyboard Raw Input + actions, NOT mouse/HID.
    OVERLAY_VISIBLE.store(true, Ordering::Release);
    sync_input_actions_blocked();
    assert!(should_block_game_keyboard_input());
    assert!(should_swallow_raw_input_type(RIM_TYPEKEYBOARD.0));
    assert!(!should_swallow_raw_input_type(RIM_TYPEMOUSE.0));
    assert!(!should_swallow_raw_input_type(RIM_TYPEHID.0));
    assert!(cursor::is_input_actions_blocked());

    // Closing F9 overlay clears the gate cleanly.
    OVERLAY_VISIBLE.store(false, Ordering::Release);
    OVERLAY_WANTS_KEYBOARD.store(false, Ordering::Release);
    sync_input_actions_blocked();
    assert!(!should_block_game_keyboard_input());
    assert!(!cursor::is_input_actions_blocked());

    // Quick Chat open blocks keyboard Raw Input + actions, and consumes Escape without leaking.
    unsafe extern "C" fn noop_send(_text: *const c_char, _ud: *mut c_void) {}
    host_api::set_shared_flag_str(FLAG_MP_CONNECTED, 1);
    unsafe {
        register_chat_sink(noop_send, core::ptr::null_mut());
    }
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_KEYDOWN,
        WPARAM(VK_T as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    assert!(should_block_game_keyboard_input());
    assert!(should_swallow_raw_input_type(RIM_TYPEKEYBOARD.0));
    assert!(!should_swallow_raw_input_type(RIM_TYPEMOUSE.0));
    assert!(cursor::is_input_actions_blocked());

    // Pressing Escape while chat is open must be consumed (returns true) and queued for egui.
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_KEYDOWN,
        WPARAM(VK_ESCAPE.0 as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    let events = core::mem::take(&mut *input_queue().lock().unwrap());
    assert!(events.iter().any(|e| matches!(
        e,
        Event::Key {
            key: Key::Escape,
            pressed: true,
            ..
        }
    )));

    // Render frame with queued Escape closes chat and unblocks Unity input actions.
    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events,
            ..RawInput::default()
        },
        |ui| {
            draw_chat_hud(ui.ctx(), Instant::now(), DEFAULT_CHAT_FONT_SIZE);
        },
    );
    assert!(!CHAT_INPUT_OPEN.load(Ordering::Acquire));
    assert!(!should_block_game_keyboard_input());
    assert!(!cursor::is_input_actions_blocked());

    host_api::set_shared_flag_str(FLAG_MP_CONNECTED, 0);
    CHAT_SINK_FN.store(0, Ordering::Release);
}

#[test]
fn cyrillic_quick_chat_russian_layout_t_swallow_first_frame_capture_and_utf16_surrogates() {
    let _gate_guard = INPUT_GATE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    static CYRILLIC_SENT: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    unsafe extern "C" fn capture_utf8_send(text: *const c_char, _ud: *mut c_void) {
        unsafe {
            let s = CStr::from_ptr(text).to_string_lossy().into_owned();
            CYRILLIC_SENT
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .unwrap()
                .push(s);
        }
    }

    // 1. Unit-test UTF-16 decoder: ASCII, full Cyrillic, control filtering, and surrogate pairs.
    let dec = Utf16CharDecoder::new();
    assert_eq!(dec.decode_unit('П' as u16), Some('П'));
    assert_eq!(dec.decode_unit('ё' as u16), Some('ё'));
    assert_eq!(dec.decode_unit(0x0008), None); // Backspace control char filtered
    assert_eq!(dec.decode_unit(0x000D), None); // Enter control char filtered
    assert_eq!(dec.decode_unit(0xDC00), None); // Orphan low surrogate ignored
    assert_eq!(dec.decode_unit(0xD83D), None); // High surrogate for U+1F600
    assert_eq!(dec.decode_unit(0xDE00), Some('😀')); // Completing low surrogate
    assert_eq!(dec.decode_unit(0xD83D), None); // High surrogate superseded by BMP Cyrillic
    assert_eq!(dec.decode_unit('Я' as u16), Some('Я'));

    // 2. End-to-end Russian keyboard layout quick-chat flow:
    // Physical VK_T sends WM_CHAR('е') (U+0435), which must be swallowed, followed by Cyrillic
    // text typed immediately before Frame 1, plus Backspace editing and Enter submission.
    CHAT_INPUT_OPEN.store(false, Ordering::Release);
    CHAT_JUST_OPENED.store(false, Ordering::Release);
    SWALLOW_NEXT_T_CHAR.store(false, Ordering::Release);
    input_queue().lock().unwrap().clear();
    chat_hud().lock().unwrap().clear_lines();
    chat_hud().lock().unwrap().input_buf.clear();
    CYRILLIC_SENT
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .clear();

    host_api::set_shared_flag_str(FLAG_MP_CONNECTED, 1);
    unsafe {
        register_chat_sink(capture_utf8_send, core::ptr::null_mut());
    }

    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_KEYDOWN,
        WPARAM(VK_T as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    // Russian layout emits 'е' (U+0435) for physical T key; must be swallowed cleanly.
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_CHAR,
        WPARAM('е' as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));
    assert!(
        input_queue().lock().unwrap().is_empty(),
        "opening physical T key under Russian layout must swallow 'е'"
    );

    // Type Cyrillic "Привет Ёж" + Backspace (deleting 'ж') immediately before Frame 1 renders.
    for ch in "Привет Ёж".chars() {
        assert!(handle_quick_chat_key_msg(
            HWND::default(),
            WM_CHAR,
            WPARAM(ch as usize),
            LPARAM(0),
            Modifiers::NONE,
        ));
    }
    assert!(handle_quick_chat_key_msg(
        HWND::default(),
        WM_KEYDOWN,
        WPARAM(VK_BACK.0 as usize),
        LPARAM(0),
        Modifiers::NONE,
    ));

    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);
    let t0 = Instant::now();

    // Frame 1: pre-focused TextEdit captures ALL first-frame Cyrillic input + Backspace cleanly.
    let frame1_events = core::mem::take(&mut *input_queue().lock().unwrap());
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events: frame1_events,
            ..RawInput::default()
        },
        |ui| {
            draw_chat_hud(ui.ctx(), t0, DEFAULT_CHAT_FONT_SIZE);
        },
    );

    // Frame 2: Submit with Enter.
    let _ = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events: vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..RawInput::default()
        },
        |ui| {
            draw_chat_hud(ui.ctx(), t0, DEFAULT_CHAT_FONT_SIZE);
        },
    );

    assert!(!CHAT_INPUT_OPEN.load(Ordering::Acquire));
    let sent = CYRILLIC_SENT.get().unwrap().lock().unwrap().clone();
    assert_eq!(sent, vec!["Привет Ё".to_string()]);

    host_api::set_shared_flag_str(FLAG_MP_CONNECTED, 0);
    CHAT_SINK_FN.store(0, Ordering::Release);
}

#[test]
fn overlay_fonts_provide_cyrillic_glyphs_in_proportional_and_monospace_with_graceful_fallback() {
    // Missing font paths must fall back gracefully to stock egui fonts without panicking.
    let missing_defs = build_overlay_font_definitions(
        &[r"Z:\nonexistent_font_prop.ttf"],
        &[r"Z:\nonexistent_font_mono.ttf"],
    );
    assert!(
        missing_defs
            .families
            .contains_key(&egui::FontFamily::Proportional)
    );
    assert!(
        missing_defs
            .families
            .contains_key(&egui::FontFamily::Monospace)
    );
    assert!(
        !missing_defs
            .font_data
            .contains_key(PROPORTIONAL_FALLBACK_FONT_NAME)
    );
    assert!(
        !missing_defs
            .font_data
            .contains_key(MONOSPACE_FALLBACK_FONT_NAME)
    );

    // Standard Windows system fonts must register Cyrillic fallbacks into both families.
    let win_defs =
        build_overlay_font_definitions(PROPORTIONAL_FONT_CANDIDATES, MONOSPACE_FONT_CANDIDATES);
    assert!(
        win_defs
            .font_data
            .contains_key(PROPORTIONAL_FALLBACK_FONT_NAME),
        "Windows proportional Cyrillic fallback font must be loaded"
    );
    assert!(
        win_defs
            .font_data
            .contains_key(MONOSPACE_FALLBACK_FONT_NAME),
        "Windows monospace Cyrillic fallback font must be loaded"
    );
    assert!(
        win_defs.families[&egui::FontFamily::Proportional]
            .iter()
            .any(|f| f == PROPORTIONAL_FALLBACK_FONT_NAME)
    );
    assert!(
        win_defs.families[&egui::FontFamily::Monospace]
            .iter()
            .any(|f| f == MONOSPACE_FALLBACK_FONT_NAME)
    );

    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);

    let mut prop_has_cyrillic = false;
    let mut mono_has_cyrillic = false;
    let out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..RawInput::default()
        },
        |ui| {
            let cyrillic_sample =
                "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдеёжзийклмнопрстуфхцчшщъыьэюя";
            ui.fonts_mut(|f| {
                let prop_id = egui::FontId::proportional(14.0);
                let mono_id = egui::FontId::monospace(12.0);
                let prop_galley =
                    f.layout_no_wrap(cyrillic_sample.to_string(), prop_id, Color32::WHITE);
                let mono_galley =
                    f.layout_no_wrap(cyrillic_sample.to_string(), mono_id, Color32::WHITE);
                // Every Cyrillic glyph must resolve to a real non-replacement glyph (not tofu □).
                prop_has_cyrillic = prop_galley.rows.iter().all(|r| {
                    r.glyphs
                        .iter()
                        .all(|g| g.chr != '□' && g.chr != '\u{FFFD}' && g.advance_width > 0.0)
                }) && prop_galley.rect.width() > 200.0;
                mono_has_cyrillic = mono_galley.rows.iter().all(|r| {
                    r.glyphs
                        .iter()
                        .all(|g| g.chr != '□' && g.chr != '\u{FFFD}' && g.advance_width > 0.0)
                }) && mono_galley.rect.width() > 200.0;
            });
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label("Привет мир — цццв");
                ui.label(egui::RichText::new("Лог: Ёжик").monospace());
            });
        },
    );

    assert!(
        prop_has_cyrillic,
        "Proportional font stack must render all Cyrillic letters without missing glyphs"
    );
    assert!(
        mono_has_cyrillic,
        "Monospace font stack must render all Cyrillic letters without missing glyphs"
    );
    assert!(find_text_rect_in_shapes(&out.shapes, "Привет мир — цццв").is_some());
    assert!(find_text_rect_in_shapes(&out.shapes, "Лог: Ёжик").is_some());
}

#[test]
fn autotest_overlay_cmd_opens_and_closes_overlay_via_real_hotkey_path() {
    let _gate_guard = INPUT_GATE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    // Start from clean closed state.
    crate::overlay::set_overlay_visible_from_hotkey(false);
    host_api::set_shared_flag_str(crate::overlay::FLAG_AUTOTEST_OVERLAY_CMD, 0);
    host_api::set_shared_flag_str(crate::overlay::FLAG_AUTOTEST_SPAWNER_TAB_ACTIVE, 0);

    // Command 1: open overlay + schedule Spawner tab selection.
    host_api::set_shared_flag_str(
        crate::overlay::FLAG_AUTOTEST_OVERLAY_CMD,
        crate::overlay::AUTOTEST_CMD_OPEN_SPAWNER,
    );
    crate::overlay::poll_autotest_overlay_cmd();
    assert_eq!(
        host_api::get_shared_flag_str(crate::overlay::FLAG_AUTOTEST_OVERLAY_CMD),
        0
    );
    assert!(OVERLAY_VISIBLE.load(Ordering::Acquire));
    assert!(cursor::is_cursor_forced());
    assert_eq!(
        host_api::get_shared_flag_str(crate::overlay::FLAG_AUTOTEST_OVERLAY_VISIBLE),
        1
    );

    // Command 2: close overlay via exact F9 close path (restores cursor + clears flags).
    host_api::set_shared_flag_str(crate::overlay::FLAG_AUTOTEST_SPAWNER_TAB_ACTIVE, 1);
    host_api::set_shared_flag_str(
        crate::overlay::FLAG_AUTOTEST_OVERLAY_CMD,
        crate::overlay::AUTOTEST_CMD_CLOSE_OVERLAY,
    );
    crate::overlay::poll_autotest_overlay_cmd();
    assert_eq!(
        host_api::get_shared_flag_str(crate::overlay::FLAG_AUTOTEST_OVERLAY_CMD),
        0
    );
    assert!(!OVERLAY_VISIBLE.load(Ordering::Acquire));
    assert!(!cursor::is_cursor_forced());
    assert!(!cursor::is_input_actions_blocked());
    assert_eq!(
        host_api::get_shared_flag_str(crate::overlay::FLAG_AUTOTEST_OVERLAY_VISIBLE),
        0
    );
    assert_eq!(
        host_api::get_shared_flag_str(crate::overlay::FLAG_AUTOTEST_SPAWNER_TAB_ACTIVE),
        0
    );
}

#[test]
fn overlay_shutdown_switches_present_detour_to_passthrough_without_reinit() {
    let _gate_guard = INPUT_GATE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    assert!(crate::overlay::should_run_overlay_present_work(false));
    assert!(!crate::overlay::should_run_overlay_present_work(true));

    crate::overlay::OVERLAY_VISIBLE.store(true, Ordering::Release);
    crate::overlay::OVERLAY_WANTS_POINTER.store(true, Ordering::Relaxed);
    crate::overlay::OVERLAY_WANTS_KEYBOARD.store(true, Ordering::Release);

    crate::overlay::shutdown();

    assert!(!crate::overlay::should_run_overlay_present_work(
        crate::overlay::OVERLAY_SHUTTING_DOWN.load(Ordering::Acquire)
    ));
    assert!(!crate::overlay::OVERLAY_VISIBLE.load(Ordering::Acquire));
    assert!(!crate::overlay::OVERLAY_WANTS_POINTER.load(Ordering::Relaxed));
    assert!(!crate::overlay::OVERLAY_WANTS_KEYBOARD.load(Ordering::Acquire));

    // Restore clean non-shutdown state for subsequent tests.
    crate::overlay::OVERLAY_SHUTTING_DOWN.store(false, Ordering::Release);
}
