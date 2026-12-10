//! Starting points for an empty conversation. The caller stages a suggestion in its draft.
use egui::{Button, RichText, Sense, Ui, vec2};

use crate::shell::smoke::publish_button;
use tiny_ui::{design, theme::mix};

/// Returns a prompt only after a click. The caller owns the active draft and Send action.
pub(super) fn show(ui: &mut Ui, file: Option<&str>) -> Option<String> {
    let mut selected = None;
    let roomy = ui.clip_rect().height() >= 8.0 * design::BUTTON;
    ui.add_space(if roomy { design::TAB } else { design::UNIT });
    ui.vertical_centered(|ui| {
        if roomy {
            hero_mark(ui);
        }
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
        if let Some(path) = file.filter(|path| !path.is_empty())
            && suggestion(ui, "Find bugs in this file", path)
        {
            selected = Some(format!(
                "Review {path} for bugs and risky edge cases, and propose fixes."
            ));
        }
        if suggestion(
            ui,
            "Summarize this workspace",
            "Prepare a workspace overview request",
        ) {
            selected =
                Some("Summarize this workspace and point me to its main entry points.".to_owned());
        }
        ui.add_space(design::UNIT * 3.0);
        // How the composer works, in one quiet line.
        let hint = hint(ui.ctx());
        ui.label(
            RichText::new(hint)
                .small()
                .color(ui.visuals().weak_text_color()),
        );
    });
    selected
}

fn hero_mark(ui: &mut Ui) {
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
}

/// The composer's keys as the person presses them, read from the draft's own shortcuts so
/// the hint cannot drift from what the keys do.
fn hint(ctx: &egui::Context) -> String {
    use super::composer::{NEW_LINE, SEND};
    format!(
        "{} to send · {} for a new line · @ files · / skills",
        ctx.format_shortcut(&SEND),
        ctx.format_shortcut(&NEW_LINE)
    )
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

#[cfg(test)]
mod tests {
    use egui::{Id, Pos2, RawInput, Rect, Shape, vec2};
    use tiny_ui::design;

    use super::super::composer::{NEW_LINE, SEND};

    /// The hint names the keys the draft sends and breaks lines with, in that order.
    #[test]
    fn the_hint_says_what_the_draft_keys_do() {
        let ctx = egui::Context::default();
        let hint = super::hint(&ctx);
        let send = ctx.format_shortcut(&SEND);
        let new_line = ctx.format_shortcut(&NEW_LINE);
        assert!(hint.starts_with(&format!("{send} to send")), "{hint}");
        assert!(
            hint.contains(&format!("{new_line} for a new line")),
            "{hint}"
        );
        assert!(SEND.modifiers.is_none() && NEW_LINE.modifiers.shift);
    }

    #[test]
    fn the_first_empty_prompt_stays_visible_in_a_short_dock() {
        let ctx = tiny_ui::typeface::test_context();
        design::apply(&ctx, design::TEXT);
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(280.0, 100.0));
        let chat = Id::unique("short-empty-chat");
        for _ in 0..2 {
            let frame = ctx.run_ui(
                RawInput {
                    screen_rect: Some(bounds),
                    ..RawInput::default()
                },
                |ui| {
                    super::super::transcript::scroll::show(ui, chat, false, |ui| {
                        super::show(ui, Some("src/status.rs"));
                    });
                },
            );
            for label in ["What would you like to work on?", "Explain status.rs"] {
                assert!(
                    frame.shapes.iter().any(|shape| {
                        if let Shape::Text(text) = &shape.shape {
                            text.galley.text() == label
                                && shape.clip_rect.contains_rect(text.visual_bounding_rect())
                        } else {
                            false
                        }
                    }),
                    "{label} should be fully visible in the initial viewport"
                );
            }
            assert!(crate::shell::smoke::button_rect(&ctx, "Follow latest").is_none());
            frame.drop_without_applying_deltas();
        }
    }
}
