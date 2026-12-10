//! App-wide scrolling policy. Egui owns wheel smoothing, touch inertia, nested-area
//! propagation and repaint scheduling; custom surfaces consume that same wheel state.
use egui::scroll_area::{DragScroll, ScrollSource};
use egui::{Response, ScrollArea, Ui};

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
