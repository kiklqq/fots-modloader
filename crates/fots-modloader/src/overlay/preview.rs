//! Minimal offscreen preview facade for rendering the real overlay UI in standalone examples.

pub use super::{ModLoaderSubtab, OverlayTheme, UI_API, apply_theme};
pub const TAB_MODLOADER: u32 = super::tabs::TAB_MODLOADER;

use super::UiTabEntry;
use super::chat::{ChatHudState, DEFAULT_CHAT_FONT_SIZE, draw_chat_hud_with_state};
use super::tabs::{LoaderUiState, draw_overlay_frame};
use crate::plugins::PluginUiRow;
use fots_modloader_abi::UiTabDrawFn;
use std::time::Instant;

pub struct PreviewTab {
    pub id: u32,
    pub title: String,
    pub draw_cb: UiTabDrawFn,
    pub user_data: usize,
}

#[derive(Default)]
pub struct PreviewState {
    inner: LoaderUiState,
}

impl PreviewState {
    pub fn set_theme(&mut self, theme: OverlayTheme) {
        self.inner.theme = theme;
    }

    pub fn set_active_tab(&mut self, tab_id: u32) {
        self.inner.active_tab_id = tab_id;
    }

    pub fn set_modloader_subtab(&mut self, subtab: ModLoaderSubtab) {
        self.inner.modloader_subtab = subtab;
    }

    pub fn set_show_fps_hud(&mut self, show: bool) {
        self.inner.pin_fps_hud = show;
    }

    pub fn set_chat_font_size(&mut self, size: f32) {
        self.inner.chat_font_size = size;
    }

    pub fn detach_tab(&mut self, title: &str) {
        self.inner.detached_tabs.insert(title.to_string());
    }

    pub fn set_plugins(&mut self, plugins: Vec<PluginUiRow>) {
        self.inner.cached_plugins = plugins;
    }

    pub fn set_metrics(&mut self, present_ms: f32, gpu_ms: f32) {
        self.inner.hud.update(1.0, present_ms, gpu_ms);
    }

    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        tabs: &[PreviewTab],
        overlay_visible: bool,
        cursor_forced: bool,
    ) {
        let entries: Vec<UiTabEntry> = tabs
            .iter()
            .map(|t| UiTabEntry {
                id: t.id,
                title: t.title.clone(),
                draw_cb: t.draw_cb,
                user_data: t.user_data,
            })
            .collect();
        draw_overlay_frame(
            ctx,
            &mut self.inner,
            &entries,
            overlay_visible,
            cursor_forced,
        );
    }
}

pub struct PreviewChatHud {
    inner: ChatHudState,
    font_size: f32,
}

impl Default for PreviewChatHud {
    fn default() -> Self {
        Self {
            inner: ChatHudState::default(),
            font_size: DEFAULT_CHAT_FONT_SIZE,
        }
    }
}

impl PreviewChatHud {
    pub fn set_font_size(&mut self, size: f32) {
        self.font_size = size;
    }

    pub fn push_line(&mut self, sender: &str, text: &str, now: Instant) {
        self.inner
            .push_line(sender.to_string(), text.to_string(), now);
    }

    pub fn set_input_open(&mut self, open: bool, buf: &str, focus: bool) {
        self.inner.input_open = open;
        self.inner.input_buf = buf.to_string();
        self.inner.just_opened = focus;
    }

    pub fn draw(&mut self, ctx: &egui::Context, now: Instant) {
        let _ = draw_chat_hud_with_state(ctx, &mut self.inner, now, self.font_size);
    }
}
