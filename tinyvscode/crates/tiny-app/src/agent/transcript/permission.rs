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
    ui.horizontal(|ui| {
        let tone = if question {
            ui.visuals().hyperlink_color
        } else {
            let warn = ui.visuals().warn_fg_color;
            ui.label(RichText::new(tiny_ui::icons::WARNING).color(warn));
            warn
        };
        ui.label(RichText::new(heading).small().strong().color(tone));
    });
    ui.add_space(design::UNIT);
    if question {
        ui.add(Label::new(RichText::new(title).strong()).wrap());
        return;
    }
    let (request, reason) = title
        .split_once(" — agent's reason: ")
        .unwrap_or((title, ""));
    let (action, details) = request.split_once(" · ").unwrap_or((request, ""));
    // What is asked first: the action in small words, then the exact command in the code
    // font, then the agent's reason as a quiet second line.
    let weak = ui.visuals().weak_text_color();
    if details.is_empty() {
        ui.add(Label::new(RichText::new(action).strong()).wrap());
    } else {
        ui.label(RichText::new(action).small().color(weak));
        design::well(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            tiny_ui::scroll::vertical()
                .id_salt("approval-request")
                .max_height(120.0)
                .show(ui, |ui| {
                    ui.add(
                        Label::new(RichText::new(details).monospace())
                            .wrap()
                            .selectable(true),
                    );
                });
        });
    }
    if !reason.is_empty() {
        ui.add(
            Label::new(
                RichText::new(format!("Agent’s reason: {reason}"))
                    .small()
                    .color(weak),
            )
            .wrap()
            .selectable(true),
        );
    }
    if !details.is_empty() {
        let copy = super::action(ui, "Copy request", weak);
        if copy.clicked() {
            ui.ctx().copy_text(title.to_owned());
        }
    }
}

/// How an answer weighs: the one-time allow is the primary action, a lasting allow the
/// secondary one, a refusal a quiet word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Weight {
    Primary,
    Secondary,
    Ghost,
}

fn weight(option: &PermissionOption) -> Weight {
    let refusal = option.kind.starts_with("reject")
        || ["deny", "reject", "no"]
            .iter()
            .any(|word| option.name.to_ascii_lowercase().starts_with(word));
    if refusal {
        Weight::Ghost
    } else if option.kind == "allow_once" {
        Weight::Primary
    } else {
        Weight::Secondary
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
    let mut primary_used = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(design::UNIT, design::UNIT);
        for option in options {
            let width = if narrow && option.name.chars().count() > 22 {
                width
            } else {
                0.0
            };
            // One primary answer in a card: the first one-time allow.
            let weight = match weight(option) {
                Weight::Primary if primary_used => Weight::Secondary,
                other => other,
            };
            let response = match weight {
                Weight::Primary => {
                    primary_used = true;
                    let ink = tiny_ui::theme::readable_on(ui.visuals().hyperlink_color);
                    design::primary_button(ui, &option.name, ink, width)
                }
                Weight::Secondary => ui.add(
                    Button::new(RichText::new(&option.name).size(design::TEXT))
                        .min_size(vec2(width, design::BUTTON))
                        .wrap(),
                ),
                Weight::Ghost => ui.add(
                    Button::new(RichText::new(&option.name).size(design::TEXT))
                        .frame(false)
                        .min_size(vec2(width, design::BUTTON))
                        .wrap(),
                ),
            };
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
