//! Safe, zero-`unsafe` immediate-mode UI builder over `fots_modloader_abi::UiApi`.
//!
//! Exposes [`Ui`], [`Color32`], and [`NativeTexture`] covering all 20 `UiApi` widgets and
//! panic-safe closure containers (`horizontal`, `collapsing`, `columns`, `card`), with a
//! stack-buffer C-string fast path (`256` bytes) so ordinary labels and buttons allocate zero
//! heap memory.

pub mod mock;
#[cfg(test)]
mod tests;

pub use mock::MockUi;

use crate::safety::guard_ffi;
use core::ffi::{c_char, c_void};
use core::marker::PhantomData;
use core::ops::RangeInclusive;
use fots_modloader_abi::UiApi;
use std::sync::atomic::{AtomicBool, Ordering};

const STACK_CSTR_CAP: usize = 256;
const TEXT_EDIT_STACK_CAP: usize = 512;

/// RGB color used by [`Ui::colored_label`].
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct Color32 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color32 {
    pub const WHITE: Self = Self::rgb(236, 238, 242);
    pub const MUTED: Self = Self::rgb(154, 160, 174);
    pub const GREEN: Self = Self::rgb(132, 214, 152);
    pub const RED: Self = Self::rgb(232, 118, 118);
    pub const AMBER: Self = Self::rgb(248, 196, 118);
    pub const BLUE: Self = Self::rgb(120, 174, 248);

    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Opaque safe handle representing a DX11 shader resource view (`ID3D11ShaderResourceView*`)
/// paired with its normalized top-left quad UV rectangle `[u0, v0, u1, v1]`.
///
/// Construct via `Sprite::to_native_texture` on the Unity main thread (or via
/// [`NativeTexture::from_raw_srv`] in advanced unsafe code). Must be cleared/discarded on scene
/// unload or shutdown before Unity destroys underlying textures.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct NativeTexture {
    srv_ptr: usize,
    uv: [f32; 4],
}

impl NativeTexture {
    /// Construct from a verified non-zero native DX11 SRV address and UV rect `[u0, v0, u1, v1]`.
    #[inline]
    pub(crate) fn from_raw_parts(srv_ptr: usize, uv: [f32; 4]) -> Option<Self> {
        if srv_ptr == 0 {
            return None;
        }
        Some(Self { srv_ptr, uv })
    }

    /// Construct from a raw DX11 `ID3D11ShaderResourceView*` pointer and UV rect `[u0, v0, u1, v1]`.
    ///
    /// # Safety
    /// `srv_ptr` must remain valid for every frame in which this handle is passed to
    /// [`Ui::native_texture`].
    #[inline]
    pub unsafe fn from_raw_srv(srv_ptr: *mut c_void, uv: [f32; 4]) -> Option<Self> {
        Self::from_raw_parts(srv_ptr as usize, uv)
    }

    /// Normalized quad UV rectangle `[u0, v0, u1, v1]`.
    #[inline]
    pub const fn uv(&self) -> [f32; 4] {
        self.uv
    }
}

/// Invoke `f` with a NUL-terminated, interior-NUL-sanitized C string pointer using a 256-byte
/// stack buffer when `s.len() < 256` (zero heap allocation) and falling back to a `Vec<u8>`
/// for longer strings.
#[inline]
pub(crate) fn with_cstr<R>(s: &str, f: impl FnOnce(*const c_char) -> R) -> R {
    let bytes = s.as_bytes();
    if bytes.len() < STACK_CSTR_CAP {
        let mut buf = [0u8; STACK_CSTR_CAP];
        for (dst, &b) in buf.iter_mut().zip(bytes.iter()) {
            *dst = if b == 0 { b' ' } else { b };
        }
        buf[bytes.len()] = 0;
        f(buf.as_ptr().cast())
    } else {
        let mut buf = Vec::with_capacity(bytes.len() + 1);
        for &b in bytes {
            buf.push(if b == 0 { b' ' } else { b });
        }
        buf.push(0);
        f(buf.as_ptr().cast())
    }
}

/// Format `"{label}##{id}"` into a stack buffer when `< 256` bytes and invoke `f`.
#[inline]
fn with_label_id_cstr<R>(label: &str, id: &str, f: impl FnOnce(*const c_char) -> R) -> R {
    let lb = label.as_bytes();
    let ib = id.as_bytes();
    let total = lb.len() + 2 + ib.len();
    if total < STACK_CSTR_CAP {
        let mut buf = [0u8; STACK_CSTR_CAP];
        let mut idx = 0;
        for &b in lb {
            buf[idx] = if b == 0 { b' ' } else { b };
            idx += 1;
        }
        buf[idx] = b'#';
        buf[idx + 1] = b'#';
        idx += 2;
        for &b in ib {
            buf[idx] = if b == 0 { b' ' } else { b };
            idx += 1;
        }
        buf[idx] = 0;
        f(buf.as_ptr().cast())
    } else {
        let mut buf = Vec::with_capacity(total + 1);
        for &b in lb {
            buf.push(if b == 0 { b' ' } else { b });
        }
        buf.extend_from_slice(b"##");
        for &b in ib {
            buf.push(if b == 0 { b' ' } else { b });
        }
        buf.push(0);
        f(buf.as_ptr().cast())
    }
}

/// Decode a byte slice returned by `UiApi::text_input` into a valid UTF-8 `&str`, backing off
/// to the nearest preceding char boundary if a fixed buffer truncated a multi-byte sequence.
#[inline]
pub(crate) fn decode_utf8_prefix(raw: &[u8]) -> &str {
    // Trim trailing NUL if the host included one inside `len_out`.
    let trimmed = match raw.iter().position(|&b| b == 0) {
        Some(pos) => &raw[..pos],
        None => raw,
    };
    match core::str::from_utf8(trimmed) {
        Ok(s) => s,
        Err(err) => {
            let valid = err.valid_up_to();
            // SAFETY: `Utf8Error::valid_up_to` guarantees `&trimmed[..valid]` is valid UTF-8.
            unsafe { core::str::from_utf8_unchecked(&trimmed[..valid]) }
        }
    }
}

/// Safe immediate-mode overlay UI context (`!Send + !Sync`).
///
/// Only valid for the duration of a `Plugin::on_ui` or `PluginContext::show_prelaunch_ui` draw
/// callback.
pub struct Ui<'a> {
    raw: *mut c_void,
    api: &'a UiApi,
    _not_send_sync: PhantomData<*mut ()>,
}

impl<'a> Ui<'a> {
    /// Construct a [`Ui`] wrapper from a raw overlay handle and `UiApi` table.
    ///
    /// # Safety
    /// `raw` must be the live `egui::Ui*` pointer passed by `modloader.dll` for the current frame,
    /// and `api` must be valid for `'a`.
    #[inline]
    pub unsafe fn from_raw(raw: *mut c_void, api: &'a UiApi) -> Self {
        Self {
            raw,
            api,
            _not_send_sync: PhantomData,
        }
    }

    /// Render a section heading.
    pub fn heading(&mut self, text: &str) {
        with_cstr(text, |ptr| unsafe { (self.api.heading)(self.raw, ptr) });
    }

    /// Render a regular text label.
    pub fn label(&mut self, text: &str) {
        with_cstr(text, |ptr| unsafe { (self.api.label)(self.raw, ptr) });
    }

    /// Render a colored text label.
    pub fn colored_label(&mut self, color: Color32, text: &str) {
        with_cstr(text, |ptr| unsafe {
            (self.api.colored_label)(self.raw, color.r, color.g, color.b, ptr);
        });
    }

    /// Render a horizontal visual separator.
    pub fn separator(&mut self) {
        unsafe { (self.api.separator)(self.raw) };
    }

    /// Render a clickable button, returning `true` when clicked.
    pub fn button(&mut self, label: &str) -> bool {
        with_cstr(label, |ptr| unsafe {
            (self.api.button)(self.raw, ptr) != 0
        })
    }

    /// Render a clickable button with an explicit unique ImGui-style `##id` salt (never shown).
    pub fn button_id(&mut self, label: &str, id: &str) -> bool {
        with_label_id_cstr(label, id, |ptr| unsafe {
            (self.api.button)(self.raw, ptr) != 0
        })
    }

    /// Render a flat borderless selectable tab button, returning `true` when clicked.
    pub fn selectable_tab(&mut self, label: &str, selected: bool) -> bool {
        with_cstr(label, |ptr| unsafe {
            (self.api.selectable_tab)(self.raw, ptr, u8::from(selected)) != 0
        })
    }

    /// Render a checkbox bound to `value`, returning `true` if `value` changed.
    pub fn checkbox(&mut self, label: &str, value: &mut bool) -> bool {
        let mut flag = u8::from(*value);
        let changed = with_cstr(label, |ptr| unsafe {
            (self.api.checkbox)(self.raw, ptr, &mut flag) != 0
        });
        *value = flag != 0;
        changed
    }

    /// Render a checkbox bound to an [`AtomicBool`], returning `true` if the value changed.
    pub fn atomic_checkbox(&mut self, label: &str, value: &AtomicBool) -> bool {
        let mut current = value.load(Ordering::Acquire);
        if self.checkbox(label, &mut current) {
            value.store(current, Ordering::Release);
            true
        } else {
            false
        }
    }

    /// Render an `f32` slider over `range`, returning `true` if `value` changed.
    pub fn slider_f32(&mut self, label: &str, value: &mut f32, range: RangeInclusive<f32>) -> bool {
        let min = *range.start();
        let max = *range.end();
        with_cstr(label, |ptr| unsafe {
            (self.api.slider_f32)(self.raw, ptr, value, min, max) != 0
        })
    }

    /// Render an `i32` slider over `range`, returning `true` if `value` changed.
    pub fn slider_i32(&mut self, label: &str, value: &mut i32, range: RangeInclusive<i32>) -> bool {
        let min = *range.start();
        let max = *range.end();
        with_cstr(label, |ptr| unsafe {
            (self.api.slider_i32)(self.raw, ptr, value, min, max) != 0
        })
    }

    /// Render a single-line UTF-8 text input bound to `value`, returning `true` if edited.
    ///
    /// Uses a 512-byte stack buffer fast path for typical inputs and falls back to a heap
    /// `Vec<u8>` for long strings, always decoding on valid UTF-8 char boundaries.
    pub fn text_edit(&mut self, label: &str, value: &mut String) -> bool {
        let src = value.as_bytes();
        if src.len() + 128 <= TEXT_EDIT_STACK_CAP {
            let mut buf = [0u8; TEXT_EDIT_STACK_CAP];
            buf[..src.len()].copy_from_slice(src);
            let mut len_out = src.len();
            let changed = with_cstr(label, |ptr| unsafe {
                (self.api.text_input)(self.raw, ptr, buf.as_mut_ptr(), buf.len(), &mut len_out) != 0
            });
            if changed {
                let used = len_out.min(buf.len());
                let decoded = decode_utf8_prefix(&buf[..used]);
                value.clear();
                value.push_str(decoded);
            }
            changed
        } else {
            let cap = (src.len() + 256).max(TEXT_EDIT_STACK_CAP);
            let mut buf = vec![0u8; cap];
            buf[..src.len()].copy_from_slice(src);
            let mut len_out = src.len();
            let changed = with_cstr(label, |ptr| unsafe {
                (self.api.text_input)(self.raw, ptr, buf.as_mut_ptr(), buf.len(), &mut len_out) != 0
            });
            if changed {
                let used = len_out.min(buf.len());
                let decoded = decode_utf8_prefix(&buf[..used]);
                value.clear();
                value.push_str(decoded);
            }
            changed
        }
    }

    /// Render a dropdown selector (`egui::ComboBox`), updating `selected` and returning `true`
    /// when the selection changed.
    pub fn combo_box<S: AsRef<str>>(
        &mut self,
        label: &str,
        selected: &mut usize,
        items: &[S],
    ) -> bool {
        if items.is_empty() {
            return false;
        }
        let owned: Vec<Vec<u8>> = items
            .iter()
            .map(|s| {
                let bytes = s.as_ref().as_bytes();
                let mut v = Vec::with_capacity(bytes.len() + 1);
                for &b in bytes {
                    v.push(if b == 0 { b' ' } else { b });
                }
                v.push(0);
                v
            })
            .collect();
        let ptrs: Vec<*const c_char> = owned.iter().map(|v| v.as_ptr().cast()).collect();
        with_cstr(label, |lbl| unsafe {
            (self.api.combo_box)(self.raw, lbl, ptrs.as_ptr(), ptrs.len(), selected) != 0
        })
    }

    /// Render a line sparkline plot. Pass `max_y = None` for auto-scaling.
    pub fn sparkline(&mut self, samples: &[f32], max_y: Option<f32>, height: f32) {
        unsafe {
            (self.api.sparkline)(
                self.raw,
                samples.as_ptr(),
                samples.len(),
                max_y.unwrap_or(0.0),
                height,
            );
        }
    }

    /// Render a progress bar with `fraction` in `0.0..=1.0` and optional overlay text.
    pub fn progress_bar(&mut self, fraction: f32, overlay: Option<&str>) {
        match overlay {
            Some(text) => with_cstr(text, |ptr| unsafe {
                (self.api.progress_bar)(self.raw, fraction, ptr);
            }),
            None => unsafe {
                (self.api.progress_bar)(self.raw, fraction, core::ptr::null());
            },
        }
    }

    /// Render a native DX11 texture handle (or a clean placeholder tile when `texture` is `None`).
    pub fn native_texture(&mut self, texture: Option<NativeTexture>, size: (f32, f32)) {
        let (srv_ptr, uv) = match texture {
            Some(tex) => (tex.srv_ptr as *mut c_void, tex.uv),
            None => (core::ptr::null_mut(), [0.0, 0.0, 1.0, 1.0]),
        };
        unsafe {
            (self.api.draw_native_texture)(
                self.raw, srv_ptr, size.0, size.1, uv[0], uv[1], uv[2], uv[3],
            );
        }
    }

    /// Current DX11 GPU frame time in milliseconds (`0.0` if unavailable).
    #[inline]
    pub fn gpu_frame_ms(&self) -> f32 {
        unsafe { (self.api.gpu_frame_ms)() }
    }

    /// Current Present-to-Present frame time in milliseconds.
    #[inline]
    pub fn present_frame_ms(&self) -> f32 {
        unsafe { (self.api.present_frame_ms)() }
    }

    /// Lay out child widgets horizontally inside a panic-safe closure.
    pub fn horizontal<R, F>(&mut self, f: F) -> Option<R>
    where
        F: FnOnce(&mut Ui<'_>) -> R,
    {
        struct State<F, R> {
            f: Option<F>,
            out: Option<R>,
        }
        unsafe extern "C" fn trampoline<F, R>(
            child_ui: *mut c_void,
            api: *const UiApi,
            ud: *mut c_void,
        ) where
            F: FnOnce(&mut Ui<'_>) -> R,
        {
            if child_ui.is_null() || api.is_null() || ud.is_null() {
                return;
            }
            guard_ffi("ui::horizontal", (), || unsafe {
                let state = &mut *(ud as *mut State<F, R>);
                if let Some(f) = state.f.take() {
                    let mut ui = Ui::from_raw(child_ui, &*api);
                    state.out = Some(f(&mut ui));
                }
            });
        }

        let mut state = State {
            f: Some(f),
            out: None,
        };
        unsafe {
            (self.api.horizontal_begin)(
                self.raw,
                trampoline::<F, R>,
                (&raw mut state).cast::<c_void>(),
            );
        }
        state.out
    }

    /// Render a collapsible section header, invoking `f` only when expanded.
    pub fn collapsing<R, F>(&mut self, title: &str, default_open: bool, f: F) -> Option<R>
    where
        F: FnOnce(&mut Ui<'_>) -> R,
    {
        struct State<F, R> {
            f: Option<F>,
            out: Option<R>,
        }
        unsafe extern "C" fn trampoline<F, R>(
            child_ui: *mut c_void,
            api: *const UiApi,
            ud: *mut c_void,
        ) where
            F: FnOnce(&mut Ui<'_>) -> R,
        {
            if child_ui.is_null() || api.is_null() || ud.is_null() {
                return;
            }
            guard_ffi("ui::collapsing", (), || unsafe {
                let state = &mut *(ud as *mut State<F, R>);
                if let Some(f) = state.f.take() {
                    let mut ui = Ui::from_raw(child_ui, &*api);
                    state.out = Some(f(&mut ui));
                }
            });
        }

        let mut state = State {
            f: Some(f),
            out: None,
        };
        with_cstr(title, |title_ptr| unsafe {
            (self.api.collapsing)(
                self.raw,
                title_ptr,
                u8::from(default_open),
                trampoline::<F, R>,
                (&raw mut state).cast::<c_void>(),
            );
        });
        state.out
    }

    /// Lay out `count` equal-width columns (clamped to `1..=8` by the host), invoking
    /// `f(col_idx, ui)` once per column inside a panic-safe trampoline.
    pub fn columns<F>(&mut self, count: usize, mut f: F)
    where
        F: FnMut(usize, &mut Ui<'_>),
    {
        unsafe extern "C" fn trampoline<F>(
            child_ui: *mut c_void,
            api: *const UiApi,
            col_idx: usize,
            ud: *mut c_void,
        ) where
            F: FnMut(usize, &mut Ui<'_>),
        {
            if child_ui.is_null() || api.is_null() || ud.is_null() {
                return;
            }
            guard_ffi("ui::columns", (), || unsafe {
                let cb = &mut *(ud as *mut F);
                let mut ui = Ui::from_raw(child_ui, &*api);
                cb(col_idx, &mut ui);
            });
        }

        unsafe {
            (self.api.columns)(
                self.raw,
                count,
                trampoline::<F>,
                (&raw mut f).cast::<c_void>(),
            );
        }
    }

    /// Render a dark bordered card container spanning the column width.
    pub fn card<R, F>(&mut self, f: F) -> Option<R>
    where
        F: FnOnce(&mut Ui<'_>) -> R,
    {
        struct State<F, R> {
            f: Option<F>,
            out: Option<R>,
        }
        unsafe extern "C" fn trampoline<F, R>(
            child_ui: *mut c_void,
            api: *const UiApi,
            ud: *mut c_void,
        ) where
            F: FnOnce(&mut Ui<'_>) -> R,
        {
            if child_ui.is_null() || api.is_null() || ud.is_null() {
                return;
            }
            guard_ffi("ui::card", (), || unsafe {
                let state = &mut *(ud as *mut State<F, R>);
                if let Some(f) = state.f.take() {
                    let mut ui = Ui::from_raw(child_ui, &*api);
                    state.out = Some(f(&mut ui));
                }
            });
        }

        let mut state = State {
            f: Some(f),
            out: None,
        };
        unsafe {
            (self.api.card_begin)(
                self.raw,
                trampoline::<F, R>,
                (&raw mut state).cast::<c_void>(),
            );
        }
        state.out
    }
}
