//! Where a pop-up goes: next to a row of the editor, inside the editor's part of the screen,
//! without ever covering the active line.

use eframe::egui::text::CCursor;
use eframe::egui::{self, Align2, Context, Id, Order, Pos2, Rect, ScrollArea, Ui, pos2};

use super::Drawn;
use tiny_ui::design;

/// The on-screen rectangle of the row at global character `at`, from that character on.
pub(crate) fn anchor(drawn: &Drawn<'_>, at: usize) -> Rect {
    let local = at.saturating_sub(drawn.char_offset);
    drawn
        .galley
        .pos_from_cursor(CCursor::new(local))
        .translate(drawn.origin.to_vec2())
}

/// Full horizontal band of the active caret line inside `drawn.viewport`.
pub(crate) fn active_line_bounds(drawn: &Drawn<'_>) -> Option<Rect> {
    let caret = drawn.caret?;
    if caret < drawn.char_offset || caret > drawn.char_offset.saturating_add(drawn.window_chars) {
        return None;
    }
    let row = anchor(drawn, caret);
    Some(Rect::from_min_max(
        pos2(drawn.viewport.left(), row.top()),
        pos2(drawn.viewport.right(), row.bottom()),
    ))
}

pub(crate) struct PopupSlot {
    pub pos: Pos2,
    pub pivot: Align2,
    pub side_rect: Rect,
    pub inner_max_height: f32,
}

/// Computes the vertical sub-viewport strictly above or below `row` so `egui::Area` clamping
/// can never push the popup across `row` or across the active caret line.
pub(crate) fn slot_for(
    drawn: &Drawn<'_>,
    row: Rect,
    prefer_below: bool,
    desired_height: f32,
) -> PopupSlot {
    let gap = design::MARK;
    let active = active_line_bounds(drawn);

    let below_top = (row.bottom() + gap).min(drawn.viewport.bottom());
    let mut below_bottom = drawn.viewport.bottom();
    if let Some(act) = active
        && act.top() >= row.bottom() - 0.5
    {
        below_bottom = below_bottom.min((act.top() - gap).max(below_top));
    }
    let below_rect = Rect::from_min_max(
        pos2(drawn.viewport.left(), below_top),
        pos2(drawn.viewport.right(), below_bottom),
    );

    let above_bottom = (row.top() - gap).max(drawn.viewport.top());
    let mut above_top = drawn.viewport.top();
    if let Some(act) = active
        && act.bottom() <= row.top() + 0.5
    {
        above_top = above_top.max((act.bottom() + gap).min(above_bottom));
    }
    let above_rect = Rect::from_min_max(
        pos2(drawn.viewport.left(), above_top),
        pos2(drawn.viewport.right(), above_bottom),
    );

    let room_below = below_rect.height();
    let room_above = above_rect.height();
    let frame_pad = 2.0 * f32::from(design::PAD) + 4.0;
    let needed = desired_height + frame_pad;
    let use_below = if prefer_below {
        room_below >= needed || room_below >= room_above
    } else {
        room_above < needed && room_below > room_above
    };

    let (pos, pivot, side_rect) = if use_below {
        (
            pos2(row.left(), below_rect.top()),
            Align2::LEFT_TOP,
            below_rect,
        )
    } else {
        (
            pos2(row.left(), above_rect.bottom()),
            Align2::LEFT_BOTTOM,
            above_rect,
        )
    };
    let inner_max_height = design::POPUP_HEIGHT
        .min((side_rect.height() - frame_pad).max(design::UNIT))
        .max(design::UNIT);
    PopupSlot {
        pos,
        pivot,
        side_rect,
        inner_max_height,
    }
}

/// A pop-up next to `anchor` (a row of the editor): below it when `below` and there is
/// room, else above it, inside the editor's part of the screen without covering the active
/// line. Returns where it was drawn.
pub(crate) fn popup(
    ctx: &Context,
    drawn: &Drawn<'_>,
    id: Id,
    anchor: Rect,
    below: bool,
    add: impl FnOnce(&mut Ui),
) -> Rect {
    let desired = ctx
        .memory(|memory| memory.area_rect(id))
        .map_or(design::POPUP_HEIGHT, |rect| rect.height());
    let slot = slot_for(drawn, anchor, below, desired);
    let width = design::POPUP_WIDTH
        .min(drawn.viewport.width() - 4.0 * design::UNIT)
        .max(design::ROW);
    egui::Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(slot.pos)
        .pivot(slot.pivot)
        .constrain_to(slot.side_rect)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_height(slot.inner_max_height);
                ui.set_max_width(width);
                ScrollArea::vertical()
                    .id_salt(id.with("scroll"))
                    .max_height(slot.inner_max_height)
                    .show(ui, add);
            });
        })
        .response
        .rect
}
