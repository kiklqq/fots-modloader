//! Main overlay window, detachable floating tab windows, and `ModLoader` sub-tabs.

use super::chat::{CHAT_FONT_SIZE_MAX, CHAT_FONT_SIZE_MIN, DEFAULT_CHAT_FONT_SIZE};
use super::hud::{draw_pinned_fps_hud, SmoothedHudMetrics};
use super::logs_tab::{draw_logs_tab, LogsUiState};
use super::theme::{apply_theme, draw_flat_tab, OverlayTheme};
use super::ui_api::UI_API;
use super::UiTabEntry;
use crate::host_api;
use crate::plugins::PluginUiRow;
use core::ffi::c_void;
use egui::{Color32, Pos2, RichText, Vec2};
use fots_modloader_abi::UiApi;
use fots_modloader_sdk::safety::guard_ffi;
use std::collections::HashSet;

pub(super) const TAB_MODLOADER: u32 = 0;
pub(super) const TAB_KEY_MODLOADER: &str = "ModLoader";

/// Sub-tabs nested inside the built-in `ModLoader` tab.
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub enum ModLoaderSubtab {
    #[default]
    Overview,
    Logs,
    Settings,
}

pub(super) struct LoaderUiState {
    /// `TAB_MODLOADER` (`0`) = built-in "ModLoader"; other non-zero values select a plugin tab by ID.
    pub(super) active_tab_id: u32,
    /// Active sub-tab inside `ModLoader` (`Overview`, `Logs`, `Settings`).
    pub(super) modloader_subtab: ModLoaderSubtab,
    /// Tab keys/titles currently popped out into standalone windows.
    pub(super) detached_tabs: HashSet<String>,
    /// Keep compact top-left FPS HUD visible (even when F9 main overlay is closed).
    pub(super) pin_fps_hud: bool,
    /// Font size (pt) for the bottom-left `T` Quick Chat HUD (`11.0..=20.0`, default `14.5`).
    pub(super) chat_font_size: f32,
    /// Active overlay theme selected in `ModLoader -> Settings`.
    pub(super) theme: OverlayTheme,
    /// Last theme applied to the `egui::Context` so live switching only applies on change.
    pub(super) applied_theme: OverlayTheme,
    /// EMA-smoothed, 4 Hz display-held HUD metrics.
    pub(super) hud: SmoothedHudMetrics,
    pub(super) cached_plugins: Vec<PluginUiRow>,
    pub(super) logs: LogsUiState,
}

impl Default for LoaderUiState {
    fn default() -> Self {
        Self {
            active_tab_id: TAB_MODLOADER,
            modloader_subtab: ModLoaderSubtab::default(),
            detached_tabs: HashSet::new(),
            pin_fps_hud: false,
            chat_font_size: DEFAULT_CHAT_FONT_SIZE,
            theme: OverlayTheme::default(),
            applied_theme: OverlayTheme::default(),
            hud: SmoothedHudMetrics::default(),
            cached_plugins: Vec::new(),
            logs: LogsUiState::default(),
        }
    }
}

#[derive(Copy, Clone)]
enum TabKind<'a> {
    ModLoader,
    Plugin(&'a UiTabEntry),
}

#[derive(Copy, Clone)]
struct TabView<'a> {
    id: u32,
    key: &'a str,
    title: &'a str,
    kind: TabKind<'a>,
}

fn collect_all_tabs<'a>(plugin_tabs: &'a [UiTabEntry]) -> Vec<TabView<'a>> {
    let mut all = Vec::with_capacity(plugin_tabs.len() + 1);
    all.push(TabView {
        id: TAB_MODLOADER,
        key: TAB_KEY_MODLOADER,
        title: TAB_KEY_MODLOADER,
        kind: TabKind::ModLoader,
    });
    for tab in plugin_tabs {
        all.push(TabView {
            id: tab.id,
            key: tab.title.as_str(),
            title: tab.title.as_str(),
            kind: TabKind::Plugin(tab),
        });
    }
    all
}

fn draw_tab_body(
    ui: &mut egui::Ui,
    state: &mut LoaderUiState,
    tab: TabView<'_>,
    _cursor_forced: bool,
) {
    match tab.kind {
        TabKind::ModLoader => draw_modloader_tab(ui, state),
        TabKind::Plugin(plugin_tab) => {
            egui::ScrollArea::vertical()
                .id_salt(("plugin_tab_scroll", tab.key))
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    guard_ffi(&format!("ui_tab:{}", plugin_tab.title), (), || unsafe {
                        (plugin_tab.draw_cb)(
                            (ui as *mut egui::Ui) as *mut c_void,
                            &UI_API as *const UiApi,
                            plugin_tab.user_data as *mut c_void,
                        );
                    });
                });
        }
    }
}

pub(super) fn draw_overlay_frame(
    ctx: &egui::Context,
    state: &mut LoaderUiState,
    tabs: &[UiTabEntry],
    overlay_visible: bool,
    cursor_forced: bool,
) {
    if state.theme != state.applied_theme {
        apply_theme(ctx, state.theme);
        state.applied_theme = state.theme;
    }

    if state.pin_fps_hud {
        draw_pinned_fps_hud(ctx, &state.hud, overlay_visible, cursor_forced);
    }

    if !overlay_visible {
        return;
    }

    let all_tabs = collect_all_tabs(tabs);
    let mut detach_requests: Vec<String> = Vec::new();
    let mut dock_all_requested = false;

    let first_docked_id = all_tabs
        .iter()
        .find(|t| !state.detached_tabs.contains(t.key))
        .map(|t| t.id);

    let active_is_docked = all_tabs
        .iter()
        .any(|t| t.id == state.active_tab_id && !state.detached_tabs.contains(t.key));
    if !active_is_docked {
        if let Some(id) = first_docked_id {
            state.active_tab_id = id;
        }
    }

    let active_docked_tab = all_tabs
        .iter()
        .copied()
        .find(|t| t.id == state.active_tab_id && !state.detached_tabs.contains(t.key));

    let detached_count = all_tabs
        .iter()
        .filter(|t| state.detached_tabs.contains(t.key))
        .count();

    let has_docked_plugins = all_tabs
        .iter()
        .any(|t| matches!(t.kind, TabKind::Plugin(_)) && !state.detached_tabs.contains(t.key));

    let viewport = ctx.content_rect();
    let default_w = (viewport.width() - 32.0).clamp(640.0, 760.0);
    let default_h = (viewport.height() - 24.0).clamp(440.0, 620.0);

    egui::Window::new("FotS Modloader")
        .id(egui::Id::new("fots_modloader_main_window"))
        .title_bar(false)
        .movable(true)
        .default_pos(Pos2::new(16.0, 12.0))
        .default_size(Vec2::new(default_w, default_h))
        .min_size(Vec2::new(460.0, 260.0))
        .resizable(true)
        .show(ctx, |ui| {
            // Single slim top bar: ModLoader | <Plugins> on left, [↗] (+ Dock All ↙) on right.
            ui.horizontal(|ui| {
                for tab in &all_tabs {
                    if state.detached_tabs.contains(tab.key) {
                        continue;
                    }
                    let is_active = state.active_tab_id == tab.id;
                    let resp = draw_flat_tab(ui, tab.title, is_active);
                    if resp.clicked() {
                        state.active_tab_id = tab.id;
                    }
                    resp.context_menu(|ui| {
                        if ui.button(format!("Pop out '{}' ↗", tab.title)).clicked() {
                            detach_requests.push(tab.key.to_string());
                            ui.close();
                        }
                    });
                    if matches!(tab.kind, TabKind::ModLoader) && has_docked_plugins {
                        ui.separator();
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(active) = active_docked_tab {
                        if ui
                            .small_button("↗")
                            .on_hover_text(format!("Pop out '{}' into its own window", active.title))
                            .clicked()
                        {
                            detach_requests.push(active.key.to_string());
                        }
                    }
                    if detached_count > 0
                        && ui
                            .small_button("Dock All ↙")
                            .on_hover_text("Return all popped-out windows to the main tab bar")
                            .clicked()
                    {
                        dock_all_requested = true;
                    }
                });
            });

            ui.separator();

            if let Some(active) = active_docked_tab {
                draw_tab_body(ui, state, active, cursor_forced);
            } else {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(
                            "All tabs popped out — close any floating window [×] or click Dock All ↙.",
                        )
                        .color(Color32::from_rgb(185, 195, 212)),
                    );
                    ui.add_space(8.0);
                    if ui.button("Dock All ↙").clicked() {
                        dock_all_requested = true;
                    }
                });
                ui.add_space(24.0);
            }
        });

    if dock_all_requested {
        state.detached_tabs.clear();
        if let Some(first) = all_tabs.first() {
            state.active_tab_id = first.id;
        }
    }

    for key in detach_requests {
        state.detached_tabs.insert(key);
        if let Some(next_docked) = all_tabs
            .iter()
            .find(|t| !state.detached_tabs.contains(t.key))
        {
            state.active_tab_id = next_docked.id;
        }
    }

    // Independent movable & resizable floating windows with a sleek compact 1-line title header.
    let mut to_dock: Vec<(u32, String)> = Vec::new();
    let mut detached_idx = 0usize;
    for tab in &all_tabs {
        if !state.detached_tabs.contains(tab.key) {
            continue;
        }
        let mut keep_open = true;
        let cascade = (detached_idx as f32) * 32.0;
        detached_idx += 1;

        egui::Window::new(tab.title)
            .id(egui::Id::new(("fots_detached_tab", tab.key)))
            .title_bar(false)
            .movable(true)
            .default_pos(Pos2::new(756.0 + cascade, 20.0 + cascade))
            .default_size(Vec2::new(548.0, 440.0))
            .min_size(Vec2::new(320.0, 200.0))
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tab.title)
                            .size(13.0)
                            .strong()
                            .color(Color32::from_rgb(0xF2, 0xF4, 0xF8)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("×")
                            .on_hover_text(format!("Dock '{}' back to main window", tab.title))
                            .clicked()
                        {
                            keep_open = false;
                        }
                        if ui
                            .small_button("↙")
                            .on_hover_text(format!("Dock '{}' back to main window", tab.title))
                            .clicked()
                        {
                            keep_open = false;
                        }
                    });
                });
                ui.separator();
                draw_tab_body(ui, state, *tab, cursor_forced);
            });

        if !keep_open {
            to_dock.push((tab.id, tab.key.to_string()));
        }
    }

    for (tab_id, key) in to_dock {
        state.detached_tabs.remove(&key);
        state.active_tab_id = tab_id;
    }

    if state.theme != state.applied_theme {
        apply_theme(ctx, state.theme);
        state.applied_theme = state.theme;
    }
}

fn draw_modloader_tab(ui: &mut egui::Ui, state: &mut LoaderUiState) {
    ui.horizontal(|ui| {
        if draw_flat_tab(
            ui,
            "Overview",
            state.modloader_subtab == ModLoaderSubtab::Overview,
        )
        .clicked()
        {
            state.modloader_subtab = ModLoaderSubtab::Overview;
        }
        if draw_flat_tab(ui, "Logs", state.modloader_subtab == ModLoaderSubtab::Logs).clicked() {
            state.modloader_subtab = ModLoaderSubtab::Logs;
        }
        if draw_flat_tab(
            ui,
            "Settings",
            state.modloader_subtab == ModLoaderSubtab::Settings,
        )
        .clicked()
        {
            state.modloader_subtab = ModLoaderSubtab::Settings;
        }
    });
    ui.separator();

    match state.modloader_subtab {
        ModLoaderSubtab::Overview => draw_modloader_overview(ui, &state.cached_plugins),
        ModLoaderSubtab::Logs => draw_logs_tab(ui, &mut state.logs),
        ModLoaderSubtab::Settings => draw_modloader_settings(ui, state),
    }
}

fn draw_modloader_overview(ui: &mut egui::Ui, plugins: &[PluginUiRow]) {
    let ga_base = host_api::get_game_assembly_base();
    let up_base = host_api::get_unity_player_base();
    let hooks_count = host_api::active_hook_count();

    egui::Grid::new("loader_summary_grid")
        .num_columns(4)
        .spacing([18.0, 3.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Loaded Plugins").weak().small());
            ui.label(RichText::new("Active Hooks").weak().small());
            ui.label(RichText::new("UnityPlayer.dll").weak().small());
            ui.label(RichText::new("GameAssembly.dll").weak().small());
            ui.end_row();

            ui.label(
                RichText::new(format!("{}", plugins.len()))
                    .monospace()
                    .strong(),
            );
            ui.label(RichText::new(format!("{hooks_count}")).monospace().strong());
            ui.label(RichText::new(format!("0x{up_base:X}")).monospace());
            ui.label(RichText::new(format!("0x{ga_base:X}")).monospace());
            ui.end_row();
        });

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(RichText::new("Loaded Mods/*.dll Plugins").strong());

    let table_max_h = (ui.available_height() - 28.0).max(80.0);
    egui::ScrollArea::vertical()
        .id_salt("modloader_plugins_scroll")
        .max_height(table_max_h)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if plugins.is_empty() {
                ui.label(RichText::new("No ABI-compatible plugins loaded from Mods/.").italics());
                return;
            }
            egui::Grid::new("loader_plugins_grid")
                .striped(true)
                .num_columns(6)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Order").strong());
                    ui.label(RichText::new("Name").strong());
                    ui.label(RichText::new("Version").strong());
                    ui.label(RichText::new("File").strong());
                    ui.label(RichText::new("Early").strong());
                    ui.label(RichText::new("Runtime").strong());
                    ui.end_row();

                    for p in plugins {
                        ui.label(format!("{}", p.load_order));
                        ui.label(&p.name);
                        ui.label(&p.version);
                        ui.label(&p.filename);
                        ui.label(p.early_status.as_str());
                        ui.label(p.runtime_status.as_str());
                        ui.end_row();
                    }
                });
        });

    ui.add_space(6.0);
    ui.separator();
    ui.add(
        egui::Label::new(
            RichText::new("F8 Cursor · F9 Overlay · T Chat")
                .weak()
                .small(),
        )
        .extend(),
    );
}

fn draw_modloader_settings(ui: &mut egui::Ui, state: &mut LoaderUiState) {
    ui.heading("Overlay");
    ui.checkbox(&mut state.pin_fps_hud, "Show FPS HUD").on_hover_text(
        "Display a compact FPS & frame-time badge in the top-left corner even when the F9 overlay is closed",
    );

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    ui.heading("Theme");
    ui.horizontal(|ui| {
        if draw_flat_tab(ui, "Minimal Dark", state.theme == OverlayTheme::MinimalDark).clicked() {
            state.theme = OverlayTheme::MinimalDark;
        }
        if draw_flat_tab(ui, "egui Default", state.theme == OverlayTheme::EguiDefault).clicked() {
            state.theme = OverlayTheme::EguiDefault;
        }
    });

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    ui.heading("Chat Settings");
    ui.add(
        egui::Slider::new(
            &mut state.chat_font_size,
            CHAT_FONT_SIZE_MIN..=CHAT_FONT_SIZE_MAX,
        )
        .step_by(0.5)
        .suffix(" pt")
        .text("Chat Font Size"),
    );
    ui.label(
        RichText::new(
            "Press T in multiplayer to open Quick Chat. Supports /me and *action commands.",
        )
        .weak()
        .small(),
    );
}
