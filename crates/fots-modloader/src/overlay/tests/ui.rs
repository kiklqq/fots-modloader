use super::{find_text_rect_in_shapes, primary_click_events};
use crate::log_store;
use crate::overlay::UiTabEntry;
use crate::overlay::hud::SmoothedHudMetrics;
use crate::overlay::tabs::{
    LoaderUiState, ModLoaderSubtab, TAB_KEY_MODLOADER, TAB_MODLOADER, draw_overlay_frame,
};
use crate::overlay::theme::{apply_overlay_theme, fps_color};
use crate::plugins::{PhaseStatus, PluginUiRow};
use core::ffi::c_void;
use egui::{Color32, Event, Pos2, RawInput, Rect, Vec2};
use fots_modloader_abi::UiApi;
use std::ffi::CString;
use std::sync::atomic::{AtomicU32, Ordering};

struct TestWidgetState {
    checked: u8,
    float_val: f32,
    int_val: i32,
    text_buf: [u8; 64],
    text_len: usize,
    horizontal_ran: bool,
    collapsing_ran: bool,
    columns_seen: Vec<usize>,
    cards_drawn: usize,
}

unsafe extern "C" fn card_body_cb(ui: *mut c_void, api: *const UiApi, user_data: *mut c_void) {
    unsafe {
        let state = &mut *(user_data as *mut TestWidgetState);
        let api = &*api;
        state.cards_drawn += 1;
        let lbl = CString::new("Grid Cell").unwrap();
        (api.label)(ui, lbl.as_ptr());
    }
}

unsafe extern "C" fn column_cell_cb(
    ui: *mut c_void,
    api: *const UiApi,
    col_idx: usize,
    user_data: *mut c_void,
) {
    unsafe {
        let state = &mut *(user_data as *mut TestWidgetState);
        let api = &*api;
        state.columns_seen.push(col_idx);
        (api.card_begin)(ui, card_body_cb, user_data);
    }
}

unsafe extern "C" fn child_horizontal_cb(
    ui: *mut c_void,
    api: *const UiApi,
    user_data: *mut c_void,
) {
    unsafe {
        let state = &mut *(user_data as *mut TestWidgetState);
        let api = &*api;
        state.horizontal_ran = true;
        let lbl = CString::new("Horizontal child").unwrap();
        let btn = CString::new("Inline Button").unwrap();
        (api.label)(ui, lbl.as_ptr());
        let _ = (api.button)(ui, btn.as_ptr());
    }
}

unsafe extern "C" fn child_collapsing_cb(
    ui: *mut c_void,
    api: *const UiApi,
    user_data: *mut c_void,
) {
    unsafe {
        let state = &mut *(user_data as *mut TestWidgetState);
        let api = &*api;
        state.collapsing_ran = true;
        let lbl = CString::new("Inside collapsing header").unwrap();
        (api.colored_label)(ui, 95, 220, 120, lbl.as_ptr());
    }
}

unsafe extern "C" fn test_tab_draw(ui: *mut c_void, api: *const UiApi, user_data: *mut c_void) {
    unsafe {
        let state = &mut *(user_data as *mut TestWidgetState);
        let api = &*api;

        let heading = CString::new("Plugin Test Tab").unwrap();
        let label = CString::new("Plain label").unwrap();
        let colored = CString::new("Colored label").unwrap();
        let button = CString::new("Click Me").unwrap();
        let checkbox = CString::new("Enable Feature").unwrap();
        let slider_f = CString::new("Scale").unwrap();
        let slider_i = CString::new("Substeps").unwrap();
        let input_lbl = CString::new("Host").unwrap();
        let progress_txt = CString::new("65%").unwrap();
        let collapse_title = CString::new("Advanced").unwrap();

        (api.heading)(ui, heading.as_ptr());
        (api.label)(ui, label.as_ptr());
        (api.colored_label)(ui, 240, 200, 80, colored.as_ptr());
        (api.separator)(ui);
        let _ = (api.button)(ui, button.as_ptr());
        let _ = (api.checkbox)(ui, checkbox.as_ptr(), &mut state.checked);
        let _ = (api.slider_f32)(ui, slider_f.as_ptr(), &mut state.float_val, 0.0, 2.0);
        let _ = (api.slider_i32)(ui, slider_i.as_ptr(), &mut state.int_val, 0, 8);
        let _ = (api.text_input)(
            ui,
            input_lbl.as_ptr(),
            state.text_buf.as_mut_ptr(),
            state.text_buf.len(),
            &mut state.text_len,
        );
        let samples = [8.0f32, 12.5, 16.6, 14.2, 22.0, 15.1];
        (api.sparkline)(ui, samples.as_ptr(), samples.len(), 33.3, 48.0);
        (api.progress_bar)(ui, 0.65, progress_txt.as_ptr());
        (api.horizontal_begin)(ui, child_horizontal_cb, user_data);
        (api.collapsing)(
            ui,
            collapse_title.as_ptr(),
            1,
            child_collapsing_cb,
            user_data,
        );
        let tab_lbl = CString::new("Subtab").unwrap();
        let _ = (api.selectable_tab)(ui, tab_lbl.as_ptr(), 1);
        let combo_lbl = CString::new("Preset:").unwrap();
        let item_a = CString::new("Isabelle").unwrap();
        let item_b = CString::new("Virginia").unwrap();
        let item_ptrs = [item_a.as_ptr(), item_b.as_ptr()];
        let mut selected_idx = 0usize;
        let _ = (api.combo_box)(
            ui,
            combo_lbl.as_ptr(),
            item_ptrs.as_ptr(),
            item_ptrs.len(),
            &mut selected_idx,
        );
        (api.draw_native_texture)(ui, core::ptr::null_mut(), 36.0, 36.0, 0.0, 0.0, 1.0, 1.0);
        (api.columns)(ui, 4, column_cell_cb, user_data);
        let _ = (api.gpu_frame_ms)();
        let _ = (api.present_frame_ms)();
    }
}

#[test]
fn headless_egui_exercises_entire_ui_api_and_loader_tab_without_panic() {
    let ctx = egui::Context::default();
    let mut widget_state = TestWidgetState {
        checked: 1,
        float_val: 1.25,
        int_val: 3,
        text_buf: [0u8; 64],
        text_len: 0,
        horizontal_ran: false,
        collapsing_ran: false,
        columns_seen: Vec::new(),
        cards_drawn: 0,
    };
    let initial = b"127.0.0.1";
    widget_state.text_buf[..initial.len()].copy_from_slice(initial);
    widget_state.text_len = initial.len();

    let tabs = vec![UiTabEntry {
        id: 1,
        title: "Test Plugin".to_string(),
        draw_cb: test_tab_draw,
        user_data: (&mut widget_state as *mut TestWidgetState) as usize,
    }];

    let mut loader_state = LoaderUiState {
        active_tab_id: TAB_MODLOADER,
        cached_plugins: vec![PluginUiRow {
            filename: "fots_portable.dll".to_string(),
            name: "Portable".to_string(),
            version: "0.1.0".to_string(),
            load_order: -100,
            early_status: PhaseStatus::Ok,
            runtime_status: PhaseStatus::NotRequested,
        }],
        ..LoaderUiState::default()
    };
    apply_overlay_theme(&ctx);
    loader_state.hud.update(1.0, 16.67, 6.2);

    // Frame 1: built-in ModLoader tab (Overview)
    let raw_input_1 = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
        ..RawInput::default()
    };
    let out_1 = ctx.run_ui(raw_input_1, |ui| {
        draw_overlay_frame(ui.ctx(), &mut loader_state, &tabs, true, false);
    });
    assert!(
        !out_1.shapes.is_empty(),
        "ModLoader tab should emit egui shapes"
    );
    assert!(
        find_text_rect_in_shapes(&out_1.shapes, "FPS").is_none(),
        "Main top bar must not render FPS readout"
    );

    // Frame 2: dynamic plugin tab exercising every UiApi function
    loader_state.active_tab_id = 1;
    let raw_input_2 = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
        ..RawInput::default()
    };
    let out_2 = ctx.run_ui(raw_input_2, |ui| {
        draw_overlay_frame(ui.ctx(), &mut loader_state, &tabs, true, true);
    });
    assert!(
        !out_2.shapes.is_empty(),
        "Plugin tab exercising UiApi should emit egui shapes"
    );
    assert!(
        widget_state.horizontal_ran,
        "horizontal_begin callback must execute"
    );
    assert!(
        widget_state.collapsing_ran,
        "collapsing callback must execute"
    );
    assert_eq!(
        widget_state.columns_seen,
        vec![0, 1, 2, 3],
        "columns(4) must invoke callback for columns 0..4"
    );
    assert_eq!(
        widget_state.cards_drawn, 4,
        "card_begin must render inside every column cell"
    );
    assert_eq!(
        &widget_state.text_buf[..widget_state.text_len],
        b"127.0.0.1",
        "text_input must preserve buffer text"
    );
    assert_eq!(widget_state.text_buf[widget_state.text_len], 0);
}

#[test]
fn headless_egui_renders_live_logs_tab_with_filters_and_config() {
    log_store::push_entry(log_store::LVL_TRACE, "loader", "trace boot step");
    log_store::push_entry(log_store::LVL_DEBUG, "portable", "debug redirect path");
    log_store::push_entry(log_store::LVL_INFO, "profiler", "frame budget healthy");
    log_store::push_entry(log_store::LVL_WARN, "multiplayer", "peer latency spike");
    log_store::push_entry(log_store::LVL_ERROR, "overlay", "recoverable render warn");

    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);
    let mut loader_state = LoaderUiState {
        active_tab_id: TAB_MODLOADER,
        modloader_subtab: ModLoaderSubtab::Logs,
        ..LoaderUiState::default()
    };

    // Frame 1: render all log levels in ModLoader -> Logs
    let raw_input_1 = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
        ..RawInput::default()
    };
    let out_1 = ctx.run_ui(raw_input_1, |ui| {
        draw_overlay_frame(ui.ctx(), &mut loader_state, &[], true, false);
    });
    assert!(
        !out_1.shapes.is_empty(),
        "Logs sub-tab must emit egui shapes"
    );
    assert!(
        loader_state.logs.cached_entries.len() >= 5,
        "Logs sub-tab must snapshot ring buffer entries"
    );
    assert!(
        loader_state
            .logs
            .cached_sources
            .iter()
            .any(|s| s == "portable")
    );
    assert!(
        loader_state
            .logs
            .cached_sources
            .iter()
            .any(|s| s == "multiplayer")
    );

    // Frame 2: apply source + min_level + search filter and re-render
    loader_state.logs.filter.source = Some("multiplayer".to_string());
    loader_state.logs.filter.min_level = log_store::LVL_WARN;
    loader_state.logs.filter.search = "latency".to_string();
    let raw_input_2 = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
        ..RawInput::default()
    };
    let out_2 = ctx.run_ui(raw_input_2, |ui| {
        draw_overlay_frame(ui.ctx(), &mut loader_state, &[], true, false);
    });
    assert!(
        !out_2.shapes.is_empty(),
        "Filtered Logs sub-tab must emit egui shapes"
    );
}

#[test]
fn smoothed_hud_metrics_applies_ema_and_250ms_display_cadence() {
    let mut hud = SmoothedHudMetrics::default();
    // First valid sample publishes immediately.
    hud.update(1.00, 16.0, 6.0);
    assert!((hud.display_frame_ms - 16.0).abs() < 1e-3);
    assert!((hud.display_fps - 62.5).abs() < 1e-2);
    assert!((hud.display_gpu_ms - 6.0).abs() < 1e-3);

    // Within 250 ms window: EMA accumulates, displayed readout stays steady (no jitter).
    hud.update(1.10, 32.0, 14.0);
    hud.update(1.20, 32.0, 14.0);
    assert!(
        (hud.display_frame_ms - 16.0).abs() < 1e-3,
        "display readout must hold steady within 250ms window"
    );
    assert!(
        hud.ema_present_ms > 16.0 && hud.ema_present_ms < 32.0,
        "internal EMA must track incoming samples smoothly"
    );

    // At >= 250 ms elapsed: smoothed EMA publishes to display fields.
    hud.update(1.26, 32.0, 14.0);
    assert!(
        hud.display_frame_ms > 18.0 && hud.display_frame_ms < 32.0,
        "display readout must update smoothly at >=250ms cadence"
    );
    assert!(hud.display_gpu_ms > 7.0 && hud.display_gpu_ms < 14.0);

    // Verify FPS color tiers: green >= 60, yellow 40..59, red < 40.
    assert_eq!(fps_color(60.0), Color32::from_rgb(80, 225, 120));
    assert_eq!(fps_color(59.9), Color32::from_rgb(245, 205, 75));
    assert_eq!(fps_color(40.0), Color32::from_rgb(245, 205, 75));
    assert_eq!(fps_color(39.9), Color32::from_rgb(245, 90, 90));
}

#[test]
fn headless_egui_detached_popout_windows_and_dock_back() {
    unsafe extern "C" fn counting_tab_draw(
        ui: *mut c_void,
        api: *const UiApi,
        user_data: *mut c_void,
    ) {
        unsafe {
            let counter = &*(user_data as *const AtomicU32);
            counter.fetch_add(1, Ordering::Relaxed);
            let lbl = CString::new("Detached Plugin Content").unwrap();
            ((*api).label)(ui, lbl.as_ptr());
        }
    }

    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);

    let overview_draws = AtomicU32::new(0);
    let rendering_draws = AtomicU32::new(0);
    let tabs = vec![
        UiTabEntry {
            id: 10,
            title: "Overview".to_string(),
            draw_cb: counting_tab_draw,
            user_data: (&overview_draws as *const AtomicU32) as usize,
        },
        UiTabEntry {
            id: 11,
            title: "Rendering".to_string(),
            draw_cb: counting_tab_draw,
            user_data: (&rendering_draws as *const AtomicU32) as usize,
        },
    ];

    let mut state = LoaderUiState {
        active_tab_id: 10,
        ..LoaderUiState::default()
    };
    state.hud.update(1.0, 15.0, 5.0);

    // Frame 1: Overview is docked and active; find the "Pop out ↗" button and click it.
    let run_frame =
        |ctx: &egui::Context, state: &mut LoaderUiState, events: Vec<Event>| -> egui::FullOutput {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 900.0))),
                events,
                ..RawInput::default()
            };
            ctx.run_ui(raw, |ui| {
                draw_overlay_frame(ui.ctx(), state, &tabs, true, false);
            })
        };

    // Frame 0: egui Window initial sizing pass; Frame 1: steady visible frame.
    let _ = run_frame(&ctx, &mut state, Vec::new());
    let out_1 = run_frame(&ctx, &mut state, Vec::new());
    assert!(overview_draws.load(Ordering::Relaxed) >= 1);
    assert_eq!(rendering_draws.load(Ordering::Relaxed), 0);
    let popout_rect =
        find_text_rect_in_shapes(&out_1.shapes, "↗").expect("header must render Pop out button");

    // Click "Pop out ↗" to detach Overview.
    let _ = run_frame(&ctx, &mut state, primary_click_events(popout_rect.center()));
    assert!(
        state.detached_tabs.contains("Overview"),
        "clicking Pop out must add active tab to detached_tabs"
    );

    // Also detach Rendering simultaneously to test multi-window side-by-side.
    state.detached_tabs.insert("Rendering".to_string());
    let _ = run_frame(&ctx, &mut state, Vec::new());
    let before_ov = overview_draws.load(Ordering::Relaxed);
    let before_rd = rendering_draws.load(Ordering::Relaxed);
    let out_multi = run_frame(&ctx, &mut state, Vec::new());
    assert_eq!(
        overview_draws.load(Ordering::Relaxed),
        before_ov + 1,
        "detached Overview window must render"
    );
    assert_eq!(
        rendering_draws.load(Ordering::Relaxed),
        before_rd + 1,
        "detached Rendering window must render simultaneously"
    );
    assert!(
        find_text_rect_in_shapes(&out_multi.shapes, "×").is_some(),
        "detached windows must render slim custom header with [×] button"
    );

    // Detach the last remaining tab ("ModLoader") and verify the all-popped-out note renders.
    state.detached_tabs.insert(TAB_KEY_MODLOADER.to_string());
    let _ = run_frame(&ctx, &mut state, Vec::new());
    let out_all_detached = run_frame(&ctx, &mut state, Vec::new());
    assert!(
        find_text_rect_in_shapes(&out_all_detached.shapes, "All tabs popped out").is_some(),
        "main window must show empty-dock note when all tabs are popped out"
    );

    // Click "Dock All ↙" in the main window to return all detached tabs.
    let dock_all_rect = find_text_rect_in_shapes(&out_all_detached.shapes, "Dock All ↙")
        .expect("main window must show Dock All ↙ while any tab is popped out");
    let _ = run_frame(
        &ctx,
        &mut state,
        primary_click_events(dock_all_rect.center()),
    );
    assert!(
        state.detached_tabs.is_empty(),
        "clicking Dock All ↙ must return all remaining tabs to the main window"
    );

    // Detach a single tab and verify closing its compact [×] header button docks it back cleanly.
    state.detached_tabs.insert("Rendering".to_string());
    let _ = run_frame(&ctx, &mut state, Vec::new());
    let out_detached = run_frame(&ctx, &mut state, Vec::new());
    let close_rect = find_text_rect_in_shapes(&out_detached.shapes, "×")
        .expect("detached Rendering window must show compact [×] button");
    let _ = run_frame(&ctx, &mut state, primary_click_events(close_rect.center()));
    assert!(
        !state.detached_tabs.contains("Rendering"),
        "closing a detached window via [×] must dock the tab back into the main tab bar"
    );
}

#[test]
fn sanitize_native_texture_uv_preserves_unity_v_flipped_and_rejects_degenerate() {
    use crate::overlay::ui_api::sanitize_native_texture_uv;

    // Unity D3D11 bottom-up texture: v0 (top) = 1.0, v1 (bottom) = 0.0.
    let flipped = sanitize_native_texture_uv(0.0, 1.0, 1.0, 0.0);
    assert_eq!(flipped.min, Pos2::new(0.0, 1.0));
    assert_eq!(flipped.max, Pos2::new(1.0, 0.0));

    // Atlas sub-rect with flipped V must survive verbatim.
    let atlas = sanitize_native_texture_uv(0.25, 0.75, 0.5, 0.25);
    assert_eq!(atlas.min, Pos2::new(0.25, 0.75));
    assert_eq!(atlas.max, Pos2::new(0.5, 0.25));

    // Degenerate or non-finite UV falls back to (0, 0)..(1, 1).
    let zero_h = sanitize_native_texture_uv(0.0, 0.5, 1.0, 0.5);
    assert_eq!(zero_h, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)));
    let nan_uv = sanitize_native_texture_uv(f32::NAN, 1.0, 1.0, 0.0);
    assert_eq!(nan_uv, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)));

    // Verify egui::Image tessellates a flipped V rect cleanly (top vertices get v=0.75, bottom get v=0.25).
    let ctx = egui::Context::default();
    let out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 200.0))),
            ..RawInput::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.add(
                    egui::Image::new(egui::load::SizedTexture::new(
                        egui::TextureId::User(1),
                        Vec2::new(64.0, 64.0),
                    ))
                    .uv(atlas)
                    .corner_radius(3.0),
                );
            });
        },
    );
    let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
    let mut top_v = None;
    let mut bot_v = None;
    for prim in prims {
        if let egui::epaint::Primitive::Mesh(mesh) = prim.primitive
            && mesh.texture_id == egui::TextureId::User(1)
            && !mesh.vertices.is_empty()
        {
            let min_y = mesh
                .vertices
                .iter()
                .map(|v| v.pos.y)
                .fold(f32::INFINITY, f32::min);
            let max_y = mesh
                .vertices
                .iter()
                .map(|v| v.pos.y)
                .fold(f32::NEG_INFINITY, f32::max);
            top_v = mesh
                .vertices
                .iter()
                .find(|v| (v.pos.y - min_y).abs() < 1e-3)
                .map(|v| v.uv.y);
            bot_v = mesh
                .vertices
                .iter()
                .find(|v| (v.pos.y - max_y).abs() < 1e-3)
                .map(|v| v.uv.y);
        }
    }
    // Verify egui::Image tessellates a flipped V rect cleanly (top vertices get v≈0.75, bottom get v≈0.25).
    // Rounded corners add a 0.5px AA feather fringe outside `rect`, so vertices sit within ~0.5px of the edges.
    assert!(
        (top_v.expect("top vertex UV") - 0.75).abs() < 0.01,
        "top vertex must sample near v0=0.75 (got {:?})",
        top_v
    );
    assert!(
        (bot_v.expect("bottom vertex UV") - 0.25).abs() < 0.01,
        "bottom vertex must sample near v1=0.25 (got {:?})",
        bot_v
    );
    assert!(top_v.unwrap() > bot_v.unwrap());
}

#[test]
fn fit_centered_icon_rect_preserves_aspect_ratio_inside_uniform_tile() {
    use crate::overlay::ui_api::fit_centered_icon_rect;

    let tile = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::splat(68.0));

    // Tall boot (aspect 0.5): height fills inner 60px, width is 30px, centered horizontally & vertically.
    let tall = fit_centered_icon_rect(tile, 34.0, 68.0);
    assert!((tall.height() - 60.0).abs() < 1e-3);
    assert!((tall.width() - 30.0).abs() < 1e-3);
    assert!((tall.center().x - tile.center().x).abs() < 1e-3);
    assert!((tall.center().y - tile.center().y).abs() < 1e-3);

    // Wide belt (aspect 2.0): width fills inner 60px, height is 30px, centered.
    let wide = fit_centered_icon_rect(tile, 68.0, 34.0);
    assert!((wide.width() - 60.0).abs() < 1e-3);
    assert!((wide.height() - 30.0).abs() < 1e-3);
    assert!((wide.center().x - tile.center().x).abs() < 1e-3);
    assert!((wide.center().y - tile.center().y).abs() < 1e-3);

    // Square icon fills inner 60x60 cleanly.
    let sq = fit_centered_icon_rect(tile, 68.0, 68.0);
    assert!((sq.width() - 60.0).abs() < 1e-3);
    assert!((sq.height() - 60.0).abs() < 1e-3);
}

#[test]
fn ui_api_splits_imgui_style_hash_ids_without_leaking_onto_screen() {
    use crate::overlay::ui_api::{UI_API, split_label_and_id};

    assert_eq!(split_label_and_id("Join##room_2"), ("Join", Some("room_2")));
    assert_eq!(
        split_label_and_id("Players (1)##room_roster_2"),
        ("Players (1)", Some("room_roster_2"))
    );
    assert_eq!(split_label_and_id("##only_id"), ("", Some("only_id")));
    assert_eq!(split_label_and_id("Plain Label"), ("Plain Label", None));
    assert_eq!(split_label_and_id("Trailing##"), ("Trailing", None));

    unsafe extern "C" fn noop_child(_ui: *mut c_void, _api: *const UiApi, _ud: *mut c_void) {}
    unsafe extern "C" fn room_cards_tab(ui: *mut c_void, api: *const UiApi, _ud: *mut c_void) {
        unsafe {
            let api = &*api;
            for room_id in [1u16, 2u16] {
                let roster = CString::new(format!("Players (1)##room_roster_{room_id}")).unwrap();
                let join = CString::new(format!("Join##room_{room_id}")).unwrap();
                let chk = CString::new(format!("Ready##room_chk_{room_id}")).unwrap();
                let mut val = 0u8;
                (api.collapsing)(ui, roster.as_ptr(), 0, noop_child, core::ptr::null_mut());
                let _ = (api.checkbox)(ui, chk.as_ptr(), &mut val);
                let _ = (api.button)(ui, join.as_ptr());
            }
        }
    }

    let ctx = egui::Context::default();
    apply_overlay_theme(&ctx);
    let tabs = vec![UiTabEntry {
        id: 1,
        title: "Multiplayer".to_string(),
        draw_cb: room_cards_tab,
        user_data: 0,
    }];
    let mut state = LoaderUiState {
        active_tab_id: 1,
        ..LoaderUiState::default()
    };

    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
        ..RawInput::default()
    };
    let _ = ctx.run_ui(raw.clone(), |ui| {
        draw_overlay_frame(ui.ctx(), &mut state, &tabs, true, false);
    });
    let out = ctx.run_ui(raw, |ui| {
        draw_overlay_frame(ui.ctx(), &mut state, &tabs, true, false);
    });
    assert!(find_text_rect_in_shapes(&out.shapes, "Players (1)").is_some());
    assert!(find_text_rect_in_shapes(&out.shapes, "Join").is_some());
    assert!(find_text_rect_in_shapes(&out.shapes, "Ready").is_some());
    assert!(
        find_text_rect_in_shapes(&out.shapes, "##").is_none(),
        "ImGui-style ##id suffixes must never leak visibly onto screen"
    );
    let _ = UI_API;
}
