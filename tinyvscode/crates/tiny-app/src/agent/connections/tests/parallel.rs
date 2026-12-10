//! Two real ACP processes deliberately reuse a session ID: routing must use connection identity.
use super::*;
use std::time::{Duration, Instant};

const PEER: &str = r"
import json,sys
def send(**obj): print(json.dumps(dict(jsonrpc='2.0',**obj)),flush=True)
def say(text): send(method='session/update',params=dict(sessionId='same',update=dict(sessionUpdate='agent_message_chunk',content=dict(type='text',text=text))))
turn=None
for line in sys.stdin:
    obj=json.loads(line); method=obj.get('method')
    if method=='initialize': send(id=obj['id'],result=dict(protocolVersion=1,agentCapabilities={}))
    elif method=='session/new': send(id=obj['id'],result=dict(sessionId='same'))
    elif method=='session/prompt':
        turn=obj['id']; text=obj['params']['prompt'][0]['text']; say(text)
        if text=='hold':
            send(id=77,method='session/request_permission',params=dict(sessionId='same',toolCall=dict(toolCallId='call',title='Approve A'),options=[dict(optionId='allow',name='Allow once',kind='allow_once')]))
        else: send(id=turn,result=dict(stopReason='end_turn'))
    elif obj.get('id')==77 and 'result' in obj:
        say('approved A'); send(id=turn,result=dict(stopReason='end_turn'))
    elif method=='session/cancel': send(id=turn,result=dict(stopReason='cancelled'))
";

#[track_caller]
fn pump(app: &mut App, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        app.receive();
        assert!(Instant::now() < deadline, "phase {:?}", app.agent.acp.phase);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn parallel_chats_keep_approvals_drafts_and_output_isolated_even_with_equal_remote_ids() {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/chat-ux");
    std::fs::create_dir_all(&base).unwrap();
    let scratch = tempfile::tempdir_in(base).unwrap();
    let home = scratch.path().join("home");
    let root = scratch.path().join("workspace");
    std::fs::create_dir_all(&root).unwrap();
    let peer = scratch.path().join("peer.py");
    std::fs::write(&peer, PEER).unwrap();
    let mut app = App::for_test(home, root, true);
    app.config.agent.mcp = false;
    app.config.agent.profiles.insert(
        "parallel".into(),
        AgentProfile {
            kind: AgentKind::Acp,
            program: Some("python3".into()),
            args: vec![peer.to_string_lossy().into_owned()],
            auth: AuthKind::External,
            ..Default::default()
        },
    );
    app.config.agent.default_profile = Some("parallel".into());
    app.sync_agent_profile();
    app.connect_chat_in_place();
    pump(&mut app, |a| a.agent.acp.session_id.is_some());
    app.send_acp_prompt("hold");
    pump(&mut app, |a| !a.agent.acp.pending.is_empty());
    let first = app.agent.acp.connection_id;
    app.agent.acp.draft = "A draft".into();
    app.agent.acp.browser.open = Some(false);
    app.start_new_acp_session();
    pump(&mut app, |a| a.agent.acp.session_id.is_some());
    assert!(
        !app.sessions_open(800.0),
        "new chats retain the history layout"
    );
    let second = app.agent.acp.connection_id;
    assert_ne!(first, second);
    assert!(app.agent.acp.pending.is_empty());
    app.send_acp_prompt("B response");
    pump(&mut app, |a| a.agent.acp.phase == AcpPhase::Idle);
    assert!(
        app.agent
            .acp
            .entries
            .iter()
            .any(|e| matches!(e, ChatEntry::Agent {text,..} if text=="B response"))
    );
    app.send_acp_prompt("hold");
    pump(&mut app, |a| !a.agent.acp.pending.is_empty());
    app.agent.acp.browser.open = Some(true);
    app.restore_parallel_chat(first);
    assert!(
        app.sessions_open(800.0),
        "switching retains the visible history"
    );
    assert_eq!(app.agent.acp.draft, "A draft");
    assert_eq!(app.agent.acp.pending.len(), 1);
    assert_eq!(app.agent.acp.phase, AcpPhase::Busy);
    let approval = app.agent.acp.pending[0].request_id;
    app.answer_active_acp_permission(approval, "allow");
    app.restore_parallel_chat(second);
    pump(&mut app, |a| {
        a.agent
            .connections
            .parked_chats
            .values()
            .any(|chat| chat.connection_id == first && chat.phase == AcpPhase::Idle)
    });
    assert_eq!(app.agent.acp.phase, AcpPhase::Busy);
    assert_eq!(app.agent.acp.pending.len(), 1);
    assert!(
        app.agent
            .acp
            .entries
            .iter()
            .all(|e| !matches!(e, ChatEntry::Agent {text,..} if text.contains("approved A")))
    );
    app.cancel_active_acp();
    pump(&mut app, |a| a.agent.acp.phase == AcpPhase::Idle);
    app.restore_parallel_chat(first);
    assert!(
        app.agent
            .acp
            .entries
            .iter()
            .any(|e| matches!(e, ChatEntry::Agent {text,..} if text.contains("approved A")))
    );
    assert!(app.agent.acp.pending.is_empty());
}

#[test]
fn disconnected_session_actions_preserve_the_unsent_draft() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.agent.acp.draft = "Unsent message".into();
    app.start_new_acp_session();
    assert_eq!(app.agent.acp.draft, "Unsent message");
    app.switch_acp_session("saved");
    assert_eq!(app.agent.acp.draft, "Unsent message");
    assert_eq!(app.agent.acp.phase, AcpPhase::Idle);
}

#[test]
fn reopening_the_workspace_resumes_the_selected_chat_after_parked_chats_settle() {
    let (_home, _repo, mut app) = fixture();
    app.agent.acp.connection_id = app.agent.connections.next_generation();
    let first = app.agent.acp.connection_id;
    let other = app.agent.connections.next_generation();
    let key = app.agent_session_key();
    let store = app.store.clone().unwrap();
    app.on_acp_event(AcpEvent::SessionReady {
        session_id: "selected".into(),
    });
    let mut parked = AcpSession::default();
    parked.connection_id = other;
    parked.phase = AcpPhase::LoadingSaved;
    parked.session_id = Some("background".into());
    app.agent
        .connections
        .parked_chats
        .insert((key.clone(), other), parked);
    app.route_acp_event(
        other,
        AcpEvent::SessionReady {
            session_id: "background".into(),
        },
    );
    assert_eq!(store.choice(&key).unwrap().as_deref(), Some("selected"));
    app.restore_parallel_chat(other);
    assert_eq!(store.choice(&key).unwrap().as_deref(), Some("background"));
    app.switch_acp_session("selected");
    assert_eq!(app.agent.acp.connection_id, first);
    assert_eq!(store.choice(&key).unwrap().as_deref(), Some("selected"));
}
