//! Starting points for an empty conversation. The caller stages a suggestion in its draft.
use egui::{Button, RichText, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::look::{design, theme::mix};
use crate::shell::smoke::publish_button;

/// Returns a prompt only after a click. The caller owns the active draft and Send action.
pub(super) fn show(ui: &mut Ui, file: Option<&str>) -> Option<String> {
    let mut selected = None;
    ui.add_space(design::TAB);
    ui.vertical_centered(|ui| {
        let accent = ui.visuals().hyperlink_color;
        let (mark, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(mark, 12, mix(ui.visuals().panel_fill, accent, 0.11));
        let center = mark.center();
        let bubble = egui::Rect::from_center_size(center - vec2(0.0, 1.0), vec2(21.0, 15.0));
        let ink = Stroke::new(1.5, accent);
        painter.rect_stroke(bubble, 5, ink, StrokeKind::Inside);
        painter.line_segment(
            [
                bubble.left_bottom() + vec2(4.0, -1.0),
                bubble.left_bottom() + vec2(4.0, 3.0),
            ],
            ink,
        );
        for x in [-4.0, 0.0, 4.0] {
            painter.circle_filled(bubble.center() + vec2(x, 0.0), 1.0, accent);
        }
        ui.add_space(design::UNIT * 2.0);
        ui.label(
            RichText::new("What would you like to work on?")
                .size(design::TITLE)
                .strong(),
        );
        ui.add_space(design::UNIT * 2.0);
        if let Some(path) = file.filter(|path| !path.is_empty()) {
            let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
            let label = format!("Explain {name}");
            if suggestion(ui, &label, path) {
                selected = Some(format!(
                    "Explain the purpose of {path} and how it fits into this workspace."
                ));
            }
        }
        if suggestion(
            ui,
            "Summarize this workspace",
            "Prepare a workspace overview request",
        ) {
            selected =
                Some("Summarize this workspace and point me to its main entry points.".to_owned());
        }
    });
    selected
}

fn suggestion(ui: &mut Ui, label: &str, hint: &str) -> bool {
    let response = ui
        .add(
            Button::new(label)
                .truncate()
                .corner_radius(design::RADIUS * 2)
                .min_size(vec2(0.0, design::BUTTON)),
        )
        .on_hover_text(hint);
    publish_button(ui.ctx(), label, response.rect);
    response.clicked()
}
