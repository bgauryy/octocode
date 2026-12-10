//! Separate the decision, exact request and agent's explanation without hiding scope.
use super::{PromptReply, publish_button};
use egui::{Button, Label, RichText, Ui, vec2};
use tiny_core::agent::acp::{PermissionOption, PromptKind};
use tiny_ui::design;

pub(super) fn description(ui: &mut Ui, kind: PromptKind, title: &str) {
    let question = kind == PromptKind::Question;
    let heading = if question {
        "Your input is needed"
    } else {
        "Approval required"
    };
    ui.label(
        RichText::new(heading)
            .small()
            .strong()
            .color(ui.visuals().hyperlink_color),
    );
    ui.add_space(design::UNIT);
    if question {
        ui.add(Label::new(RichText::new(title).strong()).wrap());
        return;
    }
    let (request, reason) = title
        .split_once(" — agent's reason: ")
        .unwrap_or((title, ""));
    let (action, details) = request.split_once(" · ").unwrap_or((request, ""));
    ui.add(Label::new(RichText::new(action).strong()).wrap());
    if !reason.is_empty() {
        ui.add(
            Label::new(format!("Agent’s reason: {reason}"))
                .wrap()
                .selectable(true),
        );
    }
    if !details.is_empty() {
        ui.add_space(design::UNIT);
        tiny_ui::scroll::vertical()
            .id_salt("approval-request")
            .max_height(120.0)
            .show(ui, |ui| {
                ui.add(
                    Label::new(RichText::new(details).monospace().small())
                        .wrap()
                        .selectable(true),
                );
            });
        let copy = ui.small_button("Copy request");
        if copy.clicked() {
            ui.ctx().copy_text(title.to_owned());
        }
    }
}

pub(super) fn choices(
    ui: &mut Ui,
    id: u64,
    options: &[PermissionOption],
    choice: &mut Option<PromptReply>,
) {
    // A vertical choice list in narrow panes keeps long permission scopes readable.
    let narrow = ui.available_width() < 420.0;
    let width = ui.available_width();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(design::UNIT, design::UNIT);
        for option in options {
            let width = if narrow && option.name.chars().count() > 22 {
                width
            } else {
                0.0
            };
            let mut button = Button::new(RichText::new(&option.name).size(design::TEXT))
                .min_size(vec2(width, design::BUTTON))
                .wrap();
            if option.kind == "allow_once" {
                button = button.fill(ui.visuals().selection.bg_fill);
            }
            let response = ui.add(button);
            design::focus_ring(ui, &response);
            publish_button(
                ui.ctx(),
                &format!("acp-perm:{}", option.name),
                response.rect,
            );
            if response.clicked() {
                *choice = Some(PromptReply::Select(id, option.option_id.clone()));
            }
        }
    });
}
