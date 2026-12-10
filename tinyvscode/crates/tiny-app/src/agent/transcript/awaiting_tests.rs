use super::*;
use crate::markdown::view::MdView;

fn drawn(entries: &mut [ChatEntry], phase: AcpPhase) -> bool {
    let ctx = tiny_ui::typeface::test_context();
    let theme = Theme::dark();
    let mut links = crate::markdown::chat::ChatContent {
        folder: crate::markdown::chat::Folder::Workspace(Arc::default()),
        clicked: None,
    };
    let turn = TurnDisplay {
        omitted: 0,
        scroll_id: egui::Id::NULL.with("awaiting"),
        can_animate_thought: phase == AcpPhase::Busy,
        phase,
    };
    let output = ctx.run_ui(egui::RawInput::default(), |ui| {
        draw_entries(ui, entries, turn, &|_| None, &theme, &mut links, &mut None);
    });
    let texts: Vec<String> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();
    texts.iter().any(|text| text == "Thinking…")
}

/// A sent message with nothing back yet shows a live line under it; once the agent answers,
/// or when the turn is not running, the line is gone.
#[test]
fn a_sent_message_shows_a_live_line_until_the_first_reply() {
    let user = || ChatEntry::User("Explain main.rs".into());
    assert!(drawn(&mut [user()], AcpPhase::Busy));
    assert!(!drawn(&mut [user()], AcpPhase::Idle));
    let reply = ChatEntry::Agent {
        state: ReplyState::Streaming,
        rev: 1,
        text: "It parses".into(),
        view: MdView::default(),
    };
    assert!(!drawn(&mut [user(), reply], AcpPhase::Busy));
}
