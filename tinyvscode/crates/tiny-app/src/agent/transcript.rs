//! Transcript rows for the dock and editor. Only events received from the agent appear here.
use std::sync::Arc;

use egui::{
    Align, Button, Color32, CornerRadius, Frame, Label, Layout, Margin, Response, RichText,
    TextStyle, Ui, vec2,
};
use tiny_core::agent::acp::PermissionOption;

use super::{
    AcpPhase,
    acp::{ChatEntry, chat_text::ReplyState},
};
use crate::editor::highlight::Language;
use crate::shell::smoke::publish_button;
use tiny_ui::{
    design,
    theme::{Theme, mix},
};

mod long;
#[cfg(test)]
mod message_tests;
mod plan;
#[cfg(test)]
mod receipt_tests;
mod reply_copy;
pub(super) mod scroll;
mod thinking;
mod tool;

type Target = (String, Option<u32>, bool);

/// The column an activity row (reasoning, the plan, a tool) keeps for its mark: one row
/// wide, so the three share a left edge, and what a row discloses hangs under its label.
const GUTTER: f32 = design::ROW;

pub(super) enum PromptReply {
    Select(u64, String),
    Custom(u64, String),
}

#[derive(Clone, Copy)]
pub(super) struct TurnDisplay {
    pub(super) omitted: usize,
    pub(super) scroll_id: egui::Id,
    pub(super) can_animate_thought: bool,
    pub(super) phase: AcpPhase,
}

pub(super) fn draw_entries(
    ui: &mut Ui,
    entries: &mut [ChatEntry],
    turn: TurnDisplay,
    language_of: &dyn Fn(&str) -> Option<Arc<Language>>,
    theme: &Theme,
    chat: &mut crate::markdown::chat::ChatContent,
    clicked_target: &mut Option<Target>,
) {
    let colors = (theme.text, theme.weak_text, theme.added);
    let omitted = turn.omitted;
    if omitted > 0 {
        ui.weak(format!(
            "Showing the latest {} chat entries ({omitted} earlier).",
            entries.len()
        ));
    }
    let current_start = entries
        .iter()
        .rposition(|entry| matches!(entry, ChatEntry::User(_)))
        .unwrap_or(0);
    let show_reply_cue = streaming_reply_is_current(&entries[current_start..], turn);
    let mut index = 0;
    while index < entries.len() {
        let next = index
            + 1
            + entries[index + 1..]
                .iter()
                .take_while(|e| {
                    matches!(e, ChatEntry::Continuation { .. }) && e.role() == entries[index].role()
                })
                .count();
        let entry_id = omitted.saturating_add(index);
        let phase = if index < current_start {
            AcpPhase::Idle
        } else {
            turn.phase
        };
        let paged = next > index + 1 || matches!(entries[index], ChatEntry::Continuation { .. });
        if entries[index].role() == Some(super::acp::chat_text::Role::Thought) {
            let active = turn.can_animate_thought && next == entries.len();
            ui.push_id(("chat-entry", entry_id), |ui| {
                let inks = (colors.1, colors.0);
                thinking::show(ui, turn.scroll_id, active, inks, theme.shimmer(), |ui| {
                    if paged {
                        long::show(ui, &entries[index..next]);
                    } else if let ChatEntry::Thought { rev, text, view } = &mut entries[index] {
                        view.show_chat(ui, *rev, text, language_of, chat);
                    }
                });
            });
        } else if paged {
            ui.push_id(("chat-entry", entry_id), |ui| {
                long::show(ui, &entries[index..next]);
            });
        } else if let ChatEntry::Plan {
            entries: tasks,
            outcome,
        } = &entries[index]
        {
            if tasks.is_empty() {
                index = next;
                continue;
            }
            ui.push_id(("chat-entry", entry_id), |ui| {
                plan::show(
                    ui,
                    tasks,
                    *outcome,
                    phase == AcpPhase::Cancelling,
                    phase == AcpPhase::Busy && turn.can_animate_thought,
                    colors,
                );
            });
        } else if let ChatEntry::Tool(activity) = &entries[index] {
            ui.push_id(("chat-entry", entry_id), |ui| {
                let live = phase == AcpPhase::Busy && turn.can_animate_thought;
                tool::show(
                    ui,
                    activity,
                    (phase, live),
                    turn.scroll_id,
                    colors,
                    clicked_target,
                );
            });
        } else {
            draw_chat_entry(ui, entry_id, &mut entries[index], language_of, colors, chat);
        }
        reply_copy::footer(
            ui,
            entry_id,
            &entries[index..next],
            show_reply_cue && next == entries.len(),
        );
        if let Some(following) = entries.get(next) {
            let gap = match (&entries[index], following) {
                (ChatEntry::User(_), _) | (_, ChatEntry::User(_)) => 4.0,
                (entry, following) if is_activity(entry) && is_activity(following) => 1.0,
                _ => 2.5,
            };
            ui.add_space(design::UNIT * gap);
        }
        index = next;
    }
}

fn streaming_reply_is_current(entries: &[ChatEntry], turn: TurnDisplay) -> bool {
    turn.phase == AcpPhase::Busy
        && turn.can_animate_thought
        && entries.last().and_then(ChatEntry::reply_state) == Some(ReplyState::Streaming)
        && !entries.iter().any(|entry| {
            matches!(entry, ChatEntry::Tool(tool) if tool.outcome == tiny_core::agent::event::Outcome::Running)
        })
}

fn is_activity(entry: &ChatEntry) -> bool {
    matches!(
        entry,
        ChatEntry::Tool(_) | ChatEntry::Plan { .. } | ChatEntry::Note { .. }
    ) || entry.role() == Some(super::acp::chat_text::Role::Thought)
}

fn draw_chat_entry(
    ui: &mut Ui,
    idx: usize,
    entry: &mut ChatEntry,
    language_of: &dyn Fn(&str) -> Option<Arc<Language>>,
    colors: (Color32, Color32, Color32),
    chat: &mut crate::markdown::chat::ChatContent,
) {
    let (text, muted, _) = colors;
    ui.push_id(("chat-entry", idx), |ui| match entry {
        ChatEntry::User(prompt) => user_turn(ui, prompt, text),
        ChatEntry::Agent {
            rev, text, view, ..
        } => {
            view.show_chat(ui, *rev, text, language_of, chat);
        }
        ChatEntry::Image(image) => {
            use crate::markdown::chat::Thumbnail;
            let width = ui.available_width();
            let size = image.size(width);
            if ui.is_rect_visible(egui::Rect::from_min_size(
                ui.cursor().min,
                size.max(vec2(1., 18.)),
            )) {
                match image.preview(ui.ctx(), &chat.folder) {
                    Thumbnail::Ready(texture) => {
                        ui.image((texture.id(), image.size(width)));
                    }
                    Thumbnail::Loading => {
                        ui.weak("Loading image…");
                    }
                    Thumbnail::Unavailable => {
                        ui.weak("Image preview unavailable");
                    }
                }
            } else {
                ui.allocate_space(size);
            }
        }
        ChatEntry::Thought { .. }
        | ChatEntry::Continuation { .. }
        | ChatEntry::Plan { .. }
        | ChatEntry::Tool(_) => unreachable!("handled by draw_entries"),
        ChatEntry::Note { text: note, .. } => {
            ui.label(
                RichText::new(note.as_str())
                    .text_style(TextStyle::Small)
                    .color(muted),
            );
        }
    });
}

fn user_turn(ui: &mut Ui, prompt: &str, text: Color32) {
    let padding = Margin::symmetric(design::PAD + design::PAD / 2, design::PAD);
    let wrap_width = (ui.available_width() * 0.88).min(640.0) - padding.sum().x;
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout(prompt.to_owned(), font, text, wrap_width.max(1.0));
    let fill = mix(
        ui.visuals().panel_fill,
        ui.visuals().hyperlink_color,
        if ui.visuals().dark_mode { 0.14 } else { 0.08 },
    );
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        Frame::NONE
            .fill(fill)
            .inner_margin(padding)
            // The corner nearest the sender is tighter: the bubble's tail.
            .corner_radius(CornerRadius {
                se: design::RADIUS,
                ..CornerRadius::same(design::RADIUS_BUBBLE)
            })
            .show(ui, |ui| {
                ui.add(Label::new(galley).selectable(true).halign(Align::Min));
            });
    });
}

fn action(ui: &mut Ui, label: &str, ink: Color32) -> Response {
    let button = ui.add(
        Button::new(RichText::new(label).small().color(ink))
            .frame_when_inactive(false)
            .min_size(vec2(0., design::ROW))
            .truncate(),
    );
    design::focus_ring(ui, &button);
    button
}

pub(super) fn draw_permission_card(
    ui: &mut Ui,
    request_id: u64,
    kind: tiny_core::agent::acp::PromptKind,
    title: &str,
    options: &[PermissionOption],
    custom_draft: &mut String,
    choice: &mut Option<PromptReply>,
) {
    design::card(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        if kind == tiny_core::agent::acp::PromptKind::Question {
            ui.label(
                RichText::new("Question")
                    .small()
                    .color(ui.visuals().hyperlink_color),
            );
        }
        ui.add(Label::new(RichText::new(title).strong()).wrap());
        ui.add_space(design::UNIT);
        ui.horizontal_wrapped(|ui| {
            for opt in options {
                let button = ui.add(
                    Button::new(&opt.name)
                        .min_size(vec2(0.0, design::BUTTON))
                        .corner_radius(design::RADIUS_CARD),
                );
                publish_button(ui.ctx(), &format!("acp-perm:{}", opt.name), button.rect);
                if button.clicked() {
                    *choice = Some(PromptReply::Select(request_id, opt.option_id.clone()));
                }
            }
        });
        if kind == tiny_core::agent::acp::PromptKind::Question {
            ui.add_space(design::UNIT * 0.75);
            ui.horizontal(|ui| {
                let reply_width = 56.0;
                let text_width = (ui.available_width() - reply_width - design::UNIT).max(60.0);
                let edit = ui.add_sized(
                    vec2(text_width, design::BUTTON),
                    egui::TextEdit::singleline(custom_draft)
                        .hint_text("Other — type your own answer…"),
                );
                publish_button(ui.ctx(), "acp-ask-custom-input", edit.rect);
                let enter = edit.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && !custom_draft.trim().is_empty();
                let send_btn = ui.add_enabled(
                    !custom_draft.trim().is_empty(),
                    Button::new("Reply")
                        .min_size(vec2(reply_width, design::BUTTON))
                        .corner_radius(design::RADIUS_CARD),
                );
                publish_button(ui.ctx(), "acp-ask-custom-reply", send_btn.rect);
                if enter || send_btn.clicked() {
                    *choice = Some(PromptReply::Custom(
                        request_id,
                        custom_draft.trim().to_owned(),
                    ));
                }
            });
        }
    });
}
