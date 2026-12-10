//! A real ACP child that advertises `tinyeditor/swarmStop`: the window asks it to stop one
//! worker of a running swarm call.
use super::flow_tests::{answers, chat_with, pump};
use crate::agent::acp::{AcpPhase, ChatEntry};

/// Echoes `stopped:<tool call>/<worker>` for a stop request; a prompt runs until cancelled.
const AGENT: &str = r#"
import sys,json
def send(obj):
    print(json.dumps(dict(jsonrpc="2.0",**obj)),flush=True)
def say(text):
    send(dict(method="session/update",params=dict(sessionId="q",update=dict(sessionUpdate="agent_message_chunk",content=dict(type="text",text=text)))))
for line in sys.stdin:
    obj=json.loads(line)
    method=obj.get("method")
    if method=="initialize":
        send(dict(id=obj["id"],result=dict(protocolVersion=1,agentCapabilities={"_meta":{"tinyeditor/swarmStop":True}})))
    elif method=="session/new":
        send(dict(id=obj["id"],result=dict(sessionId="q")))
    elif method=="session/prompt":
        say("got:"+obj["params"]["prompt"][0]["text"])
    elif method=="_tinyeditor/swarm/stop":
        p=obj["params"]
        send(dict(id=obj["id"],result={}))
        say(" stopped:"+p["toolCallId"]+"/"+p["workerId"])
"#;

#[test]
fn the_swarm_row_stops_one_worker_and_an_agent_without_it_says_so() {
    let (_home, _root, mut app) = chat_with(AGENT);
    app.send_acp_prompt("swarm");
    pump(&mut app, "turn runs", |app| {
        app.agent.acp.phase == AcpPhase::Busy && app.agent.acp.capabilities.can_stop_swarm_worker
    });
    app.stop_swarm_worker(0, "call-1", "w2");
    pump(&mut app, "stop reached the agent", |app| {
        answers(app).iter().any(|a| a.contains("stopped:call-1/w2"))
    });
    app.agent.acp.capabilities.can_stop_swarm_worker = false;
    app.stop_swarm_worker(0, "call-1", "w3");
    assert!(app.agent.acp.entries.iter().any(|entry| matches!(entry,
        ChatEntry::Note { text, .. } if text.contains("cannot stop one worker"))));
}
