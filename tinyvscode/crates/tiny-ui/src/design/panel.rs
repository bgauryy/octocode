//! Shared panel headers, row descriptions and view states.

use super::{
    BUTTON, ICON, PAD, SMALL, SMALL_LINE, TAB, TITLE, UNIT, label_galley, loader, one_line, padded,
    paint_left, row_text,
};
use egui::{Color32, Label, Rect, RichText, Sense, Ui, vec2};

/// Side view title with its actions, rightmost first.
pub fn title_bar(ui: &mut Ui, title: &str, actions: impl FnOnce(&mut Ui)) {
    padded(ui, |ui| header(ui, &title.to_uppercase(), false, actions));
}

/// Page title and actions inside the page's own margins.
pub fn page_header(ui: &mut Ui, title: &str, actions: impl FnOnce(&mut Ui)) {
    header(ui, title, true, actions);
}

fn header(ui: &mut Ui, title: &str, page: bool, actions: impl FnOnce(&mut Ui)) {
    let (height, size, color, gap) = if page {
        (
            BUTTON + 2.0 * UNIT,
            TITLE + UNIT,
            ui.visuals().strong_text_color(),
            2.0 * UNIT,
        )
    } else {
        (TAB, SMALL, ui.visuals().text_color(), UNIT / 2.0)
    };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, ui.is_enabled(), title));
    let ink = super::toolbar::before_actions(ui, rect, gap, actions);
    if ink.width() > 0.0 {
        let title = label_galley(ui, title, size, color, ink.width());
        let at = egui::pos2(rect.left(), rect.center().y - title.size().y / 2.0);
        ui.painter()
            .with_clip_rect(ink.intersect(ui.clip_rect()))
            .galley(at, title, color);
    }
}

/// Primary name and optional secondary detail inside a list row's content area.
pub fn row_description(ui: &Ui, rect: Rect, name: &str, detail: &str) {
    let job = row_text(
        ui,
        &[
            (name, ui.visuals().text_color()),
            (detail, ui.visuals().weak_text_color()),
        ],
    );
    let pad = f32::from(PAD);
    let text = one_line(ui, job, rect.width() - 2.0 * pad);
    paint_left(ui, rect, rect.left() + pad, text);
}

/// Small capital section name.
pub fn heading(ui: &mut Ui, title: &str) {
    ui.label(
        RichText::new(title.to_uppercase())
            .size(SMALL)
            .color(ui.visuals().weak_text_color()),
    );
}

fn message(ui: &mut Ui, text: &str, ink: Color32) {
    ui.add(
        Label::new(
            RichText::new(text)
                .size(SMALL)
                .line_height(Some(SMALL_LINE))
                .color(ink),
        )
        .wrap(),
    );
}

/// Secondary text that wraps to the panel width.
pub fn note(ui: &mut Ui, text: &str) {
    message(ui, text, ui.visuals().weak_text_color());
}

/// A failure message with the theme's error ink.
pub fn error(ui: &mut Ui, text: &str) {
    message(ui, text, ui.visuals().error_fg_color);
}

/// Empty state inset to the panel content line.
pub fn empty(ui: &mut Ui, text: &str) {
    padded(ui, |ui| note(ui, text));
}

/// Indeterminate work, using the shared visibility-aware and reduced-motion loader.
pub fn loading(ui: &mut Ui, text: &str) {
    padded(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = UNIT;
            loader::wait_arc(ui, ICON, ui.visuals().hyperlink_color);
            note(ui, text);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::Shape;

    #[test]
    fn title_yields_to_actions_in_page_and_side_headers() {
        let title = "A long panel title with several words";
        for page in [true, false] {
            let ctx = crate::typeface::test_context();
            let mut action = Rect::NOTHING;
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(120.0);
                let actions = |ui: &mut Ui| {
                    (action, _) = ui.allocate_exact_size(vec2(60.0, ICON), Sense::click());
                };
                if page {
                    page_header(ui, title, actions);
                } else {
                    title_bar(ui, title, actions);
                }
            });
            let painted = output
                .shapes
                .iter()
                .find(|shape| matches!(shape.shape, Shape::Text(_)))
                .expect("the header has room for a shortened title");
            assert!(painted.clip_rect.right() <= action.left());
            if let Shape::Text(label) = &painted.shape {
                assert!(label.galley.elided);
            }
            output.drop_without_applying_deltas();
        }
    }
}
