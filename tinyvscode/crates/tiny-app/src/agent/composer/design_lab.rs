//! The real composer field, picker, queue and controls with local fixture input.

use egui::{Id, Ui};
use tiny_ui::{design, theme::Theme};

use super::queue_rows::QueueAction;
use super::{AcpPhase, actions, draft_input, field_frame, picker, queue_rows};
use crate::agent::{AcpSession, acp::queue, activity_label};

pub(in crate::agent) fn show(
    ui: &mut Ui,
    theme: &Theme,
    chat_id: Id,
    chat: &mut AcpSession,
    focus: &mut bool,
) -> (bool, bool, bool) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let phase = chat.phase;
    let queue_action = queue_rows::show(ui, theme, &chat.queue, phase);
    match queue_action {
        Some(QueueAction::Remove(index)) => {
            chat.queue.remove(index);
        }
        Some(QueueAction::Edit(index)) => {
            chat.queue.edit(index, &mut chat.draft);
            *focus = true;
        }
        Some(QueueAction::SendNow(index)) => chat.queue.send_now(index),
        _ => {}
    }
    let thought = ui.data(|data| {
        data.get_temp::<u64>(chat_id.with("visible-thinking"))
            == Some(ui.ctx().cumulative_frame_nr())
    });
    let awaiting = chat.pending.first().map(|request| request.kind);
    let activity = activity_label::current(phase, awaiting, &chat.entries, thought);
    let input_id = chat_id.with("draft");
    let focus = std::mem::take(focus);
    let focused = focus || ui.memory(|memory| memory.has_focus(input_id));
    let picker_id = input_id.with("fixture-picker");
    let showing_picker = focused && picker_keys(ui, picker_id, input_id, &mut chat.draft);
    let enter =
        ui.input_mut(|input| focused && !showing_picker && input.consume_shortcut(&super::SEND));
    field_frame(ui, theme, focused, chat_id)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = design::UNIT;
            let input = draft_input(ui, &mut chat.draft, input_id, focus, chat_id);
            let mut clicks = actions::row(
                ui,
                theme,
                |ui| {
                    if let Some(activity) = &activity {
                        activity.show(ui, theme.weak_text, theme.text);
                    }
                },
                &actions::Row {
                    phase,
                    draft: if chat.queue.len() >= queue::MAX_QUEUED {
                        actions::Draft::QueueFull
                    } else if chat.draft.trim().is_empty() {
                        actions::Draft::Blocked
                    } else {
                        actions::Draft::Sendable
                    },
                    allow_file: true,
                    compact_context: None,
                    starters: phase == AcpPhase::Idle && chat.draft.is_empty(),
                    meter: Some(crate::agent::acp::turn::ContextMeter {
                        used: 18_420,
                        size: 64_000,
                    }),
                },
            );
            if let Some(start) = clicks.start {
                start.clone_into(&mut chat.draft);
                input.request_focus();
            } else if clicks.context.as_ref().is_some_and(egui::Response::clicked) {
                "@".clone_into(&mut chat.draft);
                input.request_focus();
            }
            let look = picker::Look::of(theme);
            let in_picker = show_picker(ui, &input, &look, picker_id, &mut chat.draft);
            clicks.send |= enter
                && !in_picker
                && !chat.draft.trim().is_empty()
                && chat.queue.len() < queue::MAX_QUEUED;
            let send_queued = matches!(
                queue_action,
                Some(QueueAction::SendNow(_) | QueueAction::Resume)
            );
            (clicks.send, clicks.stop, send_queued)
        })
        .inner
}

fn options(draft: &str) -> Option<Vec<picker::Row>> {
    let (prefix, query) = draft.split_at_checked(1)?;
    if query.contains(char::is_whitespace) {
        return None;
    }
    let rows = match prefix {
        "/" => [
            ("/compact", "Summarize earlier context"),
            ("/delegate", "Ask an advisor about the current task"),
            ("/fork", "Continue in a new conversation"),
        ],
        "@" => [
            ("@src/status.rs", "Status command"),
            ("@tests/status.rs", "Status output tests"),
            ("@README.md", "Command reference"),
        ],
        _ => return None,
    };
    let query = query.to_ascii_lowercase();
    Some(
        rows.into_iter()
            .filter(|(title, _)| title[1..].contains(&query))
            .map(|(title, detail)| picker::Row::plain(title, detail))
            .collect(),
    )
}

fn put_choice(ctx: &egui::Context, input: Id, draft: &mut String, row: &picker::Row) {
    draft.clear();
    draft.push_str(&row.title);
    draft.push(' ');
    super::skill_picker::restore_focus(ctx, input, draft);
}

fn picker_keys(ui: &Ui, id: Id, input: Id, draft: &mut String) -> bool {
    let Some(rows) = options(draft) else {
        return false;
    };
    if picker::dismissed(ui.ctx(), id, draft) {
        return false;
    }
    if let Some(picked) = picker::keys(ui.ctx(), id, draft, rows.len(), true) {
        put_choice(ui.ctx(), input, draft, &rows[picked]);
    }
    true
}

fn show_picker(
    ui: &Ui,
    input: &egui::Response,
    look: &picker::Look,
    id: Id,
    draft: &mut String,
) -> bool {
    let Some(rows) = options(draft) else {
        picker::closed(ui, id);
        return false;
    };
    let list = picker::List {
        id,
        query: draft,
        rows: Some(&rows),
        empty: "No matches",
    };
    if let Some(picked) = picker::show(ui, input, look, &list) {
        put_choice(ui.ctx(), input.id, draft, &rows[picked]);
    }
    !picker::dismissed(ui.ctx(), id, draft)
}
