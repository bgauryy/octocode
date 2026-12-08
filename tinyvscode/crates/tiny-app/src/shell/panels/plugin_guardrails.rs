//! Extension Isolation & Guardrail banners inside `SideView::Plugins`:
//! 1. Active Stack Profile pill + Strict "3-to-5 Extension Cap" indicator & over-cap warning.
//! 2. Interactive Extension Bisect control bar (`Good` / `Bad` / `Cancel`) when bisect is active.

use eframe::egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use tiny_config::RECOMMENDED_MAX_PLUGINS;

use crate::app::{Action, App};
use crate::look::design;
use crate::look::theme::mix;
use crate::shell::overlay::OverlayKind;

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
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button(format!("Profile: {}", self.active_profile))
                    .on_hover_text("Switch or create an isolated Stack Profile")
                    .clicked()
                {
                    actions.push(Action::Open(OverlayKind::Profiles));
                }
                if ui
                    .small_button("Process Explorer")
                    .on_hover_text("Inspect live LSP, plugin worker and memory footprint")
                    .clicked()
                {
                    actions.push(Action::OpenProcessExplorer);
                }
                if self.bisect.is_none()
                    && enabled >= 2
                    && ui
                        .small_button("Bisect")
                        .on_hover_text(
                            "Binary-search enabled plugins to isolate CPU/memory regressions",
                        )
                        .clicked()
                {
                    actions.push(Action::StartPluginBisect);
                }
                // After the buttons, so they stay together when the row wraps.
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{enabled} of {RECOMMENDED_MAX_PLUGINS} active"))
                            .size(design::SMALL)
                            .color(tone),
                    )
                    .wrap_mode(egui::TextWrapMode::Extend),
                );
            });

            if over_cap {
                ui.add_space(0.5 * design::UNIT);
                Frame::NONE
                    .fill(mix(self.theme.panel, tone, 0.12))
                    .stroke(Stroke::new(1.0, mix(self.theme.border, tone, 0.55)))
                    .corner_radius(CornerRadius::same(design::RADIUS))
                    .inner_margin(Margin::same(design::PAD / 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Lean Guardrail: {enabled} plugins enabled (recommended <= {RECOMMENDED_MAX_PLUGINS} per profile). Split stacks via Profiles to keep unused servers unloaded."
                            ))
                            .size(design::SMALL)
                            .color(tone),
                        );
                    });
            }

            if let Some(bisect) = &self.bisect {
                ui.add_space(0.5 * design::UNIT);
                Frame::NONE
                    .fill(mix(self.theme.panel, self.theme.accent, 0.14))
                    .stroke(Stroke::new(1.0, self.theme.accent))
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
