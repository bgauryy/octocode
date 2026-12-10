//! The pill row above the root chat's draft: one chip per attachment and per `@file` the
//! draft names, each removable; past [`VISIBLE`] chips a `+N` pill names the rest.
use std::path::Path;

use crate::app::App;
use tiny_ui::design;

/// The most chips on show.
const VISIBLE: usize = 6;

/// A chip: what it shows, its tooltip, and what removing it does.
struct Chip {
    label: String,
    glyph: &'static str,
    remove: Remove,
}

enum Remove {
    Attachment(usize),
    Reference(String),
}

fn basename(label: &str) -> &str {
    Path::new(label)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(label)
}

impl App {
    /// The `@file` references in the root draft that name a workspace file, without asking the
    /// file system: the workspace's file list says which exist.
    fn draft_references(&self) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for label in super::references::labels(&self.agent.acp.draft) {
            let label = label
                .trim_end_matches(super::references::TRAILING)
                .to_owned();
            if self.files.contains(&label) && !found.contains(&label) {
                found.push(label);
            }
        }
        found
    }

    fn chips(&self) -> Vec<Chip> {
        let context = &self.agent.acp.context;
        let attached = context.labels().enumerate().map(|(index, label)| Chip {
            label: label.to_owned(),
            glyph: tiny_ui::file_icons::TEXT,
            remove: Remove::Attachment(index),
        });
        let named = self.draft_references().into_iter().map(|label| Chip {
            glyph: tiny_ui::icons::FILES,
            remove: Remove::Reference(label.clone()),
            label,
        });
        attached.chain(named).collect()
    }

    /// Whether the root chat shows a chip row.
    pub(super) fn has_chips(&self) -> bool {
        !self.agent.acp.context.is_empty()
            || self.agent.acp.context.loading() > 0
            || self.agent.acp.draft.contains('@') && !self.draft_references().is_empty()
    }

    /// Draws the chip row above the draft. A footer too short for it gets back a summary for
    /// the file button's tooltip instead.
    pub(in crate::agent) fn draw_editor_context(&mut self, ui: &mut egui::Ui) -> Option<String> {
        if self.agent.acp.active_slot != 0 {
            return None;
        }
        for error in self.agent.acp.context.settle() {
            self.notify(error, true);
        }
        if !self.has_chips() {
            return None;
        }
        let chips = self.chips();
        let loading = self.agent.acp.context.loading();
        if ui.available_height() < design::BUTTON * 3.0 {
            let labels: Vec<&str> = chips.iter().map(|c| c.label.as_str()).collect();
            return Some(labels.join(", "));
        }
        // Chips belong to the next message; a queued one carries its own, so these stay live.
        let enabled = true;
        let mut removed = None;
        let row = egui::vec2(ui.available_width(), design::BUTTON);
        ui.allocate_ui_with_layout(
            row,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT;
                for chip in chips.iter().take(VISIBLE) {
                    if self.chip(ui, chip, enabled) {
                        removed = Some(&chip.remove);
                    }
                }
                let hidden = chips.len().saturating_sub(VISIBLE);
                if hidden > 0 {
                    let rest: Vec<&str> =
                        chips[VISIBLE..].iter().map(|c| c.label.as_str()).collect();
                    let more = ui
                        .add(egui::Label::new(format!("+{hidden}")).selectable(false))
                        .on_hover_text(rest.join("\n"));
                    crate::shell::smoke::publish_button(ui.ctx(), "More attachments", more.rect);
                }
                if loading > 0 {
                    design::loader::wait_arc(ui, design::ICON, self.theme.weak_text);
                }
            },
        );
        ui.add_space(design::UNIT);
        match removed {
            Some(Remove::Attachment(index)) => self.agent.acp.context.remove(*index),
            Some(Remove::Reference(label)) => remove_reference(&mut self.agent.acp.draft, label),
            None => {}
        }
        None
    }

    fn chip(&self, ui: &mut egui::Ui, chip: &Chip, enabled: bool) -> bool {
        let fill = tiny_ui::theme::mix(self.theme.panel, self.theme.accent, 0.18);
        let text = egui::RichText::new(format!(
            "{}  {}  {}",
            chip.glyph,
            basename(&chip.label),
            tiny_ui::icons::CLOSE
        ))
        .color(self.theme.text);
        let name = format!("Remove {}", chip.label);
        let response = ui
            .add_enabled(
                enabled,
                egui::Button::new(text)
                    .truncate()
                    .fill(fill)
                    .corner_radius(design::RADIUS_CARD),
            )
            .on_hover_text(&name);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
        crate::shell::smoke::publish_button(ui.ctx(), &name, response.rect);
        response.clicked()
    }
}

/// Removes every `@label` (quoted or not) from the draft, with the space after it.
fn remove_reference(draft: &mut String, label: &str) {
    for token in [
        format!("{} ", crate::agent::composer::reference(label)),
        crate::agent::composer::reference(label),
    ] {
        while let Some(at) = draft.find(&token) {
            draft.replace_range(at..at + token.len(), "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::remove_reference;

    #[test]
    fn removing_a_reference_chip_takes_its_token_out_of_the_draft() {
        let mut draft = "see @src/main.rs and @\"design notes.md\" now".to_owned();
        remove_reference(&mut draft, "src/main.rs");
        remove_reference(&mut draft, "design notes.md");
        assert_eq!(draft, "see and now");
    }
}
