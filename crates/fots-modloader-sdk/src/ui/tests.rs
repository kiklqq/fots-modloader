use super::*;
use core::ffi::CStr;
use fots_modloader_abi::{UiChildFn, UiColumnFn};
use std::cell::RefCell;

#[derive(Default)]
struct MockUiRecorder {
    events: Vec<String>,
    next_text_edit: Option<Vec<u8>>,
    next_combo_idx: Option<usize>,
    collapse_open: bool,
}

unsafe fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return "<null>".to_string();
    }
    unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
}

unsafe fn rec<'a>(ui: *mut c_void) -> &'a RefCell<MockUiRecorder> {
    unsafe { &*(ui as *const RefCell<MockUiRecorder>) }
}

unsafe extern "C" fn mock_heading(ui: *mut c_void, text: *const c_char) {
    let t = unsafe { read_cstr(text) };
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("heading:{t}"));
}

unsafe extern "C" fn mock_label(ui: *mut c_void, text: *const c_char) {
    let t = unsafe { read_cstr(text) };
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("label:{t}"));
}

unsafe extern "C" fn mock_colored_label(ui: *mut c_void, r: u8, g: u8, b: u8, text: *const c_char) {
    let t = unsafe { read_cstr(text) };
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("colored:{r},{g},{b}:{t}"));
}

unsafe extern "C" fn mock_separator(ui: *mut c_void) {
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push("sep".to_string());
}

unsafe extern "C" fn mock_button(ui: *mut c_void, text: *const c_char) -> u8 {
    let t = unsafe { read_cstr(text) };
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("btn:{t}"));
    1
}

unsafe extern "C" fn mock_checkbox(ui: *mut c_void, text: *const c_char, value: *mut u8) -> u8 {
    let t = unsafe { read_cstr(text) };
    unsafe {
        *value = u8::from(*value == 0);
        rec(ui)
            .borrow_mut()
            .events
            .push(format!("chk:{t}:{}", *value));
    }
    1
}

unsafe extern "C" fn mock_slider_f32(
    ui: *mut c_void,
    label: *const c_char,
    value: *mut f32,
    min: f32,
    max: f32,
) -> u8 {
    let l = unsafe { read_cstr(label) };
    unsafe {
        *value = max;
        rec(ui)
            .borrow_mut()
            .events
            .push(format!("f32:{l}:{min}..={max}"));
    }
    1
}

unsafe extern "C" fn mock_slider_i32(
    ui: *mut c_void,
    label: *const c_char,
    value: *mut i32,
    min: i32,
    max: i32,
) -> u8 {
    let l = unsafe { read_cstr(label) };
    unsafe {
        *value = min;
        rec(ui)
            .borrow_mut()
            .events
            .push(format!("i32:{l}:{min}..={max}"));
    }
    1
}

unsafe extern "C" fn mock_text_input(
    ui: *mut c_void,
    label: *const c_char,
    buf: *mut u8,
    buf_cap: usize,
    len_out: *mut usize,
) -> u8 {
    let l = unsafe { read_cstr(label) };
    let replacement = unsafe { rec(ui) }.borrow_mut().next_text_edit.take();
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("text:{l}:cap={buf_cap}"));
    if let Some(bytes) = replacement {
        let copy_len = bytes.len().min(buf_cap);
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, copy_len);
            *len_out = copy_len;
        }
        return 1;
    }
    0
}

unsafe extern "C" fn mock_sparkline(
    ui: *mut c_void,
    _samples: *const f32,
    count: usize,
    max_y: f32,
    height: f32,
) {
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("spark:{count}:{max_y}:{height}"));
}

unsafe extern "C" fn mock_progress_bar(ui: *mut c_void, fraction: f32, overlay: *const c_char) {
    let ov = unsafe { read_cstr(overlay) };
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("prog:{fraction:.2}:{ov}"));
}

unsafe extern "C" fn mock_horizontal_begin(ui: *mut c_void, cb: UiChildFn, ud: *mut c_void) {
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push("h_begin".to_string());
    unsafe { cb(ui, &MOCK_UI_API, ud) };
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push("h_end".to_string());
}

unsafe extern "C" fn mock_collapsing(
    ui: *mut c_void,
    title: *const c_char,
    default_open: u8,
    cb: UiChildFn,
    ud: *mut c_void,
) {
    let t = unsafe { read_cstr(title) };
    let open = unsafe { rec(ui) }.borrow().collapse_open;
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("col:{t}:{default_open}:{open}"));
    if open {
        unsafe { cb(ui, &MOCK_UI_API, ud) };
    }
}

unsafe extern "C" fn mock_gpu_ms() -> f32 {
    3.25
}

unsafe extern "C" fn mock_present_ms() -> f32 {
    8.5
}

unsafe extern "C" fn mock_selectable_tab(ui: *mut c_void, text: *const c_char, selected: u8) -> u8 {
    let t = unsafe { read_cstr(text) };
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("tab:{t}:{selected}"));
    1
}

unsafe extern "C" fn mock_combo_box(
    ui: *mut c_void,
    label: *const c_char,
    items: *const *const c_char,
    count: usize,
    selected: *mut usize,
) -> u8 {
    let l = unsafe { read_cstr(label) };
    let mut names = Vec::new();
    for i in 0..count {
        let p = unsafe { *items.add(i) };
        names.push(unsafe { read_cstr(p) });
    }
    let next = unsafe { rec(ui) }.borrow_mut().next_combo_idx.take();
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push(format!("combo:{l}:[{}]", names.join(",")));
    if let Some(idx) = next {
        unsafe { *selected = idx };
        1
    } else {
        0
    }
}

unsafe extern "C" fn mock_draw_native_texture(
    ui: *mut c_void,
    srv_ptr: *mut c_void,
    w: f32,
    h: f32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
) {
    unsafe { rec(ui) }.borrow_mut().events.push(format!(
        "tex:0x{:X}:{w}x{h}:{u0},{v0},{u1},{v1}",
        srv_ptr as usize
    ));
}

unsafe extern "C" fn mock_columns(ui: *mut c_void, count: usize, cb: UiColumnFn, ud: *mut c_void) {
    for idx in 0..count {
        unsafe { cb(ui, &MOCK_UI_API, idx, ud) };
    }
}

unsafe extern "C" fn mock_card_begin(ui: *mut c_void, cb: UiChildFn, ud: *mut c_void) {
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push("card_begin".to_string());
    unsafe { cb(ui, &MOCK_UI_API, ud) };
    unsafe { rec(ui) }
        .borrow_mut()
        .events
        .push("card_end".to_string());
}

static MOCK_UI_API: UiApi = UiApi {
    heading: mock_heading,
    label: mock_label,
    colored_label: mock_colored_label,
    separator: mock_separator,
    button: mock_button,
    checkbox: mock_checkbox,
    slider_f32: mock_slider_f32,
    slider_i32: mock_slider_i32,
    text_input: mock_text_input,
    sparkline: mock_sparkline,
    progress_bar: mock_progress_bar,
    horizontal_begin: mock_horizontal_begin,
    collapsing: mock_collapsing,
    gpu_frame_ms: mock_gpu_ms,
    present_frame_ms: mock_present_ms,
    selectable_tab: mock_selectable_tab,
    combo_box: mock_combo_box,
    draw_native_texture: mock_draw_native_texture,
    columns: mock_columns,
    card_begin: mock_card_begin,
};

#[test]
fn ui_wrappers_cover_all_20_widgets_and_containers() {
    let recorder = RefCell::new(MockUiRecorder {
        collapse_open: true,
        next_combo_idx: Some(2),
        ..MockUiRecorder::default()
    });
    let raw = (&raw const recorder) as *mut c_void;
    let mut ui = unsafe { Ui::from_raw(raw, &MOCK_UI_API) };

    ui.heading("Title\0clean");
    ui.label("Body");
    ui.colored_label(Color32::AMBER, "Warn");
    ui.separator();
    assert!(ui.button("Go"));
    assert!(ui.button_id("Join", "room_7"));
    assert!(ui.selectable_tab("TabA", true));

    let mut checked = false;
    assert!(ui.checkbox("Flag", &mut checked));
    assert!(checked);

    let atomic_flag = AtomicBool::new(true);
    assert!(ui.atomic_checkbox("Atomic", &atomic_flag));
    assert!(!atomic_flag.load(Ordering::Acquire));

    let mut fval = 1.0f32;
    assert!(ui.slider_f32("Speed", &mut fval, 0.5..=2.5));
    assert_eq!(fval, 2.5);

    let mut ival = 10i32;
    assert!(ui.slider_i32("Count", &mut ival, 1..=20));
    assert_eq!(ival, 1);

    let mut sel = 0usize;
    assert!(ui.combo_box("Mode", &mut sel, &["Low", "Med", "High"]));
    assert_eq!(sel, 2);

    ui.sparkline(&[1.0, 2.0, 3.0], Some(16.0), 40.0);
    ui.progress_bar(0.5, Some("50%"));
    ui.progress_bar(0.25, None);

    let tex = NativeTexture::from_raw_parts(0x1234, [0.0, 1.0, 1.0, 0.0]);
    ui.native_texture(tex, (64.0, 64.0));
    ui.native_texture(None, (32.0, 32.0));
    assert_eq!(ui.gpu_frame_ms(), 3.25);
    assert_eq!(ui.present_frame_ms(), 8.5);

    let h_out = ui.horizontal(|u| {
        u.label("inside_h");
        99
    });
    assert_eq!(h_out, Some(99));

    let c_out = ui.collapsing("Details", true, |u| {
        u.label("inside_col");
        "ok"
    });
    assert_eq!(c_out, Some("ok"));

    let mut cols_seen = Vec::new();
    ui.columns(3, |idx, u| {
        cols_seen.push(idx);
        u.label(&format!("c{idx}"));
    });
    assert_eq!(cols_seen, vec![0, 1, 2]);

    let card_out = ui.card(|u| {
        u.label("inside_card");
        7
    });
    assert_eq!(card_out, Some(7));

    let events = recorder.borrow().events.clone();
    assert!(events.contains(&"heading:Title clean".to_string()));
    assert!(events.contains(&"btn:Join##room_7".to_string()));
    assert!(events.contains(&"combo:Mode:[Low,Med,High]".to_string()));
    assert!(events.contains(&"tex:0x1234:64x64:0,1,1,0".to_string()));
    assert!(events.contains(&"tex:0x0:32x32:0,0,1,1".to_string()));
    assert!(events.contains(&"prog:0.25:<null>".to_string()));
}

#[test]
fn text_edit_handles_cyrillic_utf8_truncation_and_long_heap_fallback() {
    // 1. Mid-character Cyrillic truncation in stack buffer must back off to valid char boundary.
    let mut partial_cyrillic = "Привет".as_bytes().to_vec();
    partial_cyrillic.pop(); // cut the 2-byte UTF-8 sequence for 'т' in half!
    let recorder = RefCell::new(MockUiRecorder {
        next_text_edit: Some(partial_cyrillic),
        ..MockUiRecorder::default()
    });
    let raw = (&raw const recorder) as *mut c_void;
    let mut ui = unsafe { Ui::from_raw(raw, &MOCK_UI_API) };

    let mut text = String::from("old");
    assert!(ui.text_edit("Search", &mut text));
    assert_eq!(text, "Приве");

    // 2. Long string (> 384 bytes) exercises heap buffer fallback cleanly.
    let long_input = "A".repeat(600);
    let long_reply = "B".repeat(650);
    recorder.borrow_mut().next_text_edit = Some(long_reply.as_bytes().to_vec());
    let mut big = long_input;
    assert!(ui.text_edit("Long", &mut big));
    assert_eq!(big, long_reply);
}

#[test]
fn container_closures_catch_panics_without_unwinding_across_ffi() {
    let recorder = RefCell::new(MockUiRecorder {
        collapse_open: true,
        ..MockUiRecorder::default()
    });
    let raw = (&raw const recorder) as *mut c_void;
    let mut ui = unsafe { Ui::from_raw(raw, &MOCK_UI_API) };

    let out: Option<i32> = ui.card(|_| {
        panic!("synthetic UI panic");
    });
    assert_eq!(out, None);

    let out_h: Option<i32> = ui.horizontal(|_| {
        panic!("synthetic horizontal panic");
    });
    assert_eq!(out_h, None);
}
