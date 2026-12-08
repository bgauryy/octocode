use tiny_agent::acp::{AcpCapabilities, AcpEvent, PermissionOption, ToolUpdate};
use tiny_agent::event::Outcome;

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
            id: "tc-1".into(),
            title: title.into(),
            outcome,
            locations,
            has_diff,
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
            title: "Allow write?".into(),
            options: vec![opt],
        },
        AcpEvent::TurnFinished {
            session_id: s,
            stop_reason: "end_turn".into(),
        },
    ]);
    evs
}
