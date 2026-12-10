//! A real ACP child that takes `_tinyeditor/steer`: **Send now** and Alt/Option+Enter join
//! the running turn instead of stopping it; a refused steer waits first in line.
use super::flow_tests::{chat_with, pump};
use crate::agent::acp::{AcpPhase, ChatEntry};
use crate::agent::composer::queue_rows::QueueAction;
use crate::app::App;

/// Advertises steering; a prompt runs until it is cancelled. A steer starting with `refuse`
/// is refused; any other is taken and echoed as `steered:<text>`.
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
        send(dict(id=obj["id"],result=dict(protocolVersion=1,agentCapabilities={"_meta":{"tinyeditor/sessionSteer":True}})))
    elif method=="session/new":
        send(dict(id=obj["id"],result=dict(sessionId="q")))
    elif method=="session/prompt":
        turn=obj["id"]
        say("got:"+obj["params"]["prompt"][0]["text"])
    elif method=="_tinyeditor/steer":
        text=obj["params"]["text"]
        if text.startswith("refuse"):
            send(dict(id=obj["id"],error=dict(code=-32000,message="no round boundary")))
        else:
            send(dict(id=obj["id"],result={}))
            send(dict(method="session/update",params=dict(sessionId="q",update=dict(sessionUpdate="user_message_chunk",content=dict(type="text",text=text)))))
            say(" steered:"+text)
    elif method=="session/cancel":
        send(dict(id=turn,result=dict(stopReason="cancelled")))
"#;

fn users(app: &App) -> Vec<String> {
    app.agent
        .acp
        .entries
        .iter()
        .filter_map(|entry| match entry {
            ChatEntry::User(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn send_now_and_alt_enter_steer_the_running_turn_and_a_refusal_waits_first_in_line() {
    let (_home, _root, mut app) = chat_with(AGENT);
    app.send_acp_prompt("start");
    pump(&mut app, "turn runs", |app| {
        app.agent.acp.phase == AcpPhase::Busy && app.agent.acp.capabilities.can_steer
    });
    app.send_acp_prompt("nudge");
    assert_eq!(app.agent.acp.queue.len(), 1);
    app.apply_queue_action(0, QueueAction::SendNow(0));
    pump(&mut app, "steer taken", |app| {
        users(app).contains(&"nudge".to_owned())
    });
    assert_eq!(
        app.agent.acp.phase,
        AcpPhase::Busy,
        "the turn was not stopped"
    );
    assert!(app.agent.acp.queue.is_empty());

    app.agent.acp.draft = "more".into();
    app.steer_draft(0);
    pump(&mut app, "Alt+Enter steer", |app| {
        users(app).contains(&"more".to_owned())
    });
    assert!(app.agent.acp.draft.is_empty());

    app.agent.acp.draft = "refuse this".into();
    app.steer_draft(0);
    pump(&mut app, "refusal", |app| app.agent.acp.queue.len() == 1);
    assert_eq!(
        app.agent.acp.queue.iter().next(),
        Some(("refuse this", 0)),
        "a refused steer waits first in line"
    );
    assert_eq!(app.agent.acp.phase, AcpPhase::Busy);
}
