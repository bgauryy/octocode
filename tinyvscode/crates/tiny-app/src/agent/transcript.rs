//! Transcript rows for the dock and editor. Only events received from the agent appear here.
use std::sync::Arc;

use egui::{Button, Color32, Response, RichText, Ui, vec2};
use tiny_core::agent::acp::PermissionOption;

use super::{
    AcpPhase,
    acp::{ChatEntry, chat_text::ReplyState},
};
use crate::editor::highlight::Language;
use crate::shell::smoke::publish_button;
use tiny_ui::{design, theme::Theme};

#[cfg(test)]
mod awaiting_tests;
mod clock;
pub(super) mod footer;
mod long;
#[cfg(test)]
mod message_tests;
mod note;
mod permission;
#[cfg(test)]
mod permission_tests;
mod plan;
#[cfg(test)]
mod receipt_tests;
mod reply_copy;
pub(super) mod scroll;
mod thinking;
mod tool;
mod user;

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
        let top = ui.cursor().top();
        let mut next = index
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
            let raw = thinking::raw(&entries[index..next]);
            ui.push_id(("chat-entry", entry_id), |ui| {
                let inks = (colors.1, colors.0);
                let wave = theme.shimmer();
                thinking::show(ui, turn.scroll_id, active, inks, wave, &raw, |ui| {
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
                    (colors.0, colors.1, colors.2, theme.ai),
                );
            });
        } else if matches!(entries[index], ChatEntry::Tool(_)) {
            let live = phase == AcpPhase::Busy && turn.can_animate_thought;
            let place = (index, entry_id, turn.scroll_id);
            let tones = (colors.0, colors.1, colors.2, theme.ai);
            next = draw_tools(ui, entries, place, (phase, live), tones, clicked_target);
        } else {
            draw_chat_entry(ui, entry_id, &mut entries[index], language_of, theme, chat);
        }
        let cue = show_reply_cue && next == entries.len();
        reply_copy::footer(ui, entry_id, &entries[index..next], cue, top);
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
    let waiting =
        entries.len() == current_start + 1 && matches!(entries.last(), Some(ChatEntry::User(_)));
    if waiting && turn.phase == AcpPhase::Busy && turn.can_animate_thought {
        ui.add_space(design::UNIT * 4.0);
        awaiting_first_reply(ui, theme);
    }
}

/// The turn was sent and nothing has come back yet: a live line under the message, so the
/// wait reads as work under way rather than an empty transcript.
fn awaiting_first_reply(ui: &mut Ui, theme: &Theme) {
    let (muted, wave) = (theme.weak_text, theme.shimmer());
    ui.horizontal(|ui| {
        design::loader::wait_arc(ui, design::ICON, wave.1);
        let galley = design::label_galley(ui, "Thinking…", design::TEXT, muted, f32::INFINITY);
        let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
        design::loader::text_sweep(ui, rect.min, &galley, rect, (muted, wave.1), true);
        design::loader::thinking_wave(ui, design::ICON * 0.75, wave, true);
    });
    publish_button(ui.ctx(), "Awaiting reply", ui.min_rect());
}

/// The tool call at `index`, or the run of finished calls it starts folded into one row.
/// Returns the index after what it drew.
fn draw_tools(
    ui: &mut Ui,
    entries: &[ChatEntry],
    (index, entry_id, scroll_id): (usize, usize, egui::Id),
    state: (AcpPhase, bool),
    colors: (Color32, Color32, Color32, Color32),
    target: &mut Option<Target>,
) -> usize {
    let run = tool::run::finished_run(&entries[index..]);
    ui.push_id(("chat-entry", entry_id), |ui| {
        if run > 0 {
            tool::run::show(ui, &entries[index..index + run], scroll_id, colors, target);
        } else if let ChatEntry::Tool(activity) = &entries[index] {
            tool::show(ui, activity, state, scroll_id, colors, target);
        }
    });
    index + run.max(1)
}

/// Where the transcript keeps, for one frame, whether a swarm worker may be stopped alone
/// (the agent says so) and which one a person asked to stop: the rows are drawn without the
/// app, which acts on the request once the frame's drawing is done.
fn stop_allowed_id() -> egui::Id {
    egui::Id::NULL.with("swarm-stop-allowed")
}

fn stop_request_id() -> egui::Id {
    egui::Id::NULL.with("swarm-stop-request")
}

/// Says whether this frame's swarm rows may offer to stop a worker.
pub(super) fn allow_stop(ctx: &egui::Context, allowed: bool) {
    ctx.data_mut(|d| d.insert_temp(stop_allowed_id(), allowed));
}

fn stop_allowed(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(stop_allowed_id()))
        .unwrap_or(false)
}

fn request_stop(ctx: &egui::Context, tool_call: &str, worker: &str) {
    let request = (tool_call.to_owned(), worker.to_owned());
    ctx.data_mut(|d| d.insert_temp(stop_request_id(), request));
}

fn retry_request_id() -> egui::Id {
    egui::Id::NULL.with("chat-retry-request")
}

/// An error banner's Retry was clicked this frame.
fn request_retry(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(retry_request_id(), true));
}

/// Whether an error banner asked to retry the last message this frame, taken once.
pub(super) fn take_retry(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(retry_request_id()))
        .unwrap_or(false)
}

/// The worker a person asked to stop this frame, as `(tool call, worker)`, taken once.
pub(super) fn take_stop(ctx: &egui::Context) -> Option<(String, String)> {
    ctx.data_mut(|d| d.remove_temp::<(String, String)>(stop_request_id()))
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
    theme: &Theme,
    chat: &mut crate::markdown::chat::ChatContent,
) {
    let text = theme.text;
    ui.push_id(("chat-entry", idx), |ui| match entry {
        ChatEntry::User(prompt) => user::show(ui, prompt, text),
        ChatEntry::Agent {
            rev, text, view, ..
        } => {
            view.show_chat(ui, *rev, text, language_of, chat);
        }
        ChatEntry::Image(image) => {
            let size = image.size(ui.available_width());
            if ui.is_rect_visible(egui::Rect::from_min_size(
                ui.cursor().min,
                size.max(vec2(1., 18.)),
            )) {
                image.show(ui, &chat.folder);
            } else {
                ui.allocate_space(size);
            }
        }
        ChatEntry::Thought { .. }
        | ChatEntry::Continuation { .. }
        | ChatEntry::Plan { .. }
        | ChatEntry::Tool(_) => unreachable!("handled by draw_entries"),
        ChatEntry::Note { kind, text: note } => note::show(ui, *kind, note, theme),
    });
}

/// A message the person sent, as the chat draws it: for the CLI side of the panel.
pub(super) fn user_bubble(ui: &mut Ui, prompt: &str, text: Color32) {
    user::show(ui, prompt, text);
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
    let card = design::card(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        permission::description(ui, kind, title);
        ui.add_space(design::UNIT * 2.0);
        permission::choices(ui, request_id, options, choice);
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
    if kind == tiny_core::agent::acp::PromptKind::Permission {
        let rect = card.response.rect.shrink(design::UNIT * 0.5);
        design::tone_rule(ui, rect.left(), rect.y_range(), ui.visuals().warn_fg_color);
    }
}
