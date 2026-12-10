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
        if tiny_ui::input::take_key(input, Modifiers::NONE, Key::ArrowDown) {
            *cursor = (*cursor + 1) % len;
            step.moved = true;
        } else if tiny_ui::input::take_key(input, Modifiers::NONE, Key::ArrowUp) {
            *cursor = (*cursor + len - 1) % len;
            step.moved = true;
        } else if tiny_ui::input::take_key(input, Modifiers::NONE, Key::Home) {
            *cursor = 0;
            step.moved = true;
        } else if tiny_ui::input::take_key(input, Modifiers::NONE, Key::End) {
            *cursor = len - 1;
            step.moved = true;
        }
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
/// panel.
pub fn panel_has_keys(ui: &Ui, key: &str) -> bool {
    let id = Id::unique(("panel-keys", key));
    let over = ui.ui_contains_pointer();
    if ui.input(|i| i.pointer.any_click()) {
        ui.data_mut(|d| d.insert_temp(id, over));
    }
    over || ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false)
}
