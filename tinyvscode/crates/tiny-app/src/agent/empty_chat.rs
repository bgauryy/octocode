//! Starting points for an empty conversation. The caller stages a suggestion in its draft.
use egui::{Button, RichText, Sense, Ui, vec2};

use crate::shell::smoke::publish_button;
use tiny_ui::{design, theme::mix};

/// Returns a prompt only after a click. The caller owns the active draft and Send action.
pub(super) fn show(ui: &mut Ui, file: Option<&str>) -> Option<String> {
    let mut selected = None;
    ui.add_space(design::TAB);
    ui.vertical_centered(|ui| {
        let accent = ui.visuals().hyperlink_color;
        let (mark, _) = ui.allocate_exact_size(vec2(10.0, 10.0) * design::UNIT, Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(
            mark,
            design::RADIUS_BUBBLE,
            mix(ui.visuals().panel_fill, accent, 0.11),
        );
        design::chat_mark(ui, mark.center(), 21.0, accent);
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
                .corner_radius(design::RADIUS_CARD)
                .min_size(vec2(0.0, design::BUTTON)),
        )
        .on_hover_text(hint);
    publish_button(ui.ctx(), label, response.rect);
    response.clicked()
}
