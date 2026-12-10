//! Keep one action baseline as an assistant reply streams and settles.
use crate::agent::acp::{ChatEntry, chat_text::ReplyState};
use egui::Ui;
use tiny_ui::{design, icons};

/// `top` is where the reply began: a complete reply's Copy floats at its top right while the
/// pointer is on it or the action has the keyboard focus, taking no room. A partial or
/// retained reply keeps its labelled Copy on show under it: it says the text is cut.
pub(super) fn footer(ui: &mut Ui, id: usize, segments: &[ChatEntry], show_cue: bool, top: f32) {
    let Some(first) = segments.first() else {
        return;
    };
    let partial = match first.reply_state() {
        Some(ReplyState::Complete) => false,
        Some(ReplyState::Partial) => true,
        Some(ReplyState::Streaming) => {
            design::loader::typing_dots(ui, show_cue);
            return;
        }
        None => return,
    };
    let retained = matches!(first, ChatEntry::Continuation { .. });
    let (label, hint) = if retained {
        (
            "Copy retained text",
            "Copy the portion of this reply still in the transcript",
        )
    } else if partial {
        (
            "Copy partial reply",
            "Copy the text received before this reply stopped",
        )
    } else {
        ("Copy", "Copy reply as Markdown")
    };
    ui.push_id(("reply-copy", id), |ui| {
        let feedback = ui.make_persistent_id("copy-confirmation");
        let copied = design::motion::flashing(ui, feedback);
        let copy = if partial || retained {
            // A cut reply keeps its labelled Copy on show: the label says the text is cut.
            let (glyph, label) = if copied {
                (icons::CHECK, "Copied")
            } else {
                (icons::FILES, label)
            };
            let ink = ui.visuals().text_color();
            super::action(ui, &format!("{glyph}  {label}"), ink).on_hover_text(hint)
        } else {
            overlay(ui, top, copied, hint)
        };
        copy.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                if copied { "Copied" } else { hint },
            )
        });
        crate::shell::smoke::publish_button(ui.ctx(), &format!("copy-reply:{id}"), copy.rect);
        if copy.clicked() {
            design::motion::flash(ui, feedback);
            ui.ctx().copy_text(
                segments
                    .iter()
                    .filter_map(ChatEntry::text_segment)
                    .collect(),
            );
        }
    });
}

/// A complete reply's Copy: an icon at the reply's top right, over it, shown while the
/// pointer is on the reply or the icon has the keyboard focus. It takes no room, so the
/// reply's last line is followed by what comes next, not by an empty band.
fn overlay(ui: &mut Ui, top: f32, copied: bool, hint: &str) -> egui::Response {
    let bounds = ui.max_rect();
    let reply = egui::Rect::from_min_max(
        egui::pos2(bounds.left(), top),
        egui::pos2(bounds.right(), ui.cursor().top()),
    );
    let side = design::ICON_BUTTON;
    let place = egui::Rect::from_min_size(
        egui::pos2(bounds.right() - side, top),
        egui::vec2(side, side),
    );
    let focus_key = ui.make_persistent_id("copy-focused");
    let focused = ui.data(|d| d.get_temp::<bool>(focus_key)).unwrap_or(false);
    let shown = copied || focused || ui.rect_contains_pointer(reply.union(place));
    let fade = design::motion::ease(ui, focus_key.with("fade"), shown, design::motion::SNAP);
    let glyph = if copied { icons::CHECK } else { icons::FILES };
    let copy = ui
        .scope(|ui| {
            ui.set_opacity(fade);
            ui.put(place, design::IconButton::new(glyph, hint))
        })
        .inner;
    let has_focus = copy.has_focus();
    ui.data_mut(|d| d.insert_temp(focus_key, has_focus));
    copy
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::agent::acp::AcpSession;
    use crate::shell::smoke::button_rect;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

    #[test]
    fn static_cue_and_copy_share_a_baseline_and_hidden_cue_paints_nothing() {
        let ctx = tiny_ui::typeface::test_context();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let mut session = AcpSession::default();
        let mut slot = session.slot_mut(0).unwrap();
        slot.append_markdown("A short reply.", false);
        let frame = |entries: &[ChatEntry], show_cue, time| {
            let mut next = 0.0;
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(280., 200.))),
                    time: Some(time),
                    ..RawInput::default()
                },
                |ui| {
                    footer(ui, 12, entries, show_cue, 0.0);
                    next = ui.cursor().top();
                },
            );
            let dots: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    if let egui::Shape::Circle(circle) = &shape.shape {
                        Some((circle.center, circle.radius, circle.fill))
                    } else {
                        None
                    }
                })
                .collect();
            output.drop_without_applying_deltas();
            (next, dots)
        };
        let (streaming, dots) = frame(slot.entries, true, 0.0);
        assert_eq!(dots.len(), 3);
        assert_eq!(frame(slot.entries, true, 0.7), (streaming, dots));
        assert_eq!(frame(slot.entries, false, 1.0), (streaming, vec![]));
        slot.finish_turn("cancelled", None);
        assert_eq!(frame(slot.entries, false, 1.2), (streaming, vec![]));
        assert!(button_rect(&ctx, "copy-reply:12").is_some());
    }

    #[test]
    fn footer_waits_for_completion_and_copies_all_original_segments_on_click() {
        let ctx = tiny_ui::typeface::test_context();
        let mut session = AcpSession::default();
        let mut s = session.slot_mut(0).unwrap();
        let text = format!("**report**\r\n{}🦀  \n", "x".repeat(260 * 1024));
        s.append_markdown(&text, false);
        assert!(s.entries.len() > 1);
        let frame = |entries: &[ChatEntry], events: Vec<Event>| {
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300., 200.))),
                    events,
                    ..Default::default()
                },
                |ui| footer(ui, 12, entries, true, 0.0),
            );
            let copied = output
                .platform_output
                .commands
                .iter()
                .find_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                });
            output.drop_without_applying_deltas();
            copied
        };
        frame(s.entries, vec![]);
        assert!(button_rect(&ctx, "copy-reply:12").is_none());
        s.finish_turn("end_turn", None);
        let segments = s.entries.len();
        frame(s.entries, vec![]);
        let rect = button_rect(&ctx, "copy-reply:12").unwrap();
        s.start_user("Next");
        s.append_markdown("incomplete", false);
        frame(&s.entries[..segments], vec![]);
        assert_eq!(button_rect(&ctx, "copy-reply:12"), Some(rect));
        let p = rect.center();
        let click = |pressed| Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(
            &s.entries[..segments],
            vec![Event::PointerMoved(p), click(true)],
        );
        assert_eq!(
            frame(&s.entries[..segments], vec![click(false)]),
            Some(text)
        );
        assert_eq!(
            s.entries.last().unwrap().reply_state(),
            Some(ReplyState::Streaming)
        );
    }

    #[test]
    fn settled_interrupted_text_remains_partial_after_tools_thoughts_and_the_next_turn() {
        let mut session = AcpSession::default();
        let mut s = session.slot_mut(0).unwrap();
        s.start_user("Inspect");
        s.append_markdown("Checking.", false);
        s.push_entry(ChatEntry::note(
            crate::agent::acp::NoteKind::Info,
            "Tool returned",
        ));
        s.append_markdown("Public thought.", true);
        s.append_markdown("Only part", false);
        assert_eq!(
            s.entries
                .iter()
                .filter_map(ChatEntry::reply_state)
                .collect::<Vec<_>>(),
            [ReplyState::Streaming; 2]
        );
        s.finish_turn("cancelled", None);
        s.start_user("Next");
        s.append_markdown("Final.", false);
        s.finish_turn("end_turn", None);
        assert_eq!(
            s.entries
                .iter()
                .filter_map(ChatEntry::reply_state)
                .collect::<Vec<_>>(),
            [
                ReplyState::Partial,
                ReplyState::Partial,
                ReplyState::Complete
            ]
        );
    }
}
