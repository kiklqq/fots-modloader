//! C-ABI [`fots_modloader_abi::UiApi`] widget callback table passed to plugin overlay tabs and modals.

use super::dx11_state::NativeTextureCache;
use super::theme::draw_flat_tab;
use super::{GPU_FRAME_MS_BITS, PRESENT_FRAME_MS_BITS};
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_void};
use egui::{Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Vec2};
use fots_modloader_abi::{UiApi, UiChildFn, UiColumnFn};
use fots_modloader_sdk::safety::guard_ffi;
use std::borrow::Cow;
use std::sync::atomic::Ordering;

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};

#[derive(Copy, Clone)]
struct ActiveTextureBridge {
    device: *const ID3D11Device,
    context: *const ID3D11DeviceContext,
    renderer: *mut egui_directx11::Renderer,
    cache: *mut NativeTextureCache,
}

thread_local! {
    static ACTIVE_TEXTURE_BRIDGE: Cell<Option<ActiveTextureBridge>> = const { Cell::new(None) };
}

/// Scoped render-thread guard exposing the active DX11 device + context + renderer + SRV cache to
/// `UiApi::draw_native_texture`.
pub(super) struct NativeTextureBridgeGuard {
    prev: Option<ActiveTextureBridge>,
}

impl NativeTextureBridgeGuard {
    pub(super) fn enter(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        renderer: &mut egui_directx11::Renderer,
        cache: &mut NativeTextureCache,
    ) -> Self {
        let next = Some(ActiveTextureBridge {
            device: device as *const ID3D11Device,
            context: context as *const ID3D11DeviceContext,
            renderer: renderer as *mut egui_directx11::Renderer,
            cache: cache as *mut NativeTextureCache,
        });
        let prev = ACTIVE_TEXTURE_BRIDGE.with(|cell| cell.replace(next));
        Self { prev }
    }
}

impl Drop for NativeTextureBridgeGuard {
    fn drop(&mut self) {
        let prev = self.prev.take();
        ACTIVE_TEXTURE_BRIDGE.with(|cell| cell.set(prev));
    }
}

/// Static [`UiApi`] vtable passed to plugin tab draw callbacks.
pub static UI_API: UiApi = UiApi {
    heading: ui_heading,
    label: ui_label,
    colored_label: ui_colored_label,
    separator: ui_separator,
    button: ui_button,
    checkbox: ui_checkbox,
    slider_f32: ui_slider_f32,
    slider_i32: ui_slider_i32,
    text_input: ui_text_input,
    sparkline: ui_sparkline,
    progress_bar: ui_progress_bar,
    horizontal_begin: ui_horizontal_begin,
    collapsing: ui_collapsing,
    gpu_frame_ms: ui_gpu_frame_ms,
    present_frame_ms: ui_present_frame_ms,
    selectable_tab: ui_selectable_tab,
    combo_box: ui_combo_box,
    draw_native_texture: ui_draw_native_texture,
    columns: ui_columns,
    card_begin: ui_card_begin,
};

#[inline]
unsafe fn ui_from_ptr<'a>(ui: *mut c_void) -> Option<&'a mut egui::Ui> {
    unsafe {
        if ui.is_null() {
            None
        } else {
            Some(&mut *(ui as *mut egui::Ui))
        }
    }
}

#[inline]
unsafe fn cstr_lossy<'a>(ptr: *const c_char) -> Cow<'a, str> {
    unsafe {
        if ptr.is_null() {
            Cow::Borrowed("")
        } else {
            CStr::from_ptr(ptr).to_string_lossy()
        }
    }
}

unsafe extern "C" fn ui_heading(ui: *mut c_void, text: *const c_char) {
    unsafe {
        guard_ffi("ui_heading", (), || {
            if let Some(ui) = ui_from_ptr(ui) {
                ui.heading(cstr_lossy(text).as_ref());
            }
        });
    }
}

unsafe extern "C" fn ui_label(ui: *mut c_void, text: *const c_char) {
    unsafe {
        guard_ffi("ui_label", (), || {
            if let Some(ui) = ui_from_ptr(ui) {
                ui.label(cstr_lossy(text).as_ref());
            }
        });
    }
}

unsafe extern "C" fn ui_colored_label(ui: *mut c_void, r: u8, g: u8, b: u8, text: *const c_char) {
    unsafe {
        guard_ffi("ui_colored_label", (), || {
            if let Some(ui) = ui_from_ptr(ui) {
                ui.colored_label(Color32::from_rgb(r, g, b), cstr_lossy(text).as_ref());
            }
        });
    }
}

unsafe extern "C" fn ui_separator(ui: *mut c_void) {
    unsafe {
        guard_ffi("ui_separator", (), || {
            if let Some(ui) = ui_from_ptr(ui) {
                ui.separator();
            }
        });
    }
}

/// Split an ImGui-style `"Visible Label##unique_id"` string into `(display_label, id_salt)`
/// so plugins can disambiguate duplicate widgets across cards without leaking `##...` on screen.
#[inline]
pub(super) fn split_label_and_id(raw: &str) -> (&str, Option<&str>) {
    match raw.split_once("##") {
        Some((display, id)) => (display, (!id.is_empty()).then_some(id)),
        None => (raw, None),
    }
}

#[inline]
fn with_optional_id<R>(
    ui: &mut egui::Ui,
    id: Option<&str>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    if let Some(salt) = id {
        ui.push_id(salt, add_contents).inner
    } else {
        add_contents(ui)
    }
}

unsafe extern "C" fn ui_button(ui: *mut c_void, text: *const c_char) -> u8 {
    unsafe {
        guard_ffi("ui_button", 0, || {
            let Some(ui) = ui_from_ptr(ui) else {
                return 0;
            };
            let raw = cstr_lossy(text);
            let (display, id) = split_label_and_id(raw.as_ref());
            u8::from(with_optional_id(ui, id, |ui| ui.button(display).clicked()))
        })
    }
}

unsafe extern "C" fn ui_checkbox(ui: *mut c_void, text: *const c_char, value: *mut u8) -> u8 {
    unsafe {
        guard_ffi("ui_checkbox", 0, || {
            let Some(ui) = ui_from_ptr(ui) else {
                return 0;
            };
            if value.is_null() {
                return 0;
            }
            let mut checked = *value != 0;
            let raw = cstr_lossy(text);
            let (display, id) = split_label_and_id(raw.as_ref());
            let changed =
                with_optional_id(ui, id, |ui| ui.checkbox(&mut checked, display).changed());
            *value = u8::from(checked);
            u8::from(changed)
        })
    }
}

unsafe extern "C" fn ui_slider_f32(
    ui: *mut c_void,
    label: *const c_char,
    value: *mut f32,
    min: f32,
    max: f32,
) -> u8 {
    unsafe {
        guard_ffi("ui_slider_f32", 0, || {
            let Some(ui) = ui_from_ptr(ui) else {
                return 0;
            };
            if value.is_null() {
                return 0;
            }
            let lo = min.min(max);
            let hi = min.max(max);
            let mut v = *value;
            let raw = cstr_lossy(label);
            let (display, id) = split_label_and_id(raw.as_ref());
            let changed = with_optional_id(ui, id, |ui| {
                let mut slider = egui::Slider::new(&mut v, lo..=hi);
                if !display.is_empty() {
                    slider = slider.text(display);
                }
                ui.add(slider).changed()
            });
            *value = v;
            u8::from(changed)
        })
    }
}

unsafe extern "C" fn ui_slider_i32(
    ui: *mut c_void,
    label: *const c_char,
    value: *mut i32,
    min: i32,
    max: i32,
) -> u8 {
    unsafe {
        guard_ffi("ui_slider_i32", 0, || {
            let Some(ui) = ui_from_ptr(ui) else {
                return 0;
            };
            if value.is_null() {
                return 0;
            }
            let lo = min.min(max);
            let hi = min.max(max);
            let mut v = *value;
            let raw = cstr_lossy(label);
            let (display, id) = split_label_and_id(raw.as_ref());
            let changed = with_optional_id(ui, id, |ui| {
                let mut slider = egui::Slider::new(&mut v, lo..=hi);
                if !display.is_empty() {
                    slider = slider.text(display);
                }
                ui.add(slider).changed()
            });
            *value = v;
            u8::from(changed)
        })
    }
}

unsafe extern "C" fn ui_text_input(
    ui: *mut c_void,
    label: *const c_char,
    buf: *mut u8,
    buf_cap: usize,
    len_out: *mut usize,
) -> u8 {
    unsafe {
        guard_ffi("ui_text_input", 0, || {
            let Some(ui) = ui_from_ptr(ui) else {
                return 0;
            };
            if buf.is_null() || buf_cap == 0 {
                return 0;
            }

            let raw_slice = core::slice::from_raw_parts(buf, buf_cap);
            let nul_pos = raw_slice.iter().position(|&b| b == 0).unwrap_or(buf_cap);
            let init_len = if !len_out.is_null() && *len_out > 0 {
                (*len_out).min(nul_pos)
            } else {
                nul_pos
            };
            let mut text = String::from_utf8_lossy(&raw_slice[..init_len]).into_owned();
            let raw_lbl = cstr_lossy(label);
            let (display_lbl, id) = split_label_and_id(raw_lbl.as_ref());

            let changed = with_optional_id(ui, id, |ui| {
                ui.horizontal(|ui| {
                    if !display_lbl.is_empty() {
                        let galley = egui::WidgetText::from(display_lbl).into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Body,
                        );
                        let label_w = galley.size().x.max(54.0);
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(label_w, ui.spacing().interact_size.y),
                            Sense::hover(),
                        );
                        if ui.is_rect_visible(rect) {
                            let pos =
                                Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5);
                            ui.painter().galley(pos, galley, ui.visuals().text_color());
                        }
                    }
                    ui.add(egui::TextEdit::singleline(&mut text).desired_width(180.0))
                        .changed()
                })
                .inner
            });

            let max_bytes = buf_cap.saturating_sub(1);
            let mut copy_len = text.len().min(max_bytes);
            while copy_len > 0 && !text.is_char_boundary(copy_len) {
                copy_len -= 1;
            }
            core::ptr::copy_nonoverlapping(text.as_ptr(), buf, copy_len);
            *buf.add(copy_len) = 0;
            if !len_out.is_null() {
                *len_out = copy_len;
            }

            u8::from(changed)
        })
    }
}

unsafe extern "C" fn ui_sparkline(
    ui: *mut c_void,
    samples: *const f32,
    count: usize,
    max_y: f32,
    height: f32,
) {
    unsafe {
        guard_ffi("ui_sparkline", (), || {
            let Some(ui) = ui_from_ptr(ui) else {
                return;
            };
            let h = if height.is_finite() && height >= 12.0 {
                height
            } else {
                64.0
            };
            let desired = Vec2::new(ui.available_width().max(120.0), h);
            let (rect, _resp) = ui.allocate_exact_size(desired, Sense::hover());
            let painter = ui.painter_at(rect);

            painter.rect_filled(rect, 3.0, Color32::from_rgb(20, 22, 28));
            painter.rect_stroke(
                rect,
                3.0,
                Stroke::new(1.0, Color32::from_rgb(55, 60, 72)),
                egui::StrokeKind::Inside,
            );

            if samples.is_null() || count == 0 {
                return;
            }
            let slice = core::slice::from_raw_parts(samples, count);
            let scale_y = if max_y.is_finite() && max_y > 0.0 {
                max_y
            } else {
                slice
                    .iter()
                    .copied()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .fold(1.0f32, f32::max)
            };

            let y_for = |v: f32| -> f32 {
                let clean = if v.is_finite() { v } else { 0.0 };
                let norm = (clean / scale_y).clamp(0.0, 1.0);
                rect.bottom() - norm * (rect.height() - 4.0) - 2.0
            };

            if slice.len() >= 2 {
                let n = slice.len();
                let dx = rect.width() / ((n - 1) as f32);
                let mut pts = Vec::with_capacity(n);
                for (i, &val) in slice.iter().enumerate() {
                    pts.push(Pos2::new(rect.left() + (i as f32) * dx, y_for(val)));
                }
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new(1.5, Color32::from_rgb(100, 190, 255)),
                ));
            } else {
                let y = y_for(slice[0]);
                painter.line_segment(
                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                    Stroke::new(1.5, Color32::from_rgb(100, 190, 255)),
                );
            }
        });
    }
}

unsafe extern "C" fn ui_progress_bar(ui: *mut c_void, fraction: f32, overlay_text: *const c_char) {
    unsafe {
        guard_ffi("ui_progress_bar", (), || {
            let Some(ui) = ui_from_ptr(ui) else {
                return;
            };
            let frac = if fraction.is_finite() {
                fraction.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut bar = egui::ProgressBar::new(frac);
            let txt = cstr_lossy(overlay_text);
            if !txt.is_empty() {
                bar = bar.text(txt.as_ref());
            }
            ui.add(bar);
        });
    }
}

unsafe extern "C" fn ui_horizontal_begin(ui: *mut c_void, cb: UiChildFn, user_data: *mut c_void) {
    unsafe {
        guard_ffi("ui_horizontal_begin", (), || {
            let Some(ui) = ui_from_ptr(ui) else {
                return;
            };
            ui.horizontal(|child_ui| {
                guard_ffi("ui_horizontal_cb", (), || {
                    cb(
                        (child_ui as *mut egui::Ui) as *mut c_void,
                        &UI_API as *const UiApi,
                        user_data,
                    );
                });
            });
        });
    }
}

unsafe extern "C" fn ui_collapsing(
    ui: *mut c_void,
    title: *const c_char,
    default_open: u8,
    cb: UiChildFn,
    user_data: *mut c_void,
) {
    unsafe {
        guard_ffi("ui_collapsing", (), || {
            let Some(ui) = ui_from_ptr(ui) else {
                return;
            };
            let raw_title = cstr_lossy(title);
            let (display, id) = split_label_and_id(raw_title.as_ref());
            let mut header = egui::CollapsingHeader::new(display).default_open(default_open != 0);
            if let Some(salt) = id {
                header = header.id_salt(salt);
            }
            header.show(ui, |child_ui| {
                guard_ffi("ui_collapsing_cb", (), || {
                    cb(
                        (child_ui as *mut egui::Ui) as *mut c_void,
                        &UI_API as *const UiApi,
                        user_data,
                    );
                });
            });
        });
    }
}

unsafe extern "C" fn ui_gpu_frame_ms() -> f32 {
    f32::from_bits(GPU_FRAME_MS_BITS.load(Ordering::Relaxed))
}

unsafe extern "C" fn ui_present_frame_ms() -> f32 {
    f32::from_bits(PRESENT_FRAME_MS_BITS.load(Ordering::Relaxed))
}

unsafe extern "C" fn ui_selectable_tab(ui: *mut c_void, text: *const c_char, selected: u8) -> u8 {
    unsafe {
        guard_ffi("ui_selectable_tab", 0, || {
            let Some(ui) = ui_from_ptr(ui) else {
                return 0;
            };
            let raw = cstr_lossy(text);
            let (display, id) = split_label_and_id(raw.as_ref());
            u8::from(with_optional_id(ui, id, |ui| {
                draw_flat_tab(ui, display, selected != 0).clicked()
            }))
        })
    }
}

unsafe extern "C" fn ui_combo_box(
    ui: *mut c_void,
    id_and_label: *const c_char,
    items: *const *const c_char,
    item_count: usize,
    selected_idx: *mut usize,
) -> u8 {
    unsafe {
        guard_ffi("ui_combo_box", 0, || {
            let Some(ui) = ui_from_ptr(ui) else {
                return 0;
            };
            if items.is_null() || item_count == 0 || selected_idx.is_null() {
                return 0;
            }
            let raw_label = cstr_lossy(id_and_label);
            let (display_label, id) = split_label_and_id(raw_label.as_ref());
            let ptrs = core::slice::from_raw_parts(items, item_count);
            let options: Vec<Cow<'_, str>> = ptrs.iter().map(|&p| cstr_lossy(p)).collect();

            let mut current = (*selected_idx).min(item_count - 1);
            let prev = current;
            let selected_text = options[current].as_ref();

            let mut changed = false;
            ui.horizontal(|ui| {
                if !display_label.is_empty() {
                    ui.label(display_label);
                }
                egui::ComboBox::from_id_salt(("ui_api_combo_box", id.unwrap_or(display_label)))
                    .width(180.0)
                    .height(220.0)
                    .selected_text(selected_text)
                    .show_ui(ui, |ui| {
                        for (idx, opt) in options.iter().enumerate() {
                            if ui
                                .selectable_value(&mut current, idx, opt.as_ref())
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });

            *selected_idx = current;
            u8::from(changed || current != prev)
        })
    }
}

const ICON_TILE_BG: Color32 = Color32::from_rgb(0x2E, 0x34, 0x43);
const ICON_TILE_BORDER: Color32 = Color32::from_rgb(0x3D, 0x45, 0x58);
const ICON_PLACEHOLDER_BG: Color32 = Color32::from_rgb(0x24, 0x29, 0x36);
const ICON_PLACEHOLDER_BORDER: Color32 = Color32::from_rgb(0x34, 0x3B, 0x4D);
const ICON_TILE_CORNER_RADIUS: f32 = 6.0;
const ICON_TILE_INSET: f32 = 4.0;

/// Compute the centered image rect inside a square icon backing tile (`tile_dim = w.max(h)`),
/// preserving the caller's exact `(w, h)` aspect ratio with clean inner breathing room.
pub(super) fn fit_centered_icon_rect(tile_rect: Rect, draw_w: f32, draw_h: f32) -> Rect {
    let inset = if tile_rect.width().min(tile_rect.height()) >= 24.0 {
        ICON_TILE_INSET
    } else {
        0.0
    };
    let inner = tile_rect.shrink(inset);
    let safe_w = draw_w.max(1.0);
    let safe_h = draw_h.max(1.0);
    let scale = (inner.width() / safe_w).min(inner.height() / safe_h);
    let fitted = Vec2::new((safe_w * scale).max(1.0), (safe_h * scale).max(1.0));
    Rect::from_center_size(tile_rect.center(), fitted)
}

fn draw_texture_placeholder(ui: &mut egui::Ui, tile_dim: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(tile_dim), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, ICON_TILE_CORNER_RADIUS, ICON_PLACEHOLDER_BG);
        painter.rect_stroke(
            rect,
            ICON_TILE_CORNER_RADIUS,
            Stroke::new(1.0, ICON_PLACEHOLDER_BORDER),
            egui::StrokeKind::Inside,
        );
        // Subtle centered dash so items without icon art look intentional, never broken/blank.
        let dash_half = (tile_dim * 0.14).clamp(4.0, 10.0);
        let c = rect.center();
        painter.line_segment(
            [
                Pos2::new(c.x - dash_half, c.y),
                Pos2::new(c.x + dash_half, c.y),
            ],
            Stroke::new(1.5, Color32::from_rgb(0x4E, 0x57, 0x6D)),
        );
    }
}

/// Validate and clamp a caller-supplied texture UV rectangle while preserving flipped axes
/// (e.g., Unity D3D11 bottom-up `v0 > v1` sprite sub-rects).
pub(super) fn sanitize_native_texture_uv(u0: f32, v0: f32, u1: f32, v1: f32) -> Rect {
    let uv_valid = u0.is_finite()
        && v0.is_finite()
        && u1.is_finite()
        && v1.is_finite()
        && (u1 - u0).abs() > 1e-6
        && (v1 - v0).abs() > 1e-6;
    if uv_valid {
        Rect::from_min_max(
            Pos2::new(u0.clamp(0.0, 1.0), v0.clamp(0.0, 1.0)),
            Pos2::new(u1.clamp(0.0, 1.0), v1.clamp(0.0, 1.0)),
        )
    } else {
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
    }
}

unsafe extern "C" fn ui_draw_native_texture(
    ui: *mut c_void,
    srv_ptr: *mut c_void,
    width: f32,
    height: f32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
) {
    unsafe {
        guard_ffi("ui_draw_native_texture", (), || {
            let Some(ui) = ui_from_ptr(ui) else {
                return;
            };
            let w = if width.is_finite() && width >= 1.0 {
                width
            } else {
                36.0
            };
            let h = if height.is_finite() && height >= 1.0 {
                height
            } else {
                36.0
            };
            let tile_dim = w.max(h);

            let tex_id = if srv_ptr.is_null() {
                None
            } else {
                ACTIVE_TEXTURE_BRIDGE.with(|cell| {
                    let bridge = cell.get()?;
                    if bridge.device.is_null()
                        || bridge.context.is_null()
                        || bridge.renderer.is_null()
                        || bridge.cache.is_null()
                    {
                        return None;
                    }
                    (&mut *bridge.cache).get_or_register(
                        &*bridge.device,
                        &*bridge.context,
                        &mut *bridge.renderer,
                        srv_ptr,
                    )
                })
            };

            let Some(tex_id) = tex_id else {
                draw_texture_placeholder(ui, tile_dim);
                return;
            };

            let uv = sanitize_native_texture_uv(u0, v0, u1, v1);
            let (tile_rect, _) = ui.allocate_exact_size(Vec2::splat(tile_dim), Sense::hover());
            if ui.is_rect_visible(tile_rect) {
                let painter = ui.painter();
                painter.rect_filled(tile_rect, ICON_TILE_CORNER_RADIUS, ICON_TILE_BG);
                painter.rect_stroke(
                    tile_rect,
                    ICON_TILE_CORNER_RADIUS,
                    Stroke::new(1.0, ICON_TILE_BORDER),
                    egui::StrokeKind::Inside,
                );
                let img_rect = fit_centered_icon_rect(tile_rect, w, h);
                painter.image(tex_id, img_rect, uv, Color32::WHITE);
            }
        });
    }
}

unsafe extern "C" fn ui_columns(
    ui: *mut c_void,
    count: usize,
    cb: UiColumnFn,
    user_data: *mut c_void,
) {
    unsafe {
        guard_ffi("ui_columns", (), || {
            let Some(ui) = ui_from_ptr(ui) else {
                return;
            };
            let n = count.clamp(1, 8);
            ui.columns(n, |cols| {
                for (idx, col_ui) in cols.iter_mut().enumerate() {
                    guard_ffi("ui_columns_cb", (), || {
                        cb(
                            (col_ui as *mut egui::Ui) as *mut c_void,
                            &UI_API as *const UiApi,
                            idx,
                            user_data,
                        );
                    });
                }
            });
        });
    }
}

unsafe extern "C" fn ui_card_begin(ui: *mut c_void, cb: UiChildFn, user_data: *mut c_void) {
    unsafe {
        guard_ffi("ui_card_begin", (), || {
            let Some(ui) = ui_from_ptr(ui) else {
                return;
            };
            let frame = egui::Frame::NONE
                .fill(Color32::from_rgb(0x20, 0x24, 0x2E))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x35, 0x3B, 0x4B)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(8))
                .outer_margin(Margin::symmetric(0, 3));
            frame.show(ui, |card_ui| {
                card_ui.set_width(card_ui.available_width());
                card_ui.vertical_centered(|inner_ui| {
                    guard_ffi("ui_card_cb", (), || {
                        cb(
                            (inner_ui as *mut egui::Ui) as *mut c_void,
                            &UI_API as *const UiApi,
                            user_data,
                        );
                    });
                });
            });
        });
    }
}
