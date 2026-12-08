//! Shared keyboard list navigation (`ArrowUp/Down`, `Home/End`, `Enter`, `ArrowLeft/Right`)
//! for sidebar and bottom-dock list panels when no `TextEdit` holds keyboard focus.

use eframe::egui::{Context, Key, Modifiers};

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
    if len == 0 || ctx.egui_wants_keyboard_input() {
        return None;
    }
    *cursor = (*cursor).min(len - 1);
    let mut step = ListStep::default();
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
            *cursor = (*cursor + 1) % len;
            step.moved = true;
        } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
            *cursor = (*cursor + len - 1) % len;
            step.moved = true;
        } else if input.consume_key(Modifiers::NONE, Key::Home) {
            *cursor = 0;
            step.moved = true;
        } else if input.consume_key(Modifiers::NONE, Key::End) {
            *cursor = len - 1;
            step.moved = true;
        }
        if input.consume_key(Modifiers::NONE, Key::Enter) {
            step.activated = true;
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
            step.left = true;
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
            step.right = true;
        }
    });
    (step.moved || step.activated || step.left || step.right).then_some(step)
}
