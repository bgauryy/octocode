//! A message the person sent: a right-aligned bubble with a subtle fill. A long one shows
//! its first [`COLLAPSE_LINES`] lines and a "Show more" action; under the pointer, a Copy
//! action appears beside the bubble without moving anything.
use egui::{Align, Color32, CornerRadius, Frame, Label, Layout, Margin, Rect, TextStyle, Ui, vec2};

use tiny_ui::{design, icons, theme::mix};

/// The lines a message shows before it folds.
const COLLAPSE_LINES: usize = 40;

/// Where a message folded at [`COLLAPSE_LINES`] lines ends: `None` when it is shorter.
fn fold_end(prompt: &str) -> Option<usize> {
    prompt
        .match_indices('\n')
        .nth(COLLAPSE_LINES - 1)
        .map(|(at, _)| at)
        .filter(|&at| at + 1 < prompt.len())
}

pub(super) fn show(ui: &mut Ui, prompt: &str, text: Color32) {
    let open_key = ui.make_persistent_id("show-more");
    let open = ui.data(|d| d.get_temp::<bool>(open_key)).unwrap_or(false);
    let fold = fold_end(prompt);
    let shown = match fold {
        Some(end) if !open => &prompt[..end],
        _ => prompt,
    };
    let padding = Margin::symmetric(design::PAD + design::PAD / 2, design::PAD);
    let wrap_width = (ui.available_width() * 0.88).min(640.0) - padding.sum().x;
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout(shown.to_owned(), font, text, wrap_width.max(1.0));
    let fill = mix(
        ui.visuals().panel_fill,
        ui.visuals().hyperlink_color,
        if ui.visuals().dark_mode { 0.14 } else { 0.08 },
    );
    let muted = ui.visuals().weak_text_color();
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        let bubble = Frame::NONE
            .fill(fill)
            .inner_margin(padding)
            // The corner nearest the sender is tighter: the bubble's tail.
            .corner_radius(CornerRadius {
                se: design::RADIUS,
                ..CornerRadius::same(design::RADIUS_BUBBLE)
            })
            .show(ui, |ui| {
                ui.add(Label::new(galley).selectable(true).halign(Align::Min));
            })
            .response;
        if let Some(end) = fold {
            let lines = prompt.lines().count();
            let label = if open {
                "Show less".to_owned()
            } else {
                format!(
                    "Show more · {} more lines",
                    lines.saturating_sub(prompt[..end].lines().count())
                )
            };
            if super::action(ui, &label, muted).clicked() {
                ui.data_mut(|d| d.insert_temp(open_key, !open));
            }
        }
        copy_beside(ui, bubble.rect, prompt);
    });
}

/// A Copy action to the left of the bubble while the pointer is on the message: drawn in
/// the room the bubble leaves, so nothing moves when it shows.
fn copy_beside(ui: &mut Ui, bubble: Rect, prompt: &str) {
    let size = vec2(design::ICON_BUTTON, design::ICON_BUTTON);
    let place = Rect::from_min_size(
        bubble.left_bottom() - vec2(size.x + design::UNIT, size.y),
        size,
    );
    let hot = Rect::from_min_max(place.min, bubble.max);
    if !ui.rect_contains_pointer(hot) || place.left() < ui.max_rect().left() {
        return;
    }
    let feedback = ui.make_persistent_id("copied");
    let glyph = if design::motion::flashing(ui, feedback) {
        icons::CHECK
    } else {
        icons::FILES
    };
    let copy = ui.put(place, design::IconButton::new(glyph, "Copy message"));
    if copy.clicked() {
        design::motion::flash(ui, feedback);
        ui.ctx().copy_text(prompt.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_message_past_the_fold_folds() {
        let short = "one\ntwo";
        assert_eq!(fold_end(short), None);
        let lines =
            |count: usize| (0..count).fold(String::new(), |text, n| text + &n.to_string() + "\n");
        let exact = lines(COLLAPSE_LINES);
        assert_eq!(fold_end(&exact), None, "a trailing newline is not a line");
        let long = lines(COLLAPSE_LINES * 2);
        let end = fold_end(&long).unwrap();
        assert_eq!(long[..end].lines().count(), COLLAPSE_LINES);
    }
}
