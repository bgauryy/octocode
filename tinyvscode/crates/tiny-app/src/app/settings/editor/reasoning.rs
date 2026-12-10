//! An API profile's reasoning controls: one depth for every model of the profile, which each
//! wire maps to its vendor's own field, and an optional output-token ceiling per request.
use egui::Ui;
use tiny_core::config::{AgentProfile, ReasoningLevel};
use tiny_ui::design;

use super::layout;

/// The caption above the reasoning choices.
pub(super) const REASONING: &str = "Reasoning";
/// The accessible name of the output-ceiling field.
pub(super) const MAX_OUTPUT: &str = "Max output tokens per request";

/// Draws the choices and the ceiling field, writing them into the draft `spec`.
pub(super) fn controls(ui: &mut Ui, spec: &mut AgentProfile) {
    layout::caption(ui, REASONING);
    ui.horizontal_wrapped(|ui| {
        let unset = (
            None,
            ReasoningLevel::DEFAULT_LABEL,
            ReasoningLevel::DEFAULT_ABOUT,
        );
        let levels = ReasoningLevel::ALL.map(|level| (Some(level), level.label(), level.about()));
        for (level, label, about) in std::iter::once(unset).chain(levels) {
            let segment = design::segment(ui, label, about, spec.reasoning == level);
            crate::shell::smoke::publish_button(ui.ctx(), label, segment.rect);
            if segment.clicked() {
                spec.reasoning = level;
            }
        }
    });
    layout::note(
        ui,
        spec.reasoning
            .map_or(ReasoningLevel::DEFAULT_ABOUT, ReasoningLevel::about),
    );
    ceiling(ui, &mut spec.max_output_tokens);
}

/// A whole number above zero, or blank for the provider's default. A key that would not leave
/// such a number is dropped, since the field is drawn from the saved value every frame.
fn ceiling(ui: &mut Ui, value: &mut Option<u32>) {
    layout::caption(ui, MAX_OUTPUT);
    let mut text = value.map(|n| n.to_string()).unwrap_or_default();
    let field = ui
        .add(egui::TextEdit::singleline(&mut text).hint_text("Provider default"))
        .on_hover_text(
            "Thinking counts toward it on Anthropic and Gemini. Blank keeps the default: \
             64,000 for streamed Anthropic adaptive thinking, the provider's own elsewhere.",
        );
    ui.ctx()
        .accesskit_node_builder(field.id, |node| node.set_label(MAX_OUTPUT));
    if field.changed() {
        let text = text.trim();
        if text.is_empty() {
            *value = None;
        } else if let Ok(n) = text.parse::<u32>()
            && n > 0
        {
            *value = Some(n);
        }
    }
}
