//! The provider row at the top of a new API profile: each fills the dialect, the base URL and,
//! while the name is empty or another preset's, the name. The key and models stay the person's.
use egui::Ui;
use tiny_core::config::{AgentProfile, ApiPreset};
use tiny_ui::design;

use super::layout;

/// The caption above the provider choices.
pub(super) const START_FROM: &str = "Provider";

pub(super) fn row(ui: &mut Ui, id: &mut String, spec: &mut AgentProfile) {
    layout::caption(ui, START_FROM);
    let current = ApiPreset::of(spec).filter(|preset| spec.wire == Some(preset.wire));
    ui.horizontal_wrapped(|ui| {
        for preset in ApiPreset::ALL {
            let segment =
                design::segment(ui, preset.label, preset.base_url, current == Some(preset));
            crate::shell::smoke::publish_button(ui.ctx(), preset.label, segment.rect);
            if segment.clicked() {
                preset.apply(spec);
                if id.is_empty() || ApiPreset::ALL.iter().any(|p| p.id == id.as_str()) {
                    preset.id.clone_into(id);
                }
            }
        }
    });
}
