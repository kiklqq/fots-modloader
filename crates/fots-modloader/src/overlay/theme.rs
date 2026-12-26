//! Overlay visual themes, typography scale, status colors, and flat borderless tabs.

use crate::log_store;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Pos2, Rect, Sense,
    Shadow, Stroke, Vec2, Visuals,
};
use std::path::Path;
use std::sync::{Arc, OnceLock};

pub(crate) const PROPORTIONAL_FALLBACK_FONT_NAME: &str = "win_cyrillic_proportional";
pub(crate) const MONOSPACE_FALLBACK_FONT_NAME: &str = "win_cyrillic_monospace";

pub(crate) const PROPORTIONAL_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\arial.ttf",
    r"C:\Windows\Fonts\tahoma.ttf",
];

pub(crate) const MONOSPACE_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\consola.ttf",
    r"C:\Windows\Fonts\lucon.ttf",
    r"C:\Windows\Fonts\cour.ttf",
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\arial.ttf",
];

static OVERLAY_FONT_DEFINITIONS: OnceLock<FontDefinitions> = OnceLock::new();

fn load_first_existing_font(candidates: &[&str]) -> Option<Arc<FontData>> {
    for candidate in candidates {
        let path = Path::new(candidate);
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() {
                return Some(Arc::new(FontData::from_owned(bytes)));
            }
        }
    }
    None
}

/// Build `egui::FontDefinitions` with Windows Cyrillic-capable system font fallbacks for both
/// `Proportional` and `Monospace` families (safe graceful fallback to stock `egui` fonts when
/// system fonts are absent on disk).
pub(crate) fn build_overlay_font_definitions(
    prop_candidates: &[&str],
    mono_candidates: &[&str],
) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    if let Some(prop_data) = load_first_existing_font(prop_candidates) {
        fonts
            .font_data
            .insert(PROPORTIONAL_FALLBACK_FONT_NAME.to_owned(), prop_data);
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            // Insert right after the primary font (index 1) so Latin keeps stock egui metrics
            // while Cyrillic and extended Unicode render crisply instead of tofu boxes.
            let idx = 1.min(family.len());
            family.insert(idx, PROPORTIONAL_FALLBACK_FONT_NAME.to_owned());
        }
    }

    if let Some(mono_data) = load_first_existing_font(mono_candidates) {
        fonts
            .font_data
            .insert(MONOSPACE_FALLBACK_FONT_NAME.to_owned(), mono_data);
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            let idx = 1.min(family.len());
            family.insert(idx, MONOSPACE_FALLBACK_FONT_NAME.to_owned());
        }
    }

    fonts
}

/// Install the cached Cyrillic-capable overlay font definitions onto an `egui::Context`.
pub(crate) fn install_overlay_fonts(ctx: &egui::Context) {
    let defs = OVERLAY_FONT_DEFINITIONS.get_or_init(|| {
        build_overlay_font_definitions(PROPORTIONAL_FONT_CANDIDATES, MONOSPACE_FONT_CANDIDATES)
    });
    ctx.set_fonts(defs.clone());
}

/// Selectable overlay visual theme (switchable live in `ModLoader -> Settings`).
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub enum OverlayTheme {
    /// Refined minimalist dark zinc palette inspired by Rerun / Zed / Linear.
    #[default]
    MinimalDark,
    /// Stock `egui::Visuals::dark()` with clean spacing and zero hover-expansion jitter.
    EguiDefault,
}

/// Apply the chosen [`OverlayTheme`] and compact typography scale to an `egui::Context`.
pub fn apply_theme(ctx: &egui::Context, theme: OverlayTheme) {
    let mut style = egui::Style::default();
    style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    style.spacing.button_padding = Vec2::new(6.0, 2.5);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.scroll = egui::style::ScrollStyle {
        floating: false,
        bar_width: 6.0,
        ..egui::style::ScrollStyle::solid()
    };

    style
        .text_styles
        .insert(egui::TextStyle::Heading, egui::FontId::proportional(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(12.5));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(12.5));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
    style
        .text_styles
        .insert(egui::TextStyle::Small, egui::FontId::proportional(10.5));

    let mut visuals = Visuals::dark();

    match theme {
        OverlayTheme::MinimalDark => {
            let bg_window = Color32::from_rgba_unmultiplied(0x14, 0x14, 0x17, 238);
            let border_subtle = Color32::from_rgb(0x2A, 0x2A, 0x32);
            let ctrl_inactive = Color32::from_rgb(0x1E, 0x1E, 0x24);
            let ctrl_inactive_border = Color32::from_rgb(76, 82, 98);
            let ctrl_hover = Color32::from_rgb(0x28, 0x28, 0x30);
            let ctrl_hover_border = Color32::from_rgb(102, 110, 130);
            let ctrl_active = Color32::from_rgb(0x32, 0x32, 0x3C);
            let ctrl_active_border = Color32::from_rgb(122, 132, 156);
            let accent = Color32::from_rgb(0x6C, 0x9B, 0xFF);
            let accent_fill = Color32::from_rgb(0x3B, 0x6F, 0xD8);

            visuals.window_fill = bg_window;
            visuals.panel_fill = bg_window;
            visuals.window_stroke = Stroke::new(1.0, border_subtle);
            visuals.window_shadow = Shadow::NONE;
            visuals.popup_shadow = Shadow::NONE;
            visuals.window_corner_radius = CornerRadius::same(5);
            visuals.faint_bg_color = Color32::from_rgb(0x19, 0x19, 0x1E);
            visuals.extreme_bg_color = Color32::from_rgb(0x0E, 0x0E, 0x11);
            visuals.code_bg_color = Color32::from_rgb(0x1A, 0x1A, 0x20);

            visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(0x14, 0x14, 0x17);
            visuals.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(0x14, 0x14, 0x17);
            visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border_subtle);
            visuals.widgets.noninteractive.fg_stroke =
                Stroke::new(1.0, Color32::from_rgb(0xC8, 0xCD, 0xD8));
            visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);

            visuals.widgets.inactive.bg_fill = ctrl_inactive;
            visuals.widgets.inactive.weak_bg_fill = ctrl_inactive;
            visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, ctrl_inactive_border);
            visuals.widgets.inactive.fg_stroke =
                Stroke::new(1.0, Color32::from_rgb(0xD8, 0xDD, 0xE6));
            visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

            visuals.widgets.hovered.bg_fill = ctrl_hover;
            visuals.widgets.hovered.weak_bg_fill = ctrl_hover;
            visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ctrl_hover_border);
            visuals.widgets.hovered.fg_stroke =
                Stroke::new(1.0, Color32::from_rgb(0xF2, 0xF4, 0xF8));
            visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

            visuals.widgets.active.bg_fill = ctrl_active;
            visuals.widgets.active.weak_bg_fill = ctrl_active;
            visuals.widgets.active.bg_stroke = Stroke::new(1.0, ctrl_active_border);
            visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
            visuals.widgets.active.corner_radius = CornerRadius::same(4);

            visuals.widgets.open.bg_fill = Color32::from_rgb(0x24, 0x24, 0x2C);
            visuals.widgets.open.weak_bg_fill = Color32::from_rgb(0x24, 0x24, 0x2C);
            visuals.widgets.open.bg_stroke = Stroke::new(1.0, ctrl_hover_border);
            visuals.widgets.open.fg_stroke = Stroke::new(1.0, Color32::from_rgb(0xF2, 0xF4, 0xF8));
            visuals.widgets.open.corner_radius = CornerRadius::same(4);

            visuals.selection.bg_fill = accent_fill;
            visuals.selection.stroke = Stroke::new(1.0, accent);
            visuals.hyperlink_color = accent;
        }
        OverlayTheme::EguiDefault => {}
    }

    // Zero widget expansion in BOTH themes prevents any hover/click tab jitter.
    visuals.widgets.noninteractive.expansion = 0.0;
    visuals.widgets.inactive.expansion = 0.0;
    visuals.widgets.hovered.expansion = 0.0;
    visuals.widgets.active.expansion = 0.0;
    visuals.widgets.open.expansion = 0.0;

    style.visuals = visuals;
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);
}

/// Apply the default overlay theme and Cyrillic-capable system font fallback once on
/// `egui::Context` initialization.
pub(crate) fn apply_overlay_theme(ctx: &egui::Context) {
    install_overlay_fonts(ctx);
    apply_theme(ctx, OverlayTheme::default());
}

/// Flat, borderless underline tab with fixed padding so width never shifts on hover or click.
pub(crate) fn draw_flat_tab(ui: &mut egui::Ui, title: &str, is_active: bool) -> egui::Response {
    const PAD_X: f32 = 6.0;
    const PAD_Y: f32 = 2.0;
    let galley = egui::WidgetText::from(title).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let desired = Vec2::new(galley.size().x + PAD_X * 2.0, galley.size().y + PAD_Y * 2.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(
                rect,
                CornerRadius::same(4),
                Color32::from_rgb(0x23, 0x23, 0x2B),
            );
        }
        let text_color = if is_active {
            Color32::from_rgb(0xF2, 0xF4, 0xF8)
        } else if response.hovered() {
            Color32::from_rgb(0xCF, 0xD4, 0xDE)
        } else {
            Color32::from_rgb(0x88, 0x8E, 0x9C)
        };
        let text_pos = Pos2::new(rect.left() + PAD_X, rect.center().y - galley.size().y * 0.5);
        painter.galley(text_pos, galley, text_color);
        if is_active {
            let underline = Rect::from_min_max(
                Pos2::new(rect.left() + 5.0, rect.bottom() - 1.5),
                Pos2::new(rect.right() - 5.0, rect.bottom()),
            );
            painter.rect_filled(
                underline,
                CornerRadius::same(1),
                Color32::from_rgb(0x5E, 0x8C, 0xE8),
            );
        }
    }
    response
}

/// Color-code FPS for high-contrast HUD display: green >=60, yellow 40..59, red <40.
pub(super) fn fps_color(fps: f32) -> Color32 {
    if fps >= 60.0 {
        Color32::from_rgb(80, 225, 120)
    } else if fps >= 40.0 {
        Color32::from_rgb(245, 205, 75)
    } else {
        Color32::from_rgb(245, 90, 90)
    }
}

/// Color-code structured log severity levels for the live Logs view.
pub(super) fn level_color(level: u8) -> Color32 {
    match level {
        log_store::LVL_ERROR => Color32::from_rgb(245, 95, 95),
        log_store::LVL_WARN => Color32::from_rgb(245, 195, 75),
        log_store::LVL_INFO => Color32::from_rgb(225, 228, 235),
        log_store::LVL_DEBUG => Color32::from_rgb(95, 210, 235),
        _ => Color32::from_rgb(145, 150, 160),
    }
}
