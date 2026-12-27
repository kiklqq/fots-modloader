//! Safe headless [`MockUi`] test harness for unit-testing [`crate::ui::Ui`] rendering code
//! inside `#![forbid(unsafe_code)]` mod crates without raw `UiApi` mocks.

use crate::ui::Ui;
use core::ffi::{CStr, c_char, c_void};
use fots_modloader_abi::{UiApi, UiChildFn, UiColumnFn};

/// Recorded widgets and simulated clicks for headless [`Ui`] unit tests.
#[derive(Debug, Default, Clone)]
pub struct MockUi {
    click_button: Option<String>,
    pub headings: Vec<String>,
    pub labels: Vec<String>,
    pub buttons: Vec<String>,
    pub separators: usize,
}

impl MockUi {
    /// Create an empty headless [`MockUi`] recorder with no simulated clicks.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Configure a single button label that should report clicked (`true`) during [`Self::render`].
    #[inline]
    pub fn click_button(mut self, label: impl Into<String>) -> Self {
        self.click_button = Some(label.into());
        self
    }

    /// Invoke `draw` against a live safe [`Ui`] backed by this recorder and return `draw`'s result.
    pub fn render<R>(&mut self, draw: impl FnOnce(&mut Ui<'_>) -> R) -> R {
        let ptr = (self as *mut Self).cast::<c_void>();
        let mut ui = unsafe { Ui::from_raw(ptr, &MOCK_UI_API) };
        draw(&mut ui)
    }
}

unsafe fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
    }
}

unsafe extern "C" fn mock_heading(ui: *mut c_void, text: *const c_char) {
    let state = unsafe { &mut *(ui as *mut MockUi) };
    state.headings.push(unsafe { read_cstr(text) });
}

unsafe extern "C" fn mock_label(ui: *mut c_void, text: *const c_char) {
    let state = unsafe { &mut *(ui as *mut MockUi) };
    state.labels.push(unsafe { read_cstr(text) });
}

unsafe extern "C" fn mock_colored_label(
    ui: *mut c_void,
    _r: u8,
    _g: u8,
    _b: u8,
    text: *const c_char,
) {
    let state = unsafe { &mut *(ui as *mut MockUi) };
    state.labels.push(unsafe { read_cstr(text) });
}

unsafe extern "C" fn mock_separator(ui: *mut c_void) {
    let state = unsafe { &mut *(ui as *mut MockUi) };
    state.separators += 1;
}

unsafe extern "C" fn mock_button(ui: *mut c_void, text: *const c_char) -> u8 {
    let state = unsafe { &mut *(ui as *mut MockUi) };
    let label = unsafe { read_cstr(text) };
    let clicked = state.click_button.as_deref() == Some(label.as_str());
    state.buttons.push(label);
    u8::from(clicked)
}

unsafe extern "C" fn mock_checkbox(_: *mut c_void, _: *const c_char, _: *mut u8) -> u8 {
    0
}
unsafe extern "C" fn mock_slider_f32(
    _: *mut c_void,
    _: *const c_char,
    _: *mut f32,
    _: f32,
    _: f32,
) -> u8 {
    0
}
unsafe extern "C" fn mock_slider_i32(
    _: *mut c_void,
    _: *const c_char,
    _: *mut i32,
    _: i32,
    _: i32,
) -> u8 {
    0
}
unsafe extern "C" fn mock_text_input(
    _: *mut c_void,
    _: *const c_char,
    _: *mut u8,
    _: usize,
    _: *mut usize,
) -> u8 {
    0
}
unsafe extern "C" fn mock_sparkline(_: *mut c_void, _: *const f32, _: usize, _: f32, _: f32) {}
unsafe extern "C" fn mock_progress_bar(_: *mut c_void, _: f32, _: *const c_char) {}

unsafe extern "C" fn mock_horizontal_begin(ui: *mut c_void, cb: UiChildFn, ud: *mut c_void) {
    unsafe { cb(ui, &MOCK_UI_API, ud) };
}

unsafe extern "C" fn mock_collapsing(
    ui: *mut c_void,
    _: *const c_char,
    default_open: u8,
    cb: UiChildFn,
    ud: *mut c_void,
) {
    if default_open != 0 {
        unsafe { cb(ui, &MOCK_UI_API, ud) };
    }
}

unsafe extern "C" fn mock_zero_ms() -> f32 {
    0.0
}
unsafe extern "C" fn mock_selectable_tab(_: *mut c_void, _: *const c_char, _: u8) -> u8 {
    0
}
unsafe extern "C" fn mock_combo_box(
    _: *mut c_void,
    _: *const c_char,
    _: *const *const c_char,
    _: usize,
    _: *mut usize,
) -> u8 {
    0
}
unsafe extern "C" fn mock_draw_native_texture(
    _: *mut c_void,
    _: *mut c_void,
    _: f32,
    _: f32,
    _: f32,
    _: f32,
    _: f32,
    _: f32,
) {
}

unsafe extern "C" fn mock_columns(ui: *mut c_void, count: usize, cb: UiColumnFn, ud: *mut c_void) {
    for idx in 0..count {
        unsafe { cb(ui, &MOCK_UI_API, idx, ud) };
    }
}

unsafe extern "C" fn mock_card_begin(ui: *mut c_void, cb: UiChildFn, ud: *mut c_void) {
    unsafe { cb(ui, &MOCK_UI_API, ud) };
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
    gpu_frame_ms: mock_zero_ms,
    present_frame_ms: mock_zero_ms,
    selectable_tab: mock_selectable_tab,
    combo_box: mock_combo_box,
    draw_native_texture: mock_draw_native_texture,
    columns: mock_columns,
    card_begin: mock_card_begin,
};
