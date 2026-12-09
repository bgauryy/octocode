//! Extension Isolation & Guardrail banners inside `SideView::Plugins`:
//! 1. Active Stack Profile pill + Strict "3-to-5 Extension Cap" indicator & over-cap warning.
//! 2. Interactive Extension Bisect control bar (`Good` / `Bad` / `Cancel`) when bisect is active.

use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Ui};
use tiny_core::config::RECOMMENDED_MAX_PLUGINS;

use crate::app::{Action, App};
use crate::shell::overlay::OverlayKind;
use tiny_ui::design;
use tiny_ui::theme::mix;

impl App {
    pub(super) fn draw_plugin_guardrails(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let enabled = self.plugins.iter().filter(|p| p.is_enabled()).count();
        let over_cap = enabled > RECOMMENDED_MAX_PLUGINS;
        let tone = if over_cap {
            ui.visuals().warn_fg_color
        } else {
            self.theme.weak_text
        };

        design::padded(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0 * design::UNIT;
                if design::button(ui, &format!("Profile: {}", self.active_profile))
                    .on_hover_text("Switch or create an isolated Stack Profile")
                    .clicked()
                {
                    actions.push(Action::Open(OverlayKind::Profiles));
                }
                // The count at the right; over the cap it turns to the warning color and
                // says why on hover, without a box of its own.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let count = ui.label(
                        RichText::new(format!("{enabled} of {RECOMMENDED_MAX_PLUGINS} active"))
                            .size(design::SMALL)
                            .color(tone),
                    );
                    if over_cap {
                        count.on_hover_text(format!(
                            "{enabled} plugins are enabled; {RECOMMENDED_MAX_PLUGINS} or fewer per \
                             profile keeps the editor lean. Split them across profiles."
                        ));
                    }
                });
            });
            // The tools as quiet text links under the profile.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0 * design::UNIT;
                let link = |ui: &mut Ui, text: &str, tip: &str| {
                    let text = RichText::new(text)
                        .size(design::SMALL)
                        .color(self.theme.link);
                    ui.add(egui::Button::new(text).frame(false))
                        .on_hover_text(tip)
                        .clicked()
                };
                if link(
                    ui,
                    "Process Explorer",
                    "Inspect live LSP, plugin worker and memory footprint",
                ) {
                    actions.push(Action::OpenProcessExplorer);
                }
                if self.bisect.is_none()
                    && enabled >= 2
                    && link(
                        ui,
                        "Bisect",
                        "Binary-search enabled plugins to isolate CPU/memory regressions",
                    )
                {
                    actions.push(Action::StartPluginBisect);
                }
            });

            if let Some(bisect) = &self.bisect {
                ui.add_space(0.5 * design::UNIT);
                Frame::NONE
                    .fill(mix(self.theme.panel, self.theme.accent, 0.14))
                    .corner_radius(CornerRadius::same(design::RADIUS))
                    .inner_margin(Margin::same(design::PAD / 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Extension Bisect · Step {} ({} suspects left, {} active now)",
                                bisect.step,
                                bisect.candidates.len(),
                                bisect.active_batch.len()
                            ))
                            .size(design::SMALL)
                            .strong()
                            .color(self.theme.text),
                        );
                        ui.horizontal(|ui| {
                            if ui.small_button("Good (No Issue)").clicked() {
                                actions.push(Action::BisectStep { bad: false });
                            }
                            if ui.small_button("Bad (Issue Present)").clicked() {
                                actions.push(Action::BisectStep { bad: true });
                            }
                            if ui.small_button("Stop Bisect").clicked() {
                                actions.push(Action::StopPluginBisect);
                            }
                        });
                    });
            }
        });
    }
}
