//! Live `ModLoader -> Logs` sub-tab with source/level/search filtering and runtime SDK log config.

use super::theme::level_color;
use crate::log_store::{self, LogEntry, LogFilter};
use egui::{Color32, RichText};
use fots_modloader_sdk::logging::{self, Level, LogFormat, SdkLogConfig};

const DEFAULT_CONFIG_MODS: [&str; 4] = ["sdk", "portable", "profiler", "multiplayer"];

const LEVEL_CHOICES: [(u8, &str, Level); 5] = [
    (log_store::LVL_TRACE, "TRACE", Level::TRACE),
    (log_store::LVL_DEBUG, "DEBUG", Level::DEBUG),
    (log_store::LVL_INFO, "INFO", Level::INFO),
    (log_store::LVL_WARN, "WARN", Level::WARN),
    (log_store::LVL_ERROR, "ERROR", Level::ERROR),
];

pub(super) struct LogsUiState {
    pub(super) filter: LogFilter,
    auto_scroll: bool,
    cached_rev: u64,
    pub(super) cached_entries: Vec<LogEntry>,
    pub(super) cached_sources: Vec<String>,
    config_draft: SdkLogConfig,
    config_synced: bool,
    config_status: Option<(String, bool)>,
    copied_notice_frames: u32,
}

impl Default for LogsUiState {
    fn default() -> Self {
        Self {
            filter: LogFilter::default(),
            auto_scroll: true,
            cached_rev: u64::MAX,
            cached_entries: Vec::new(),
            cached_sources: Vec::new(),
            config_draft: SdkLogConfig::default(),
            config_synced: false,
            config_status: None,
            copied_notice_frames: 0,
        }
    }
}

fn draw_level_combo(ui: &mut egui::Ui, id_salt: &str, current: &mut Level) -> bool {
    let mut changed = false;
    let selected = logging::level_to_upper(*current);
    egui::ComboBox::from_id_salt(id_salt)
        .width(72.0)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            for &(_, label, lvl) in &LEVEL_CHOICES {
                if ui.selectable_value(current, lvl, label).changed() {
                    changed = true;
                }
            }
        });
    changed
}

pub(super) fn draw_logs_tab(ui: &mut egui::Ui, state: &mut LogsUiState) {
    if !state.config_synced {
        state.config_draft = log_store::current_config();
        state.config_synced = true;
    }

    let current_rev = log_store::revision();
    if current_rev != state.cached_rev {
        if let Some((rev, entries)) = log_store::try_snapshot() {
            state.cached_rev = rev;
            state.cached_sources = log_store::distinct_sources(&entries);
            state.cached_entries = entries;
        }
    }

    let filtered_count = log_store::filter_entries(&state.cached_entries, &state.filter).len();
    let total_count = state.cached_entries.len();

    // Top control bar: Source filter, Min level, Search + [x], Live auto-scroll, Clear, Copy, count
    ui.horizontal_wrapped(|ui| {
        let selected_src = state.filter.source.as_deref().unwrap_or("All");
        egui::ComboBox::from_id_salt("logs_source_filter")
            .width(105.0)
            .selected_text(format!("Mod: {selected_src}"))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.filter.source, None, "All");
                for src in &state.cached_sources {
                    ui.selectable_value(&mut state.filter.source, Some(src.clone()), src.as_str());
                }
            });

        egui::ComboBox::from_id_salt("logs_min_level_filter")
            .width(76.0)
            .selected_text(LogEntry::level_label(state.filter.min_level))
            .show_ui(ui, |ui| {
                for &(lvl_u8, label, _) in &LEVEL_CHOICES {
                    ui.selectable_value(&mut state.filter.min_level, lvl_u8, label);
                }
            });

        ui.add(
            egui::TextEdit::singleline(&mut state.filter.search)
                .hint_text("Search...")
                .desired_width(135.0),
        );
        if ui
            .add_enabled(!state.filter.search.is_empty(), egui::Button::new("x"))
            .on_hover_text("Clear search")
            .clicked()
        {
            state.filter.search.clear();
        }

        ui.checkbox(&mut state.auto_scroll, "Live")
            .on_hover_text("Auto-scroll to newest log lines");

        if ui.button("Clear").clicked() {
            log_store::clear();
            state.cached_entries.clear();
            state.cached_sources.clear();
            state.cached_rev = log_store::revision();
        }

        if ui.button("Copy Filtered").clicked() {
            let matching = log_store::filter_entries(&state.cached_entries, &state.filter);
            let text = log_store::format_entries_for_copy(&matching);
            ui.ctx().copy_text(text);
            state.copied_notice_frames = 90;
        }

        ui.label(
            RichText::new(format!("showing {filtered_count} / {total_count}"))
                .weak()
                .small(),
        );
        if state.copied_notice_frames > 0 {
            state.copied_notice_frames -= 1;
            ui.label(
                RichText::new("Copied")
                    .color(Color32::from_rgb(95, 220, 120))
                    .small(),
            );
        }
    });

    // Collapsible SDK runtime log config bar
    egui::CollapsingHeader::new("Log Config (Mods/data/sdk/config.toml)")
        .default_open(false)
        .show(ui, |ui| {
            let mut runtime_changed = false;

            ui.horizontal_wrapped(|ui| {
                ui.label("Format:");
                if ui
                    .selectable_value(
                        &mut state.config_draft.format,
                        LogFormat::JsonLines,
                        "JSONL",
                    )
                    .changed()
                {
                    runtime_changed = true;
                }
                if ui
                    .selectable_value(&mut state.config_draft.format, LogFormat::PlainText, "Text")
                    .changed()
                {
                    runtime_changed = true;
                }

                ui.separator();
                if ui
                    .checkbox(&mut state.config_draft.dedup, "Dedup")
                    .changed()
                {
                    runtime_changed = true;
                }

                ui.separator();
                ui.label("Default:");
                if draw_level_combo(
                    ui,
                    "logs_cfg_default_level",
                    &mut state.config_draft.default_level,
                ) {
                    runtime_changed = true;
                }

                ui.separator();
                if ui.button("Save config.toml").clicked() {
                    match log_store::save_current_config(&state.config_draft) {
                        Ok(path) => {
                            state.config_status =
                                Some((format!("Saved {}", path.display()), false));
                        }
                        Err(err) => {
                            state.config_status = Some((format!("Save failed: {err}"), true));
                        }
                    }
                }
            });

            // Per-mod runtime level dropdowns
            ui.horizontal_wrapped(|ui| {
                let default_lvl = state.config_draft.default_level;
                let mut mod_keys: Vec<String> = DEFAULT_CONFIG_MODS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();
                for key in state.config_draft.levels.keys() {
                    if !mod_keys.iter().any(|k| k.eq_ignore_ascii_case(key)) {
                        mod_keys.push(key.clone());
                    }
                }
                for mod_key in mod_keys {
                    let mut lvl = state
                        .config_draft
                        .levels
                        .get(&mod_key)
                        .copied()
                        .unwrap_or(default_lvl);
                    ui.label(format!("{mod_key}:"));
                    if draw_level_combo(ui, &format!("logs_cfg_mod_{mod_key}"), &mut lvl) {
                        state.config_draft.levels.insert(mod_key.clone(), lvl);
                        logging::set_mod_level(&mod_key, lvl);
                        runtime_changed = true;
                    }
                }
            });

            if runtime_changed {
                log_store::update_config(state.config_draft.clone());
            }

            if let Some((msg, is_err)) = &state.config_status {
                let color = if *is_err {
                    Color32::from_rgb(245, 95, 95)
                } else {
                    Color32::from_rgb(95, 220, 120)
                };
                ui.label(RichText::new(msg).color(color).small());
            }
        });

    ui.separator();

    // Re-filter after potential clear button above so we never hold stale refs.
    let display_rows = log_store::filter_entries(&state.cached_entries, &state.filter);
    egui::ScrollArea::vertical()
        .id_salt("live_logs_scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(state.auto_scroll)
        .show(ui, |ui| {
            if display_rows.is_empty() {
                ui.label(RichText::new("No matching log entries.").weak().italics());
                return;
            }
            for entry in &display_rows {
                ui.label(
                    RichText::new(entry.format_line())
                        .monospace()
                        .size(11.5)
                        .color(level_color(entry.level)),
                );
            }
        });
}
