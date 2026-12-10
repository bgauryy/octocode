use tiny_core::agent::acp::{AcpCapabilities, AcpEvent, PermissionOption, ToolUpdate};
use tiny_core::agent::event::Outcome;

pub(super) fn sample_acp_events() -> Vec<AcpEvent> {
    let s = "sess-42".to_owned();
    let cap = AcpCapabilities {
        agent_name: "cursor-agent".into(),
        agent_version: Some("1.0".into()),
        can_load_session: true,
        can_list_sessions: true,
        ..Default::default()
    };
    let tool = |title: &str, outcome, locations, has_diff| AcpEvent::ToolCall {
        session_id: s.clone(),
        update: ToolUpdate {
            metadata: tiny_core::agent::acp::ToolMetadata::default(),
            id: "tc-1".into(),
            title: title.into(),
            outcome,
            locations,
            has_diff,
            request: None,
            output: None,
            diffs: Vec::new(),
            workers: None,
        },
    };
    let opt = PermissionOption {
        option_id: "allow".into(),
        name: "Allow once".into(),
        kind: "allow_once".into(),
    };
    let mut evs = vec![
        AcpEvent::Initialized(cap),
        AcpEvent::SessionReady {
            session_id: s.clone(),
        },
    ];
    for t in ["Checking ", "file."] {
        evs.push(AcpEvent::ThoughtChunk {
            session_id: s.clone(),
            text: t.into(),
        });
    }
    for t in ["Updated ", "`src_a.rs`."] {
        evs.push(AcpEvent::AgentChunk {
            session_id: s.clone(),
            text: t.into(),
        });
    }
    let locations = vec![("src_a.rs".into(), Some(1))];
    evs.extend([
        tool("Edit file", Outcome::Running, locations, true),
        tool("", Outcome::Ok("done".into()), vec![], false),
        AcpEvent::PermissionRequest {
            request_id: 9,
            session_id: s.clone(),
            kind: tiny_core::agent::acp::PromptKind::Permission,
            title: "Allow write?".into(),
            options: vec![opt],
        },
        AcpEvent::TurnFinished {
            session_id: s,
            stop_reason: "end_turn".into(),
            usage: None,
        },
    ]);
    evs
}

#[test]
fn cancelled_tools_keep_an_unknown_outcome_and_the_next_turn_can_reuse_an_id() {
    use crate::agent::ChatEntry;
    use crate::app::App;
    let (home, ws) = (super::tmp_dir(), super::tmp_dir());
    let mut app = App::for_test(home.path().into(), ws.path().into(), true);
    let id = "session";
    let tool = |outcome| AcpEvent::ToolCall {
        session_id: id.into(),
        update: ToolUpdate {
            metadata: tiny_core::agent::acp::ToolMetadata::default(),
            id: "same".into(),
            title: "Read".into(),
            outcome,
            locations: vec![],
            has_diff: false,
            request: Some("scope".into()),
            output: Some("displayable result".into()),
            diffs: Vec::new(),
            workers: None,
        },
    };
    app.on_acp_event(AcpEvent::SessionReady {
        session_id: id.into(),
    });
    app.on_acp_event(tool(Outcome::Running));
    app.on_acp_event(AcpEvent::TurnFinished {
        session_id: id.into(),
        stop_reason: "cancelled".into(),
        usage: None,
    });
    assert!(
        app.agent
            .activity
            .iter()
            .any(|row| row.outcome == Outcome::Unconfirmed)
    );
    app.on_acp_event(AcpEvent::UserChunk {
        session_id: id.into(),
        text: "Next".into(),
    });
    app.on_acp_event(tool(Outcome::Ok(String::new())));
    let cards: Vec<_> = app
        .agent
        .acp
        .entries
        .iter()
        .filter_map(|e| match e {
            ChatEntry::Tool(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].outcome, Outcome::Unconfirmed);
    assert!(matches!(cards[1].outcome, Outcome::Ok(_)));
    assert_eq!(cards[1].output.as_deref(), Some("displayable result"));
}

#[test]
fn failed_history_load_keeps_the_draft_and_never_resubmits_to_another_chat() {
    use super::{App, tmp_dir};
    use crate::agent::acp::{AcpPhase, ChatEntry};
    let (home, ws) = (tmp_dir(), tmp_dir());
    let mut app = App::for_test(home.path().into(), ws.path().into(), true);
    let acp = &mut app.agent.acp;
    acp.phase = AcpPhase::LoadingSaved;
    acp.session_id = Some("original".to_owned());
    let waiting = crate::agent::acp::queue::Queued::text("Only continue the original task");
    assert!(acp.queue.push(waiting).is_ok());
    acp.draft = "Keep this edit".to_owned();
    acp.entries.push(ChatEntry::User("partial replay".into()));
    app.on_acp_event(AcpEvent::Error("corrupt history".into()));
    let acp = &app.agent.acp;
    assert!(acp.session_id.is_none() && acp.queue.is_empty());
    assert!(
        acp.draft.contains("Only continue the original task")
            && acp.draft.contains("Keep this edit")
    );
    assert!(
        matches!(acp.entries.as_slice(),[ChatEntry::Note { text: note, .. }] if note.contains("corrupt history"))
    );
    assert_eq!(acp.drafts.get("original"), Some(&acp.draft));
}

#[test]
fn a_failed_background_history_refresh_leaves_the_current_turn_running() {
    use super::{App, tmp_dir};
    use crate::agent::acp::AcpPhase;
    let (home, ws) = (tmp_dir(), tmp_dir());
    let mut app = App::for_test(home.path().into(), ws.path().into(), true);
    app.agent.acp.phase = AcpPhase::Busy;
    app.on_acp_event(AcpEvent::SessionListError("unavailable".into()));
    assert_eq!(app.agent.acp.phase, AcpPhase::Busy);
    assert!(app.agent.acp.entries.is_empty());
}

#[test]
fn reopening_history_settles_unfinished_tools_in_every_replayed_turn() {
    use crate::agent::{AcpPhase, ChatEntry};
    use crate::app::App;

    let (home, ws) = (super::tmp_dir(), super::tmp_dir());
    let mut app = App::for_test(home.path().into(), ws.path().into(), true);
    let session_id = "loaded-history";
    app.agent.acp.session_id = Some(session_id.into());
    app.agent.acp.phase = AcpPhase::LoadingSaved;
    let prompt = |text: &str| AcpEvent::UserChunk {
        session_id: session_id.into(),
        text: text.into(),
    };
    let tool = |id: &str, outcome| AcpEvent::ToolCall {
        session_id: session_id.into(),
        update: ToolUpdate {
            metadata: tiny_core::agent::acp::ToolMetadata::default(),
            id: id.into(),
            title: id.into(),
            outcome,
            locations: Vec::new(),
            has_diff: false,
            request: None,
            output: None,
            diffs: Vec::new(),
            workers: None,
        },
    };
    for event in [
        prompt("First"),
        tool("Earlier unfinished tool", Outcome::Running),
        tool("Completed tool", Outcome::Running),
        tool("Completed tool", Outcome::Ok("done".into())),
        prompt("Second"),
        tool("Latest unfinished tool", Outcome::Running),
        AcpEvent::SessionReady {
            session_id: session_id.into(),
        },
    ] {
        app.on_acp_event(event);
    }
    assert_eq!(app.agent.acp.phase, AcpPhase::Idle);
    let outcomes: Vec<_> = app
        .agent
        .acp
        .entries
        .iter()
        .filter_map(|entry| match entry {
            ChatEntry::Tool(update) => Some(&update.outcome),
            _ => None,
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            &Outcome::Unconfirmed,
            &Outcome::Ok("done".into()),
            &Outcome::Unconfirmed
        ]
    );
    assert!(
        app.agent
            .activity
            .iter()
            .all(|row| row.outcome != Outcome::Running)
    );
}

#[test]
fn late_tool_detail_preserves_the_chat_card_and_activity_status() {
    use crate::agent::ChatEntry;
    use crate::app::App;

    let (home, ws) = (super::tmp_dir(), super::tmp_dir());
    let mut app = App::for_test(home.path().into(), ws.path().into(), true);
    let sid = "late-details";
    app.on_acp_event(AcpEvent::SessionReady {
        session_id: sid.into(),
    });
    for (id, terminal) in [
        ("read", Outcome::Ok("done".into())),
        ("check", Outcome::Error("failed safely".into())),
    ] {
        let update = |title: &str, outcome, output: Option<&str>| AcpEvent::ToolCall {
            session_id: sid.into(),
            update: ToolUpdate {
                metadata: tiny_core::agent::acp::ToolMetadata::default(),
                id: id.into(),
                title: title.into(),
                outcome,
                locations: Vec::new(),
                has_diff: false,
                request: None,
                output: output.map(Into::into),
                diffs: Vec::new(),
                workers: None,
            },
        };
        app.on_acp_event(update(id, terminal.clone(), None));
        app.on_acp_event(update("", Outcome::Running, Some("Late output")));
        assert!(matches!(
            app.agent.acp.entries.last(),
            Some(ChatEntry::Tool(card))
                if card.title == id && card.outcome == terminal
                    && card.output.as_deref() == Some("Late output")
        ));
        assert!(
            app.agent
                .activity
                .iter()
                .any(|row| row.tool == id && row.outcome == terminal)
        );
    }
    assert_eq!(app.agent.acp.entries.len(), 2);
    assert_eq!(app.agent.activity.len(), 2);
}
