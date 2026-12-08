//! Transcript rows for the dock and editor. Only events received from the agent appear here.
use std::sync::Arc;

use egui::{Button, Color32, Frame, Label, Margin, RichText, Stroke, TextStyle, Ui, vec2};
use tiny_agent::acp::{PermissionOption, ToolUpdate};

use super::{acp::ChatEntry, panel::outcome_mark};
use crate::editor::highlight::Language;
use crate::look::{design, icons, theme::mix};
use crate::shell::smoke::publish_button;

type Target = (String, Option<u32>, bool);
type PermissionChoice = (u64, String);

pub(super) fn draw_chat_entry(
    ui: &mut Ui,
    idx: usize,
    entry: &mut ChatEntry,
    language_of: &dyn Fn(&str) -> Option<Arc<Language>>,
    colors: (Color32, Color32, Color32),
    clicked_target: &mut Option<Target>,
) {
    let (text, muted, added) = colors;
    ui.push_id(("chat-entry", idx), |ui| match entry {
        ChatEntry::User(prompt) => {
            ui.add_space(design::UNIT);
            Frame::NONE
                .fill(mix(ui.visuals().panel_fill, text, 0.11))
                .stroke(Stroke::new(1.0, mix(ui.visuals().panel_fill, text, 0.19)))
                .inner_margin(Margin::symmetric(design::PAD * 2, design::PAD + 2))
                .corner_radius(design::RADIUS * 3)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add(
                        Label::new(
                            RichText::new(prompt.as_str()).color(text).size(
                                TextStyle::Body
                                    .resolve(ui.style())
                                    .size
                                    .max(design::TEXT + 1.0),
                            ),
                        )
                        .wrap(),
                    );
                });
            ui.add_space(design::UNIT);
        }
        ChatEntry::Thought { rev, text, view } => {
            ui.collapsing(
                RichText::new("Reasoning summary")
                    .size(design::SMALL)
                    .color(muted),
                |ui| {
                    view.show_keyed(ui, *rev, text, language_of);
                },
            );
        }
        ChatEntry::Agent { rev, text, view } => {
            ui.scope(|ui| {
                if let Some(font) = ui.style_mut().text_styles.get_mut(&TextStyle::Body) {
                    font.size = font.size.max(design::TEXT + 1.0);
                }
                view.show_keyed(ui, *rev, text, language_of);
            });
            if !text.is_empty() {
                let copy = ui
                    .add(
                        Button::new(
                            RichText::new(format!("{}  Copy", icons::FILES))
                                .size(design::SMALL)
                                .color(muted),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Copy reply as Markdown");
                publish_button(ui.ctx(), &format!("copy-reply:{idx}"), copy.rect);
                if copy.clicked() {
                    ui.ctx().copy_text(text.clone());
                }
            }
        }
        ChatEntry::Tool(tool) => tool_row(ui, tool, added, muted, clicked_target),
        ChatEntry::Note(note) => {
            ui.label(
                RichText::new(note.as_str())
                    .size(design::SMALL)
                    .color(muted),
            );
        }
    });
}

fn tool_row(
    ui: &mut Ui,
    tool: &ToolUpdate,
    added: Color32,
    muted: Color32,
    target: &mut Option<Target>,
) {
    let (glyph, tint) = outcome_mark(&tool.outcome, ui, added, muted);
    let status = match &tool.outcome {
        tiny_agent::event::Outcome::Running => "In progress",
        tiny_agent::event::Outcome::Unconfirmed => "Outcome unknown",
        tiny_agent::event::Outcome::Ok(_) => "Completed",
        tiny_agent::event::Outcome::Error(_) => "Failed",
    };
    Frame::NONE
        .fill(mix(ui.visuals().panel_fill, muted, 0.06))
        .stroke(Stroke::new(1.0, design::line_color(ui)))
        .inner_margin(Margin::symmetric(design::PAD + 2, design::PAD))
        .corner_radius(design::RADIUS * 2)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = design::UNIT;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT;
                ui.label(RichText::new(glyph).color(tint));
                ui.add(Label::new(RichText::new(&tool.title).strong()).wrap());
                ui.label(RichText::new(status).small().color(muted));
            });
            for (idx, (path, line)) in tool.locations.iter().enumerate() {
                let location = line.map_or_else(|| path.clone(), |n| format!("{path}:{n}"));
                let button = ui
                    .add(
                        Button::new(RichText::new(&location).small())
                            .min_size(vec2(0.0, design::ROW))
                            .truncate(),
                    )
                    .on_hover_text(format!("Open {location}"));
                if idx == 0 {
                    publish_button(ui.ctx(), &format!("acp-tool:{}", tool.id), button.rect);
                }
                if button.clicked() {
                    *target = Some((path.clone(), *line, tool.has_diff));
                }
            }
            if let Some(output) = &tool.output {
                ui.collapsing("Output", |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(200.0)
                        .show(ui, |ui| {
                            ui.add(
                                Label::new(RichText::new(output.as_ref()).monospace().small())
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                });
            }
            if let tiny_agent::event::Outcome::Error(reason) = &tool.outcome
                && !reason.is_empty()
                && !reason.eq_ignore_ascii_case(status)
            {
                ui.add(Label::new(RichText::new(reason).small().color(tint)).wrap());
            }
        });
}

pub(super) fn draw_permission_card(
    ui: &mut Ui,
    request_id: u64,
    title: &str,
    options: &[PermissionOption],
    choice: &mut Option<PermissionChoice>,
) {
    Frame::NONE
        .fill(mix(
            ui.visuals().panel_fill,
            ui.visuals().text_color(),
            0.035,
        ))
        .stroke(Stroke::new(1.0, design::line_color(ui)))
        .inner_margin(Margin::same(design::PAD + 2))
        .corner_radius(design::RADIUS * 2)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(Label::new(RichText::new(title).strong()).wrap());
            ui.add_space(design::UNIT);
            ui.horizontal_wrapped(|ui| {
                for opt in options {
                    let button = ui.add(
                        Button::new(&opt.name)
                            .min_size(vec2(0.0, design::BUTTON))
                            .corner_radius(design::RADIUS * 2),
                    );
                    publish_button(ui.ctx(), &format!("acp-perm:{}", opt.name), button.rect);
                    if button.clicked() {
                        *choice = Some((request_id, opt.option_id.clone()));
                    }
                }
            });
        });
}
