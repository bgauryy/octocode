//! App-wide scrolling policy. Egui owns wheel smoothing, touch inertia, nested-area
//! propagation and repaint scheduling; custom surfaces consume that same wheel state.
use egui::scroll_area::{DragScroll, ScrollSource};
use egui::{Response, ScrollArea, Ui};

/// Visible, stable gutters share geometry across lists, editors, chat and terminals.
pub fn apply_style(style: &mut egui::style::ScrollStyle) {
    style.floating = true;
    style.bar_width = crate::design::SCROLL_BAR;
    style.floating_width = crate::design::UNIT;
    style.floating_allocated_width = crate::design::SCROLL_BAR;
    style.handle_min_length = crate::design::ROW;
    style.dormant_handle_opacity = 0.45;
    style.active_handle_opacity = 0.7;
    style.interact_handle_opacity = 1.0;
    style.kinetic.rubber_band = false;
}

fn area(axes: [bool; 2]) -> ScrollArea {
    ScrollArea::new(axes).scroll_source(ScrollSource {
        scroll_bar: true,
        mouse_wheel: true,
        // Mouse drags select text; only touch gestures drag content.
        drag: DragScroll::OnTouch,
    })
}

pub fn vertical() -> ScrollArea {
    area([false, true])
}
pub fn horizontal() -> ScrollArea {
    area([true, false])
}
pub fn both() -> ScrollArea {
    area([true, true])
}

/// A custom surface must consume only its owned axis, just like a `ScrollArea`.
/// Layer-aware hover prevents wheels passing through popups; another consumer sees zero.
pub fn take_vertical(ui: &Ui, response: &Response) -> f32 {
    if !response.hovered() {
        return 0.0;
    }
    ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y))
}

#[cfg(test)]
mod tests;
