//! A note in the transcript, drawn by what it reports: a stop as a neutral pill, an interrupted turn as an amber banner, an error as a red
//! one, anything else as a small line of weak text.
use egui::{Label, RichText, Ui};

use crate::agent::acp::NoteKind;
use tiny_ui::{design, icons, theme::Theme};

pub(super) fn show(ui: &mut Ui, kind: NoteKind, text: &str, theme: &Theme) {
    match kind {
        // A turn's usage belongs to the context meter beside Send and the line under the
        // turn, not to the conversation.
        NoteKind::Usage => {}
        NoteKind::Stopped => {
            design::status_pill(ui, "", text.trim_end_matches('.'), theme.weak_text);
        }
        NoteKind::Interrupted => {
            // Retry sends the last message again, as on an error.
            let tone = (icons::WARNING, theme.modified);
            retry_banner(ui, tone, "Request interrupted", text);
        }
        NoteKind::Error => error(ui, text, theme),
        NoteKind::Info => {
            ui.add(Label::new(RichText::new(text).small().color(theme.weak_text)).wrap());
        }
    }
}

/// The most of an error the banner shows before "Details".
const BRIEF: usize = 140;

/// Where the short form of an error ends: its first line, at most [`BRIEF`] characters, on a
/// character boundary. `None` when the whole text is short.
fn brief_end(text: &str) -> Option<usize> {
    let line = text.find('\n').unwrap_or(text.len());
    let cut = text
        .char_indices()
        .nth(BRIEF)
        .map_or(text.len(), |(at, _)| at);
    let end = line.min(cut);
    (end < text.trim_end().len()).then_some(end)
}

/// An agent error as a red banner: its first line, and "Details" for the rest when there
/// is more.
fn error(ui: &mut Ui, text: &str, theme: &Theme) {
    let key = ui.make_persistent_id("error-details");
    let open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let brief = brief_end(text);
    let shown = match brief {
        Some(end) if !open => &text[..end],
        _ => text,
    };
    let tone = (icons::ERROR, theme.removed);
    // Retry sends the last message again; Details opens the rest of a long error.
    retry_banner(ui, tone, "Agent error", shown);
    if brief.is_some() {
        let label = if open { "Hide details" } else { "Details" };
        let details = super::action(ui, label, ui.visuals().weak_text_color());
        super::publish_button(ui.ctx(), label, details.rect);
        if details.clicked() {
            ui.data_mut(|d| d.insert_temp(key, !open));
        }
    }
}

fn retry_banner(ui: &mut Ui, tone: (&str, egui::Color32), title: &str, text: &str) {
    if let Some(retry) = design::banner(ui, tone, title, text, Some("Retry")) {
        super::publish_button(ui.ctx(), "Retry", retry.rect);
        if retry.clicked() {
            super::request_retry(ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_error_shows_its_first_line_until_details_open() {
        assert_eq!(brief_end("The endpoint answered 529."), None);
        let text = "Connection lost.\nstack: a\nstack: b";
        assert_eq!(brief_end(text), Some("Connection lost.".len()));
        let long = "é".repeat(BRIEF * 2);
        let end = brief_end(&long).unwrap();
        assert!(long.is_char_boundary(end) && long[..end].chars().count() == BRIEF);
    }

    #[test]
    fn the_details_button_reveals_and_hides_the_full_error() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = tiny_ui::typeface::test_context();
        let theme = Theme::base(false).legible();
        let render = |events| {
            let out = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(
                        ui,
                        NoteKind::Error,
                        "The endpoint is overloaded.\nHTTP 529",
                        &theme,
                    );
                },
            );
            let visible = out.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains("HTTP 529"))
            });
            out.drop_without_applying_deltas();
            visible
        };
        let click = |label| {
            let pos = crate::shell::smoke::button_rect(&ctx, label)
                .expect(label)
                .center();
            render(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                render(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        };
        assert!(!render(vec![]));
        click("Details");
        assert!(render(vec![]));
        click("Hide details");
        assert!(!render(vec![]));
    }
}
