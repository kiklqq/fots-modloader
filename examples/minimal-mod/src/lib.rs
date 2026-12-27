//! Minimal drop-in `Mods/minimal_mod.dll` plugin built on the safe `fots-modloader-sdk` API.
//!
//! Compiles with `#![deny(unsafe_code)]` — zero `unsafe`, zero `extern "C"`, and zero direct
//! `fots-modloader-abi` or IL2CPP imports.

#![deny(unsafe_code)]

use fots_modloader_sdk::prelude::*;

struct MinimalMod {
    probe_done: bool,
    update_frames: u64,
    last_char_count: usize,
    last_gravity: Option<Vector3>,
}

impl Plugin for MinimalMod {
    const META: PluginMeta = PluginMeta::new("Minimal Mod", "0.0.1")
        .load_order(100)
        .with_ui_tab("Minimal Mod");

    fn init(ctx: &PluginContext) -> Result<Self, Box<dyn std::error::Error>> {
        ctx.info("initialized minimal-mod example plugin");
        Ok(Self {
            probe_done: false,
            update_frames: 0,
            last_char_count: 0,
            last_gravity: None,
        })
    }

    fn on_update(&mut self, game: &MainThread, _dt_secs: f32, ctx: &PluginContext) {
        self.update_frames += 1;
        if self.probe_done {
            return;
        }
        self.probe_done = true;

        if let Some(gm) = game.game_manager() {
            match gm.down() {
                Ok(down) => {
                    self.last_gravity = Some(down);
                    ctx.info(format!(
                        "GameManager::down() = ({:.2}, {:.2}, {:.2})",
                        down.x, down.y, down.z
                    ));
                }
                Err(err) => ctx.error(format!("GameManager::down() failed: {err}")),
            }
        } else {
            ctx.warn("GameManager singleton not ready yet");
        }

        let chars = game.find_objects::<Character<'_>>(true);
        self.last_char_count = chars.len();
        ctx.info(format!(
            "found {} Proto.Character object(s) on frame {}",
            self.last_char_count, self.update_frames
        ));
    }

    fn on_ui(&mut self, ui: &mut Ui<'_>, _ctx: &PluginContext) {
        ui.heading("Minimal Mod Example");
        ui.label(&format!(
            "Update frames: {} | Last character count: {}",
            self.update_frames, self.last_char_count
        ));
        if let Some(down) = self.last_gravity {
            ui.colored_label(
                Color32::MUTED,
                &format!("Gravity: ({:.2}, {:.2}, {:.2})", down.x, down.y, down.z),
            );
        }
        if ui.button("Re-run probe") {
            self.probe_done = false;
        }
    }

    fn shutdown(&mut self, ctx: &PluginContext) {
        ctx.info(format!(
            "shutting down minimal-mod after {} update frame(s)",
            self.update_frames
        ));
    }
}

export_plugin!(MinimalMod);
