use super::*;
use egui::Modifiers;

struct TestModalState {
    calls: u32,
    close_after: u32,
}

unsafe extern "C" fn test_draw_cb(
    ui: *mut c_void,
    api: *const UiApi,
    user_data: *mut c_void,
) -> u8 {
    unsafe {
        assert!(!ui.is_null());
        assert!(!api.is_null());
        let api_ref = &*api;
        let state = &mut *(user_data as *mut TestModalState);
        state.calls += 1;

        (api_ref.heading)(ui, c"Prelaunch Modal Test".as_ptr());
        (api_ref.label)(ui, c"Checking UiApi dispatch".as_ptr());
        (api_ref.colored_label)(ui, 125, 195, 255, c"Accent info".as_ptr());
        (api_ref.separator)(ui);
        let _ = (api_ref.button)(ui, c"Continue".as_ptr());

        u8::from(state.calls >= state.close_after)
    }
}

#[test]
fn headless_prelaunch_frame_dispatches_ui_api_and_closes_on_nonzero() {
    let ctx = egui::Context::default();
    overlay::apply_overlay_theme(&ctx);

    let mut state = TestModalState {
        calls: 0,
        close_after: 2,
    };
    let ud = (&mut state as *mut TestModalState) as *mut c_void;

    let raw1 = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(580.0, 420.0))),
        ..RawInput::default()
    };
    let (out1, outcome1) = unsafe { run_prelaunch_frame(&ctx, raw1, test_draw_cb, ud) };
    assert_eq!(outcome1, FrameOutcome::Continue);
    assert_eq!(outcome1.to_exit_code(), 0);
    assert_eq!(state.calls, 1);
    assert!(
        !out1.shapes.is_empty(),
        "expected prelaunch frame to emit egui paint shapes"
    );

    let raw2 = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(580.0, 420.0))),
        ..RawInput::default()
    };
    let (_out2, outcome2) = unsafe { run_prelaunch_frame(&ctx, raw2, test_draw_cb, ud) };
    assert_eq!(outcome2, FrameOutcome::ClosedByCallback);
    assert_eq!(outcome2.to_exit_code(), 1);
    assert_eq!(state.calls, 2);
}

#[test]
fn headless_prelaunch_frame_handles_escape_dismissal() {
    let ctx = egui::Context::default();
    overlay::apply_overlay_theme(&ctx);

    let mut state = TestModalState {
        calls: 0,
        close_after: 99,
    };
    let ud = (&mut state as *mut TestModalState) as *mut c_void;

    let raw_esc = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(580.0, 420.0))),
        events: vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..RawInput::default()
    };
    let (_out_esc, outcome_esc) = unsafe { run_prelaunch_frame(&ctx, raw_esc, test_draw_cb, ud) };
    assert_eq!(outcome_esc, FrameOutcome::Dismissed);
    assert_eq!(outcome_esc.to_exit_code(), 0);
    assert_eq!(state.calls, 0);
}

#[test]
fn autotest_env_skips_prelaunch_modal_only_when_one() {
    assert!(!crate::is_autotest_env_value(None));
    assert!(!crate::is_autotest_env_value(Some("0")));
    assert!(!crate::is_autotest_env_value(Some("true")));
    assert!(crate::is_autotest_env_value(Some("1")));
}
