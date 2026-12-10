//! Safe fixtures for the adjacent panes. Their actions only update the preview.

use egui::{RichText, Ui};
use tiny_ui::{design, icons, theme::Theme};

use super::{Side, Specimen, publish, tab};
use crate::agent::design_lab::{action, panels};

pub(super) fn show(ui: &mut Ui, model: &mut Specimen, theme: &Theme) {
    let label = match model.side {
        Side::Activity => "Tool activity",
        Side::History => "Chat history",
        Side::Review => "Diff review",
        Side::Terminal => "Terminal",
        Side::None => return,
    };
    design::title_bar(ui, label, |ui| {
        let close = ui.add(design::IconButton::new(icons::CLOSE, "Close preview pane"));
        if publish(ui, "Close preview pane", close).clicked() {
            model.side = Side::None;
        }
    });
    if model.side == Side::Review {
        review_actions(ui, model, theme);
    }
    ui.separator();
    tiny_ui::scroll::vertical()
        .id_salt(label)
        .auto_shrink(false)
        .show(ui, |ui| match model.side {
            Side::Activity => activity(ui, model, theme),
            Side::History => history(ui, model, theme),
            Side::Review => review(ui, theme),
            Side::Terminal => panels::terminal_output(ui, theme, panels::TEST_OUTPUT),
            Side::None => {}
        });
}

fn activity(ui: &mut Ui, model: &Specimen, theme: &Theme) {
    use crate::agent::ChatEntry;
    use tiny_core::agent::event::Outcome;

    let mut has_tools = false;
    for entry in &model.chat.entries {
        let ChatEntry::Tool(tool) = entry else {
            continue;
        };
        has_tools = true;
        let (status, color) = match tool.outcome {
            Outcome::Ok(_) => ("Completed", theme.added),
            Outcome::Running => ("Running", theme.ai),
            Outcome::Error(_) => ("Failed", theme.removed),
            Outcome::Unconfirmed => ("Unconfirmed", theme.modified),
        };
        design::well(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(&tool.title);
            design::status_pill(ui, "", status, color);
        });
    }
    if !has_tools {
        design::panel::empty(ui, "No tool calls yet");
    }
}

fn history(ui: &mut Ui, model: &mut Specimen, theme: &Theme) {
    const SESSIONS: [(&str, &str, bool); 4] = [
        ("Add JSON status output", "Just now · Ready", false),
        ("Review workspace tests", "22 min ago · Stopped", false),
        ("Explain the parser", "Yesterday · Ready", false),
        ("Audit the release notes", "Last week · Archived", true),
    ];
    let search = ui.add(
        egui::TextEdit::singleline(&mut model.history_query)
            .hint_text("Search sessions")
            .desired_width(f32::INFINITY),
    );
    publish(ui, "Search sessions", search);
    ui.horizontal(|ui| {
        if tab(ui, "Recent", !model.archived) {
            model.archived = false;
        }
        if tab(ui, "Archived", model.archived) {
            model.archived = true;
        }
    });
    let query = model.history_query.trim().to_lowercase();
    let mut matched = false;
    for (i, (name, detail, archived)) in SESSIONS.into_iter().enumerate() {
        if archived != model.archived || !name.to_lowercase().contains(&query) {
            continue;
        }
        matched = true;
        design::well(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if tab(ui, name, i == model.selected_session) {
                model.open_history(i, name);
            }
            ui.label(
                RichText::new(detail)
                    .size(design::SMALL)
                    .color(theme.weak_text),
            );
        });
    }
    if !matched {
        design::panel::empty(ui, "No matching sessions");
    }
}

fn review(ui: &mut Ui, theme: &Theme) {
    ui.label(RichText::new("src/status.rs").monospace().strong());
    design::well(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("− fn status(changes: &[Change]) -> String {")
                .monospace()
                .color(theme.removed),
        );
        ui.label(
            RichText::new("+ fn status(changes: &[Change], json: bool) -> String {")
                .monospace()
                .color(theme.added),
        );
        ui.label(
            RichText::new("+     if json { return status_json(changes); }")
                .monospace()
                .color(theme.added),
        );
        ui.monospace("      table(changes)");
    });
}

fn review_actions(ui: &mut Ui, model: &mut Specimen, theme: &Theme) {
    if let Some(outcome) = model.review_outcome {
        design::status_pill(ui, "", outcome, theme.accent);
    } else {
        ui.horizontal_wrapped(|ui| {
            let accept = design::primary_button(ui, "Accept", theme.on_accent(), 0.0);
            if publish(ui, "Accept", accept).clicked() {
                model.review_outcome = Some("Change accepted");
            }
            if action(ui, "Reject") {
                model.review_outcome = Some("Change rejected");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, RawInput, Rect, vec2};

    use super::*;
    use crate::agent::design_lab::scenes::Scene;
    use crate::shell::smoke::button_rect;

    #[test]
    fn review_actions_stay_visible_above_an_overflowing_diff() {
        let ctx = tiny_ui::typeface::test_context();
        design::apply(&ctx, design::TEXT);
        let mut model = Specimen::new(Scene::Review);
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(228.0, 120.0));
        let frame = ctx.run_ui(
            RawInput {
                screen_rect: Some(bounds),
                ..RawInput::default()
            },
            |ui| show(ui, &mut model, &Theme::dark()),
        );
        for label in ["Accept", "Reject"] {
            let shown = button_rect(&ctx, label).expect("a review action is visible");
            assert!(bounds.contains_rect(shown));
        }
        frame.drop_without_applying_deltas();
    }
}
