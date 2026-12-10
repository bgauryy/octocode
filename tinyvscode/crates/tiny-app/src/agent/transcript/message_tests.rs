use super::*;
use egui::{Pos2, RawInput, Rect, Shape};
use tiny_core::agent::{acp::ToolUpdate, event::Outcome};

#[test]
fn prompt_bubbles_fit_content_and_wrap_at_both_chat_widths() {
    let ctx = tiny_ui::typeface::test_context();
    let draw = |width, prompt| {
        let output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 350.))),
                ..RawInput::default()
            },
            |ui| user::show(ui, prompt, Color32::WHITE),
        );
        let bubble = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Rect(rect) if rect.corner_radius.nw >= 12 => Some(rect.clone()),
                _ => None,
            })
            .unwrap();
        output.drop_without_applying_deltas();
        bubble
    };
    let long_prompt =
        "Please compare the two settings and explain which cases use each one. ".repeat(5);
    for width in [280., 720.] {
        let short = draw(width, "Yes, please.");
        let long = draw(width, &long_prompt);
        assert!(short.stroke.is_empty());
        assert!(long.stroke.is_empty());
        assert!(short.rect.width() < width * 0.5, "{short:?}");
        assert!(long.rect.width() > width * 0.62, "{long:?}");
        assert!(long.rect.width() < width * 0.96, "{long:?}");
        assert!((short.rect.right() - long.rect.right()).abs() < 1.);
        assert!(long.rect.height() > short.rect.height());
    }
}

#[test]
fn reply_cue_is_quiet_for_permission_tool_and_stop_states() {
    let mut session = crate::agent::acp::AcpSession::default();
    let mut slot = session.slot_mut(0).unwrap();
    slot.start_user("Check example");
    slot.append_markdown("Checking now.", false);
    let busy = TurnDisplay {
        omitted: 0,
        scroll_id: egui::Id::NULL,
        can_animate_thought: true,
        phase: AcpPhase::Busy,
    };
    assert!(streaming_reply_is_current(slot.entries, busy));
    for blocked in [
        TurnDisplay {
            can_animate_thought: false,
            ..busy
        },
        TurnDisplay {
            phase: AcpPhase::Cancelling,
            ..busy
        },
        TurnDisplay {
            phase: AcpPhase::Idle,
            ..busy
        },
    ] {
        assert!(!streaming_reply_is_current(slot.entries, blocked));
    }
    let tool_index = slot.entries.len();
    slot.push_entry(ChatEntry::Tool(ToolUpdate {
        metadata: tiny_core::agent::acp::ToolMetadata::default(),
        id: "read".into(),
        title: "Read example".into(),
        outcome: Outcome::Running,
        locations: vec![],
        has_diff: false,
        request: None,
        output: None,
        diffs: Vec::new(),
        workers: None,
    }));
    assert!(!streaming_reply_is_current(slot.entries, busy));
    slot.append_markdown("I have a result.", false);
    assert!(!streaming_reply_is_current(slot.entries, busy));
    let ChatEntry::Tool(tool) = &mut slot.entries[tool_index] else {
        unreachable!()
    };
    tool.outcome = Outcome::Ok(String::new());
    assert!(streaming_reply_is_current(slot.entries, busy));
    slot.finish_turn("end_turn", None);
    assert!(!streaming_reply_is_current(slot.entries, busy));
}
