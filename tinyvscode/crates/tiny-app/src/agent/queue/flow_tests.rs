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

fn pump(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while !done(app) {
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn answers(app: &App) -> Vec<String> {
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

fn idle(app: &App) -> bool {
    app.agent.acp.phase == AcpPhase::Idle
}

#[test]
fn messages_wait_for_the_turn_a_stop_holds_them_and_resume_or_send_now_delivers() {
    let (home, root) = (
        crate::agent::tests::tmp_dir(),
        crate::agent::tests::tmp_dir(),
    );
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let script = home.path().join("agent.py");
    std::fs::write(&script, AGENT).unwrap();
    app.config.agent.mcp = false;
    app.config.agent.profiles.insert(
        "q".into(),
        AgentProfile {
            kind: AgentKind::Acp,
            program: Some("python3".into()),
            args: vec![script.to_string_lossy().into_owned()],
            auth: AuthKind::External,
            ..AgentProfile::default()
        },
    );
    app.config.agent.default_profile = Some("q".into());
    app.sync_agent_profile();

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
