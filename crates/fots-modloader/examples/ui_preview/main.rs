//! Offscreen DX11 + `egui-directx11` screenshot harness for `fots-loader` overlay UI.
//!
//! Renders 5 real DX11 frames into `target/ui-preview/*.png` without launching the
//! game or adding external runtime crates.

mod dx11_png;
mod fixtures;

use dx11_png::{encode_rgba_png, paint_game_backdrop, OffscreenDx11, HEIGHT, WIDTH};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use fixtures::{
    draw_multiplayer_preview_tab, draw_profiler_preview_tab, populate_sample_logs, sample_plugins,
    MpPreviewState,
};
use modloader::host_api;
use modloader::overlay::preview::{
    apply_theme, ModLoaderSubtab, OverlayTheme, PreviewChatHud, PreviewState, PreviewTab,
    TAB_MODLOADER,
};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn make_raw_input(time_sec: f64, events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(WIDTH as f32, HEIGHT as f32),
        )),
        time: Some(time_sec),
        modifiers: Modifiers::NONE,
        events,
        ..RawInput::default()
    }
}

fn render_shot(
    dx11: &mut OffscreenDx11,
    out_path: &Path,
    theme: OverlayTheme,
    mut draw_frame: impl FnMut(&egui::Context, usize),
    frame_events: impl Fn(usize) -> Vec<Event>,
    total_frames: usize,
) -> Result<(), String> {
    let ctx = egui::Context::default();
    apply_theme(&ctx, theme);

    let mut captured: Option<Vec<u8>> = None;
    for frame_idx in 0..total_frames {
        let is_last = frame_idx + 1 == total_frames;
        let raw_input = make_raw_input((frame_idx as f64) * 0.016, frame_events(frame_idx));
        let full_output = ctx.run_ui(raw_input, |ui| {
            paint_game_backdrop(ui.ctx());
            draw_frame(ui.ctx(), frame_idx);
        });
        captured = dx11.render_and_capture(&ctx, full_output, is_last)?;
    }

    let rgba = captured.ok_or_else(|| "capture frame produced no pixel buffer".to_string())?;
    let png = encode_rgba_png(WIDTH, HEIGHT, &rgba);
    fs::write(out_path, &png)
        .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
    println!(
        "wrote {} ({}x{}, {} bytes)",
        out_path.display(),
        WIDTH,
        HEIGHT,
        png.len()
    );
    Ok(())
}

fn pointer_press_event(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn pointer_release_event(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn main() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out_dir = manifest_dir
        .join("..")
        .join("..")
        .join("target")
        .join("ui-preview");
    fs::create_dir_all(&out_dir)
        .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;

    host_api::set_unity_player_base(0x0000_7FF9_A210_0000);
    host_api::set_game_assembly_base(0x0000_7FF9_5400_0000);
    populate_sample_logs();

    let mut dx11 = OffscreenDx11::new(WIDTH, HEIGHT)?;
    let mut mp_state = MpPreviewState::default();
    let tabs = vec![
        PreviewTab {
            id: 1,
            title: "Profiler".to_string(),
            draw_cb: draw_profiler_preview_tab,
            user_data: 0,
        },
        PreviewTab {
            id: 2,
            title: "Multiplayer".to_string(),
            draw_cb: draw_multiplayer_preview_tab,
            user_data: (&mut mp_state as *mut MpPreviewState) as usize,
        },
    ];

    // 1. ModLoader -> Overview (Minimal Dark)
    {
        let mut state = PreviewState::default();
        state.set_theme(OverlayTheme::MinimalDark);
        state.set_active_tab(TAB_MODLOADER);
        state.set_modloader_subtab(ModLoaderSubtab::Overview);
        state.set_plugins(sample_plugins());
        state.set_metrics(13.8889, 4.62);
        render_shot(
            &mut dx11,
            &out_dir.join("01-modloader-overview.png"),
            OverlayTheme::MinimalDark,
            |ctx, _| state.draw(ctx, &tabs, true, false),
            |_| Vec::new(),
            4,
        )?;
    }

    // 2. ModLoader -> Settings (Show FPS HUD, Theme, Chat Font Size)
    {
        let mut state = PreviewState::default();
        state.set_theme(OverlayTheme::MinimalDark);
        state.set_active_tab(TAB_MODLOADER);
        state.set_modloader_subtab(ModLoaderSubtab::Settings);
        state.set_show_fps_hud(false);
        state.set_chat_font_size(14.5);
        state.set_plugins(sample_plugins());
        state.set_metrics(13.8889, 4.62);
        render_shot(
            &mut dx11,
            &out_dir.join("02-modloader-settings.png"),
            OverlayTheme::MinimalDark,
            |ctx, _| state.draw(ctx, &tabs, true, false),
            |_| Vec::new(),
            4,
        )?;
    }

    // 3. ModLoader -> Logs (Minimal Dark)
    {
        let mut state = PreviewState::default();
        state.set_theme(OverlayTheme::MinimalDark);
        state.set_active_tab(TAB_MODLOADER);
        state.set_modloader_subtab(ModLoaderSubtab::Logs);
        state.set_plugins(sample_plugins());
        state.set_metrics(13.8889, 4.62);
        render_shot(
            &mut dx11,
            &out_dir.join("03-modloader-logs.png"),
            OverlayTheme::MinimalDark,
            |ctx, _| state.draw(ctx, &tabs, true, false),
            |_| Vec::new(),
            4,
        )?;
    }

    // 4. MinimalDark main window + compact-titlebar detached Multiplayer window side-by-side
    {
        let mut state = PreviewState::default();
        state.set_theme(OverlayTheme::MinimalDark);
        state.set_active_tab(TAB_MODLOADER);
        state.set_modloader_subtab(ModLoaderSubtab::Overview);
        state.set_plugins(sample_plugins());
        state.set_metrics(13.8889, 4.62);

        // Resize the main window via its bottom-right grip while it is alone on screen (width
        // ~500px, x: 20..520), then pop out `Multiplayer` so the detached window sits cleanly on
        // the right half (x: 540..1100) with zero overlap in the 1100x660 frame.
        let main_corner = Cell::new(Pos2::new(736.0, 290.0));
        render_shot(
            &mut dx11,
            &out_dir.join("04-detached-mp.png"),
            OverlayTheme::MinimalDark,
            |ctx, frame_idx| {
                if frame_idx == 6 {
                    state.detach_tab("Multiplayer");
                }
                state.draw(ctx, &tabs, true, false);
                if frame_idx == 1 {
                    if let Some(r) =
                        ctx.memory(|m| m.area_rect(egui::Id::new("fots_modloader_main_window")))
                    {
                        main_corner.set(Pos2::new(r.right() - 3.0, r.bottom() - 3.0));
                    }
                }
            },
            |frame_idx| {
                let corner = main_corner.get();
                let target = Pos2::new(520.0, corner.y + 40.0);
                match frame_idx {
                    // Hover -> press -> drag while pressed -> release
                    2 => vec![Event::PointerMoved(corner)],
                    3 => pointer_press_event(corner),
                    4 => vec![Event::PointerMoved(target)],
                    5 => pointer_release_event(target),
                    // Park pointer off-window so no hover artifact lingers in the screenshot
                    7 => vec![Event::PointerMoved(Pos2::new(1095.0, 655.0))],
                    _ => Vec::new(),
                }
            },
            10,
        )?;
    }

    // 5. F9 main overlay CLOSED + bottom-left T Quick Chat at 14.5pt with normal + /me + * actions
    {
        let mut state = PreviewState::default();
        state.set_theme(OverlayTheme::MinimalDark);
        state.set_metrics(13.8889, 4.62);

        let now = Instant::now();
        let mut chat = PreviewChatHud::default();
        chat.set_font_size(14.5);
        chat.push_line(
            "Host",
            "spawn synced, heading to east corridor",
            now - Duration::from_secs(4),
        );
        chat.push_line(
            "Mina",
            "/me waves toward the security camera",
            now - Duration::from_secs(3),
        );
        chat.push_line(
            "Kai",
            "*checks the elevator keycard panel*",
            now - Duration::from_secs(2),
        );
        chat.push_line(
            "Mina",
            "found the yellow keycard in lab B2",
            now - Duration::from_secs(1),
        );
        chat.set_input_open(true, "/me opens the airlock door", true);

        render_shot(
            &mut dx11,
            &out_dir.join("05-quick-chat.png"),
            OverlayTheme::MinimalDark,
            |ctx, _| {
                state.draw(ctx, &tabs, false, false);
                chat.draw(ctx, now);
            },
            |_| Vec::new(),
            4,
        )?;
    }

    Ok(())
}
