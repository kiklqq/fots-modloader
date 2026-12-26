//! EMA-smoothed FPS/frame-time metrics and the optional top-left pinned FPS HUD badge.

use super::theme::fps_color;
use egui::{Color32, CornerRadius, Frame, Margin, Pos2, RichText, Stroke};

const HUD_DISPLAY_INTERVAL_SEC: f64 = 0.25;
const HUD_EMA_ALPHA: f32 = 0.15;

/// EMA-smoothed, 4 Hz (250 ms) cadence-held HUD readout metrics.
///
/// Raw per-frame `PRESENT_FRAME_MS_BITS` and `GPU_FRAME_MS_BITS` stay untouched so
/// plugin ring buffers and benchmark snapshots keep full per-frame precision.
#[derive(Debug, Default, Copy, Clone)]
pub(super) struct SmoothedHudMetrics {
    pub(super) ema_present_ms: f32,
    ema_gpu_ms: f32,
    has_present: bool,
    has_gpu: bool,
    last_publish_sec: f64,
    has_published: bool,
    pub(super) display_fps: f32,
    pub(super) display_frame_ms: f32,
    pub(super) display_gpu_ms: f32,
}

impl SmoothedHudMetrics {
    pub(super) fn update(&mut self, now_sec: f64, raw_present_ms: f32, raw_gpu_ms: f32) {
        if raw_present_ms.is_finite() && raw_present_ms > 0.001 && raw_present_ms < 5_000.0 {
            if !self.has_present {
                self.ema_present_ms = raw_present_ms;
                self.has_present = true;
            } else {
                self.ema_present_ms += HUD_EMA_ALPHA * (raw_present_ms - self.ema_present_ms);
            }
        }
        if raw_gpu_ms.is_finite() && raw_gpu_ms > 0.001 && raw_gpu_ms < 5_000.0 {
            if !self.has_gpu {
                self.ema_gpu_ms = raw_gpu_ms;
                self.has_gpu = true;
            } else {
                self.ema_gpu_ms += HUD_EMA_ALPHA * (raw_gpu_ms - self.ema_gpu_ms);
            }
        }

        let should_publish = (!self.has_published && (self.has_present || self.has_gpu))
            || (self.has_published && now_sec < self.last_publish_sec)
            || (self.has_published
                && (now_sec - self.last_publish_sec) >= HUD_DISPLAY_INTERVAL_SEC);

        if should_publish {
            self.display_frame_ms = self.ema_present_ms;
            self.display_fps = if self.ema_present_ms > 0.001 {
                1000.0 / self.ema_present_ms
            } else {
                0.0
            };
            self.display_gpu_ms = self.ema_gpu_ms;
            self.last_publish_sec = now_sec;
            self.has_published = true;
        }
    }
}

fn draw_cursor_badge(ui: &mut egui::Ui, cursor_forced: bool) {
    let (label, fg, bg, border) = if cursor_forced {
        (
            "F8: Cursor FREE",
            Color32::from_rgb(110, 240, 175),
            Color32::from_rgba_unmultiplied(24, 72, 54, 210),
            Color32::from_rgb(65, 195, 130),
        )
    } else {
        (
            "F8: Game",
            Color32::from_rgb(175, 185, 202),
            Color32::from_rgba_unmultiplied(32, 37, 48, 200),
            Color32::from_rgb(64, 74, 92),
        )
    };
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).color(fg).strong().size(11.5));
        });
}

pub(super) fn draw_pinned_fps_hud(
    ctx: &egui::Context,
    hud: &SmoothedHudMetrics,
    interactive: bool,
    cursor_forced: bool,
) {
    let frame = Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(12, 15, 22, 205))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(72, 86, 110, 175),
        ))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 5));

    egui::Window::new("fots_pinned_fps_hud")
        .id(egui::Id::new("fots_pinned_fps_hud"))
        .title_bar(false)
        .resizable(false)
        .auto_sized()
        .default_pos(Pos2::new(14.0, 14.0))
        .movable(interactive)
        .interactable(interactive)
        .frame(frame)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new(format!("{:.0}", hud.display_fps))
                        .size(24.0)
                        .monospace()
                        .strong()
                        .color(fps_color(hud.display_fps)),
                );
                ui.label(
                    RichText::new("FPS")
                        .size(12.0)
                        .strong()
                        .color(Color32::from_rgb(175, 186, 204)),
                );
                ui.label(
                    RichText::new("|")
                        .color(Color32::from_rgb(75, 86, 106))
                        .size(13.0),
                );
                ui.label(
                    RichText::new(format!(
                        "{:.1} ms  |  GPU {:.1} ms",
                        hud.display_frame_ms, hud.display_gpu_ms
                    ))
                    .monospace()
                    .size(12.5)
                    .color(Color32::from_rgb(214, 222, 235)),
                );
                if cursor_forced {
                    ui.label(
                        RichText::new("|")
                            .color(Color32::from_rgb(75, 86, 106))
                            .size(13.0),
                    );
                    draw_cursor_badge(ui, true);
                }
            });
        });
}
