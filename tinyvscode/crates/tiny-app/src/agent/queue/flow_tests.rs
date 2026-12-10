//! A real ACP child: messages sent during a turn wait, a stop holds them, resume and
//! **Send now** deliver them.
use crate::agent::acp::{AcpPhase, ChatEntry};
use crate::agent::composer::queue_rows::QueueAction;
use crate::app::App;
use tiny_core::config::{AgentKind, AgentProfile, AuthKind};

/// Answers `got:<prompt>`; a prompt starting with `hold` runs until it is cancelled.
const AGENT: &str = r#"
import sys,json
def send(obj):
    print(json.dumps(dict(jsonrpc="2.0",**obj)),flush=True)
def say(text):
    send(dict(method="session/update",params=dict(sessionId="q",update=dict(sessionUpdate="agent_message_chunk",content=dict(type="text",text=text)))))
turn=None
for line in sys.stdin:
    obj=json.loads(line)
    method=obj.get("method")
    if method=="initialize":
        send(dict(id=obj["id"],result=dict(protocolVersion=1,agentCapabilities={})))
    elif method=="session/new":
        send(dict(id=obj["id"],result=dict(sessionId="q")))
    elif method=="session/prompt":
        turn=obj["id"]
        text=obj["params"]["prompt"][0]["text"]
        say("got:"+text)
        if not text.startswith("hold"):
            send(dict(id=turn,result=dict(stopReason="end_turn")))
    elif method=="session/cancel":
        send(dict(id=turn,result=dict(stopReason="cancelled")))
"#;

pub(super) fn pump(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    // A deadlock bound, not a speed target: a passing wait returns as soon as it holds.
    let deadline = std::time::Instant::now() + std::time::Duration::from_mins(1);
    while !done(app) {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out: {what} · {:?} · queued {:?} · held {} · {:?}",
            app.agent.acp.phase,
            app.agent.acp.queue.iter().collect::<Vec<_>>(),
            app.agent.acp.queue.is_held(),
            app.agent
                .acp
                .entries
                .iter()
                .filter_map(|e| match e {
                    ChatEntry::Note { text, .. } | ChatEntry::Agent { text, .. } => Some(text),
                    _ => None,
                })
                .collect::<Vec<_>>()
        );
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

pub(super) fn answers(app: &App) -> Vec<String> {
    app.agent
        .acp
        .entries
        .iter()
        .filter_map(|entry| match entry {
            ChatEntry::Agent { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

pub(super) fn idle(app: &App) -> bool {
    app.agent.acp.phase == AcpPhase::Idle
}

/// A trusted chat whose profile runs `source` as a Python ACP agent. The agent gets its home
/// folder as `argv[1]`, where a test can drop files the agent waits for.
pub(super) fn chat_with(source: &str) -> (tempfile::TempDir, tempfile::TempDir, App) {
    let (home, root) = (
        crate::agent::tests::tmp_dir(),
        crate::agent::tests::tmp_dir(),
    );
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let script = home.path().join("agent.py");
    std::fs::write(&script, source).unwrap();
    app.config.agent.mcp = false;
    app.config.agent.profiles.insert(
        "q".into(),
        AgentProfile {
            kind: AgentKind::Acp,
            program: Some("python3".into()),
            args: vec![
                script.to_string_lossy().into_owned(),
                home.path().to_string_lossy().into_owned(),
            ],
            auth: AuthKind::External,
            ..AgentProfile::default()
        },
    );
    app.config.agent.default_profile = Some("q".into());
    app.sync_agent_profile();
    (home, root, app)
}

#[test]
fn messages_wait_for_the_turn_a_stop_holds_them_and_resume_or_send_now_delivers() {
    let (_home, _root, mut app) = chat_with(AGENT);

    app.send_acp_prompt("hold first");
    pump(&mut app, "first turn", |app| {
        app.agent.acp.phase == AcpPhase::Busy
    });
    app.send_acp_prompt("a");
    app.send_acp_prompt("b");
    assert_eq!(app.agent.acp.queue.len(), 2);
    app.cancel_active_acp();
    pump(&mut app, "stop", idle);
    assert!(app.agent.acp.queue.is_held() && app.agent.acp.queue.len() == 2);
    assert_eq!(answers(&app), ["got:hold first"]);

    app.apply_queue_action(0, QueueAction::Resume);
    pump(&mut app, "coalesced batch", |app| {
        idle(app) && answers(app).len() == 2
    });
    assert_eq!(answers(&app)[1], "got:a\n\nb");
    assert!(app.agent.acp.queue.is_empty());

    app.send_acp_prompt("hold second");
    pump(&mut app, "second turn", |app| {
        app.agent.acp.phase == AcpPhase::Busy
    });
    app.send_acp_prompt("c");
    app.apply_queue_action(0, QueueAction::SendNow(0));
    pump(&mut app, "send now", |app| {
        idle(app) && answers(app).last().is_some_and(|a| a == "got:c")
    });
    assert!(app.agent.acp.queue.is_empty());
}

#[test]
fn compaction_locks_the_chat_and_returns_to_the_turn_or_to_idle() {
    let (home, root) = (
        crate::agent::tests::tmp_dir(),
        crate::agent::tests::tmp_dir(),
    );
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    for (before, after) in [
        (AcpPhase::Busy, AcpPhase::Busy),
        (AcpPhase::Idle, AcpPhase::Idle),
    ] {
        app.agent.acp.phase = before;
        let mut s = app.agent.acp.slot_mut(0).unwrap();
        s.compaction(true);
        assert_eq!(*s.phase, AcpPhase::Compacting);
        s.compaction(true);
        s.compaction(false);
        assert_eq!(*s.phase, after, "compaction from {before:?}");
    }
    let mut s = app.agent.acp.slot_mut(0).unwrap();
    *s.phase = AcpPhase::Busy;
    s.compaction(true);
    s.compact_between_turns();
    s.compaction(false);
    assert_eq!(
        *s.phase,
        AcpPhase::Idle,
        "a manual compaction never resumes a turn"
    );
    *s.phase = AcpPhase::Cancelling;
    s.compaction(true);
    assert_eq!(*s.phase, AcpPhase::Cancelling);
}

#[test]
fn at_references_to_workspace_files_reach_the_agent_and_others_stay_text() {
    let (_home, root, mut app) = chat_with(AGENT);
    std::fs::write(root.path().join("notes.md"), "plan").unwrap();
    std::fs::create_dir_all(root.path().join("src")).unwrap();
    std::fs::write(root.path().join("src").join("main.rs"), "fn main() {}").unwrap();
    app.send_acp_prompt("read @notes.md and @src/main.rs, not @missing.md or @../outside");
    pump(&mut app, "reply", |app| {
        idle(app) && !answers(app).is_empty()
    });
    let reply = &answers(&app)[0];
    assert!(
        reply.ends_with("Referenced workspace files:\n- notes.md\n- src/main.rs"),
        "{reply}"
    );
}
