//! Shared keyboard list navigation (`ArrowUp/Down`, `Home/End`, `Enter`, `ArrowLeft/Right`)
//! for sidebar and bottom-dock list panels when no `TextEdit` holds keyboard focus.

use eframe::egui::{Context, Id, Key, Modifiers, Ui};

#[derive(Debug, Default, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "vertical move, primary activation, and left/right tree arrows are distinct key events"
)]
pub struct ListStep {
    pub moved: bool,
    pub activated: bool,
    pub left: bool,
    pub right: bool,
}

/// Consumes `ArrowUp`, `ArrowDown`, `Home`, `End`, `Enter`, `ArrowLeft`, and `ArrowRight`
/// when `len > 0` and no text field currently owns keyboard input.
pub fn consume_vertical_nav(ctx: &Context, len: usize, cursor: &mut usize) -> Option<ListStep> {
    if ctx.egui_wants_keyboard_input() {
        return None;
    }
    consume_list_keys(ctx, len, cursor)
}

/// Navigation for a list whose caller has verified it owns keyboard focus.
pub(super) fn consume_list_keys(ctx: &Context, len: usize, cursor: &mut usize) -> Option<ListStep> {
    if len == 0 {
        return None;
    }
    *cursor = (*cursor).min(len - 1);
    let mut step = ListStep::default();
    ctx.input_mut(|input| {
        step.moved = tiny_ui::list::navigate(input, len, cursor, tiny_ui::list::KeyScope::List);
        if tiny_ui::input::take_key(input, Modifiers::NONE, Key::Enter) {
            step.activated = true;
        }
        if tiny_ui::input::take_key(input, Modifiers::NONE, Key::ArrowLeft) {
            step.left = true;
        }
        if tiny_ui::input::take_key(input, Modifiers::NONE, Key::ArrowRight) {
            step.right = true;
        }
    });
    (step.moved || step.activated || step.left || step.right).then_some(step)
}

/// Whether the list panel `ui` takes arrow keys: the pointer is over it, or the last click
/// landed in it (so a keyboard user can click once and keep the mouse away). `key` names the
/// panel. A parked pointer never overrides the last clicked list.
pub fn panel_has_keys(ui: &Ui, key: &str) -> bool {
    let id = Id::unique(("panel-keys", key));
    let owner = Id::unique("list-panel-key-owner");
    let over = ui.ui_contains_pointer();
    let clicked = ui.input(|i| i.pointer.any_click());
    ui.data_mut(|data| {
        if clicked {
            if over {
                data.insert_temp(owner, id);
            } else if data.get_temp::<Id>(owner) == Some(id) {
                data.remove::<Id>(owner);
            }
        }
        data.get_temp::<Id>(owner)
            .map_or(over, |focused| focused == id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput};

    #[test]
    fn arrows_stop_at_edges_and_preserve_repeat_order() {
        let ctx = tiny_ui::typeface::test_context();
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::NONE,
        };
        for (start, events, expected) in [
            (0, vec![key(Key::ArrowUp)], 0),
            (4, vec![key(Key::ArrowDown)], 4),
            (
                0,
                vec![key(Key::ArrowDown), key(Key::ArrowDown), key(Key::ArrowUp)],
                1,
            ),
        ] {
            let mut cursor = start;
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert!(consume_list_keys(ui.ctx(), 5, &mut cursor).is_some());
                    assert!(ui.input(|i| i.events.is_empty()));
                },
            );
            output.textures_delta.clear();
            assert_eq!(cursor, expected);
        }
    }
    #[test]
    fn hovering_another_panel_does_not_steal_arrow_ownership() {
        let ctx = tiny_ui::typeface::test_context();
        let left = egui::pos2(50., 50.);
        let right = egui::pos2(250., 50.);
        let mut owns = (false, false);
        let button = |pressed| Event::PointerButton {
            pos: left,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![Event::PointerMoved(left)],
            vec![button(true)],
            vec![button(false)],
            vec![Event::PointerMoved(right)],
        ] {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400., 200.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let mut pane = |x, key| {
                        let rect =
                            egui::Rect::from_min_size(egui::pos2(x, 0.), egui::vec2(200., 200.));
                        let mut child =
                            ui.new_child(egui::UiBuilder::new().id_salt(key).max_rect(rect));
                        child.allocate_rect(rect, egui::Sense::click());
                        panel_has_keys(&child, key)
                    };
                    owns = (pane(0., "left"), pane(200., "right"));
                },
            );
            output.textures_delta.clear();
        }
        assert_eq!(owns, (true, false));
    }
}
