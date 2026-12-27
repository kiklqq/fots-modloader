//! Integration test proving a plugin built on `fots_modloader_sdk::prelude` + `export_plugin!`
//! compiles cleanly under `#![deny(unsafe_code)]` with zero `unsafe` in user code.

#![deny(unsafe_code)]

use fots_modloader_sdk::prelude::*;

struct ZeroUnsafeMod {
    frames: u64,
    last_chars: usize,
    cached_gm: Option<WeakObject<GameManager<'static>>>,
}

impl Plugin for ZeroUnsafeMod {
    const META: PluginMeta = PluginMeta::new("Zero Unsafe Mod", "0.0.1")
        .load_order(50)
        .with_ui_tab("Zero Unsafe");

    fn init(ctx: &PluginContext) -> Result<Self, Box<dyn std::error::Error>> {
        ctx.info("initializing zero-unsafe mod");
        info!("host-routed macro works without unsafe");
        Ok(Self {
            frames: 0,
            last_chars: 0,
            cached_gm: None,
        })
    }

    fn on_update(&mut self, game: &MainThread, _dt_secs: f32, _ctx: &PluginContext) {
        self.frames += 1;
        if let Some(gm) = game.game_manager() {
            self.cached_gm = Some(gm.weak());
            let _ = gm.is_playing();
            let _ = gm.down();
        }
        self.last_chars = game.find_objects::<Character<'static>>(true).len();
        let _ = BoehmGc::sample(game);
    }

    fn on_ui(&mut self, ui: &mut Ui<'_>, _ctx: &PluginContext) {
        ui.heading("Zero Unsafe Mod");
        ui.colored_label(
            Color32::GREEN,
            &format!("Frames: {} | Characters: {}", self.frames, self.last_chars),
        );
        ui.card(|u| {
            u.label("Inside card");
        });
    }
}

export_plugin!(ZeroUnsafeMod);

#[test]
fn deny_unsafe_plugin_exports_valid_metadata() {
    assert_eq!(ZeroUnsafeMod::META.name, "Zero Unsafe Mod");
    assert_eq!(ZeroUnsafeMod::META.version, "0.0.1");
    assert_eq!(ZeroUnsafeMod::META.load_order, 50);
    assert_eq!(ZeroUnsafeMod::META.ui_tab, Some("Zero Unsafe"));
}
