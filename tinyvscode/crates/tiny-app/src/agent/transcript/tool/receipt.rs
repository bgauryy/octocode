//! Independently inspectable request and response receipts.
use crate::shell::smoke::publish_button;
use egui::{Button, Color32, Id, RichText, Ui, collapsing_header::CollapsingState, vec2};
use tiny_ui::{design, icons};

pub(super) struct Receipt<'a> {
    label: &'static str,
    key: &'static str,
    text: &'a str,
    state: CollapsingState,
}

impl<'a> Receipt<'a> {
    pub(super) fn new(
        ui: &Ui,
        tool: Id,
        label: &'static str,
        key: &'static str,
        text: &'a str,
    ) -> Self {
        let id = tool.with(key);
        Self {
            label,
            key,
            text,
            state: CollapsingState::load_with_default_open(ui.ctx(), id, false),
        }
    }

    pub(super) fn toggle(&mut self, ui: &mut Ui, tool_id: &str, scroll_id: Id, muted: Color32) {
        let expanded = self.state.is_open();
        let arrow = if expanded {
            icons::EXPANDED
        } else {
            icons::COLLAPSED
        };
        let ink = if expanded {
            ui.visuals().text_color()
        } else {
            muted
        };
        let button = ui.add(
            Button::new(
                RichText::new(format!("{arrow} {}", self.label))
                    .small()
                    .color(ink),
            )
            .frame_when_inactive(expanded)
            .selected(expanded)
            .min_size(vec2(0., design::ROW))
            .truncate(),
        );
        if button.clicked() {
            self.state.toggle(ui);
            super::super::scroll::inspect(ui, scroll_id, self.state.id(), self.state.is_open());
            if self.state.is_open() {
                button.scroll_to_me(Some(egui::Align::Min));
            }
        }
        design::disclosure_info(ui, &button, self.label, self.state.is_open());
        design::focus_ring(ui, &button);
        publish_button(
            ui.ctx(),
            &format!("acp-{}:{tool_id}", self.key),
            button.rect,
        );
    }

    pub(super) fn body(&mut self, ui: &mut Ui) {
        let label = self.label;
        let text = self.text;
        let id = self.state.id();
        self.state.show_body_unindented(ui, |ui| {
            design::well(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).small().strong());
                    let copy = super::super::action(ui, "Copy", ui.visuals().weak_text_color())
                        .on_hover_text(format!("Copy the full {label}"));
                    if copy.clicked() {
                        ui.ctx().copy_text(text.to_owned());
                    }
                });
                super::trim::show(ui, id, text);
            });
        });
    }
}
