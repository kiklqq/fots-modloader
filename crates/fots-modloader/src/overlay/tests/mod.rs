//! Headless `egui` and quick-chat unit test suite for the DX11 overlay.

mod hud_chat;
mod ui;

use egui::{Event, Modifiers, PointerButton, Pos2, Rect};

pub(super) fn find_text_rect_in_shapes(
    shapes: &[egui::epaint::ClippedShape],
    needle: &str,
) -> Option<Rect> {
    fn visit(shape: &egui::Shape, needle: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(t) => {
                if t.galley.text().contains(needle) {
                    Some(t.visual_bounding_rect())
                } else {
                    None
                }
            }
            egui::Shape::Vec(list) => list.iter().rev().find_map(|s| visit(s, needle)),
            _ => None,
        }
    }
    // Reverse order picks the topmost (unoccluded) rendered window/widget first.
    shapes.iter().rev().find_map(|cs| visit(&cs.shape, needle))
}

pub(super) fn primary_click_events(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]
}
