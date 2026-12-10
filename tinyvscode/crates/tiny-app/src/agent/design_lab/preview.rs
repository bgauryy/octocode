use egui::{Rect, RichText, Ui, UiBuilder};
use tiny_ui::{design, icons, theme::Theme};

use super::super::{AcpPhase, ChatEntry, composer, empty_chat, transcript};
use super::{Specimen, publish, tab};
use crate::editor::highlight::Registry;
use crate::markdown::{chat, view::fence_path};

mod side;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::agent::design_lab) enum Side {
    None,
    Activity,
    History,
    Review,
    Terminal,
}

pub(super) fn show(ui: &mut Ui, model: &mut Specimen, theme: &Theme, languages: &Registry) {
    design::card(ui).fill(theme.panel).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        header(ui, model);
        ui.separator();
        let wide = ui.available_width() >= 580.0;
        if model.side == Side::None {
            conversation(ui, model, theme, languages);
        } else if wide {
            let bounds = ui.available_rect_before_wrap();
            let mut workspace = bounds;
            workspace.max.x -= 228.0;
            let mut side = bounds;
            side.min.x = workspace.max.x + 2.0 * design::UNIT;
            let mut chat = ui.new_child(UiBuilder::new().id_salt("chat").max_rect(workspace));
            chat.shrink_clip_rect(workspace);
            conversation(&mut chat, model, theme, languages);
            let mut side_ui = ui.new_child(UiBuilder::new().id_salt("side").max_rect(side));
            side_ui.shrink_clip_rect(side);
            side::show(&mut side_ui, model, theme);
        } else {
            side::show(ui, model, theme);
        }
    });
}

fn header(ui: &mut Ui, model: &mut Specimen) {
    let mut bar = design::toolbar::tab_row(ui, |ui| {
        let history = ui.add(design::IconButton::toggle(
            icons::MORE,
            "Toggle chat history",
            model.side == Side::History,
        ));
        if publish(ui, "Toggle chat history", history).clicked() {
            model.side = if model.side == Side::History {
                Side::None
            } else {
                Side::History
            };
        }
    });
    design::toolbar::tabs(&mut bar, "design-preview-chat-tabs", |ui| {
        let activity = model.side == Side::Activity;
        let chat = design::counted_tab(ui, "Chat", 0, model.side == Side::None, "Chat transcript");
        if publish(ui, "Preview chat", chat).clicked() {
            model.side = Side::None;
        }
        let count = model
            .chat
            .entries
            .iter()
            .filter(|entry| matches!(entry, ChatEntry::Tool(_)))
            .count();
        let tools = design::counted_tab(ui, "Activity", count, activity, "Tool activity");
        if publish(ui, "Preview activity", tools).clicked() {
            model.side = Side::Activity;
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Workspace agent")
                .size(design::SMALL)
                .strong(),
        );
        ui.weak("·");
        ui.label(RichText::new("Claude Sonnet").size(design::SMALL));
    });
}

fn conversation(ui: &mut Ui, model: &mut Specimen, theme: &Theme, languages: &Registry) {
    let id = ui.make_persistent_id("lab-conversation");
    let bounds = ui.available_rect_before_wrap();
    let queue_height = composer::queue_rows::height(&model.chat.queue);
    let footer_height = composer::height(ui, !model.chat.draft.is_empty(), id) + queue_height;
    let footer_top = (bounds.bottom() - footer_height).max(bounds.top());
    let reader_end = (footer_top - 2.0 * design::UNIT).max(bounds.top());
    let reader_bounds = Rect::from_min_max(bounds.min, egui::pos2(bounds.right(), reader_end));
    let mut reader = ui.new_child(
        UiBuilder::new()
            .id_salt("transcript")
            .max_rect(reader_bounds),
    );
    reader.shrink_clip_rect(reader_bounds);
    let follow_tail = !model.chat.entries.is_empty();
    transcript::scroll::show(&mut reader, id, follow_tail, |ui| {
        draw_conversation(ui, id, model, theme, languages);
    });

    let rect = Rect::from_min_max(egui::pos2(bounds.left(), footer_top), bounds.max);
    let mut footer = ui.new_child(UiBuilder::new().id_salt("composer").max_rect(rect));
    footer.shrink_clip_rect(rect);
    let (send, stop, queued) = composer::design_lab::show(
        &mut footer,
        theme,
        id,
        &mut model.chat,
        &mut model.focus_draft,
    );
    if stop {
        model.stop();
    }
    if send {
        model.send();
    }
    if queued {
        model.send_queued();
    }
    if transcript::take_retry(ui.ctx()) {
        model.chat.draft = "Please retry the status command change.".into();
        model.focus_draft = true;
    }
    ui.advance_cursor_after_rect(bounds);
}

fn draw_conversation(
    ui: &mut Ui,
    id: egui::Id,
    model: &mut Specimen,
    theme: &Theme,
    languages: &Registry,
) {
    if model.chat.entries.is_empty()
        && let Some(prompt) = empty_chat::show(ui, Some("src/status.rs"))
    {
        model.chat.draft = prompt;
        model.focus_draft = true;
    }
    let mut links = chat::ChatContent {
        folder: chat::Folder::Workspace(std::sync::Arc::default()),
        clicked: None,
    };
    let mut target = None;
    let has_approval = !model.chat.pending.is_empty();
    transcript::draw_entries(
        ui,
        &mut model.chat.entries,
        transcript::TurnDisplay {
            omitted: 0,
            scroll_id: id,
            phase: model.chat.phase,
            can_animate_thought: model.chat.phase == AcpPhase::Busy && !has_approval,
        },
        &|tag| languages.shared(&fence_path(tag)),
        theme,
        &mut links,
        &mut target,
    );
    if target.is_some_and(|(_, _, prefer_diff)| prefer_diff) {
        model.side = Side::Review;
    }
    if has_approval {
        approval(ui, model);
    }
}

fn approval(ui: &mut Ui, model: &mut Specimen) {
    let Some(request) = model.chat.pending.first_mut() else {
        return;
    };
    ui.add_space(2.0 * design::UNIT);
    let mut choice = None;
    transcript::draw_permission_card(
        ui,
        request.request_id,
        request.kind,
        &request.title,
        &request.options,
        &mut request.custom_draft,
        &mut choice,
    );
    if let Some(choice) = choice {
        model.answer(choice);
    }
}
