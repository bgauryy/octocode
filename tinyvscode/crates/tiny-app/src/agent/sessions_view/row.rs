use super::Source;
use crate::look::design;
use crate::shell::smoke::publish_button;
use egui::{Align, Button, Layout, Ui};

pub(super) fn session_row(
    ui: &mut Ui,
    source: &Source<'_>,
    row: &tiny_agent::acp::SessionSummary,
    archived: bool,
) -> (bool, bool) {
    ui.push_id(&row.id, |ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), design::ROW),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT;
                let (label, action) = if archived {
                    ("Restore", "Restore session")
                } else {
                    ("Archive", "Archive session")
                };
                let toggle = ui
                    .add_enabled(
                        source.store.is_some(),
                        Button::new(label)
                            .small()
                            .min_size(egui::vec2(0.0, design::ROW))
                            .frame_when_inactive(false),
                    )
                    .on_hover_text(action);
                publish_button(ui.ctx(), action, toggle.rect);
                let active = source.current == Some(&row.id);
                let title = Button::selectable(active, &row.title)
                    .right_text("")
                    .truncate()
                    .min_size(egui::vec2(ui.available_width(), design::ROW));
                let response = ui.add_enabled(
                    source.idle && (active || source.caps.can_load_session),
                    title,
                );
                publish_button(ui.ctx(), &format!("session:{}", row.title), response.rect);
                let detail = row
                    .updated_at
                    .as_ref()
                    .map_or_else(|| row.title.clone(), |at| format!("{} · {at}", row.title));
                (response.on_hover_text(detail).clicked(), toggle.clicked())
            },
        )
        .inner
    })
    .inner
}
