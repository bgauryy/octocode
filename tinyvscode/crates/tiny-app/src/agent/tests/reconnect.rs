use super::*;

pub(super) fn verify_reconnect(app: &mut App, socket: &Path, path: &Path) {
    let state = &mut app.agent.acp.worktree_slots[0];
    let old = state.sandbox.clone();
    let count = state.entries.len();
    state.draft = "unsent work".into();
    drop(state.client.take());
    app.reconnect_worktree_chat(1).unwrap();
    let state = &app.agent.acp.worktree_slots[0];
    assert_eq!(state.sandbox, old);
    assert_eq!(state.socket(), Some(socket));
    assert_eq!(state.entries.len(), count);
    assert_eq!(state.draft, "unsent work");
    assert_eq!(state.session_id.as_deref(), Some("wt-sess-1"));
    assert_eq!(state.phase, crate::agent::acp::AcpPhase::Starting);
    assert_eq!(
        read_to_string(path.join("lib.rs")).unwrap(),
        "pub fn v() -> u32 { 99 }\n"
    );
    crate::agent::revert::tests::pump_until(app, |app| {
        app.receive_scheduled(&app.ctx.clone());
        app.agent.acp.worktree_slots[0].phase == crate::agent::acp::AcpPhase::Idle
    });
    assert_eq!(app.agent.acp.worktree_slots.len(), 1);
    assert!(app.agent.acp.session_id.is_none() && app.agent.acp.entries.is_empty());
}

pub(super) const MOCK_WT_ACP_PY: &str = r#"
import json,os,sys
model="default"
def options():
 return [dict(type="select",category="model",id="wt-model",name="Model",currentValue=model,options=[dict(value=x,name=x) for x in ["default","second"]])]
def send(**kw):
 print(json.dumps(dict(jsonrpc="2.0",**kw)),flush=True)
for line in sys.stdin:
 msg=json.loads(line); method=msg.get("method")
 if method=="initialize": result=dict(protocolVersion=1,agentInfo=dict(name="mock-wt"),agentCapabilities={})
 elif method=="session/new": result=dict(sessionId="wt-sess-1",configOptions=options())
 elif method=="session/set_config_option":
  assert msg["params"]["configId"]=="wt-model" and msg["params"]["sessionId"]=="wt-sess-1"
  model=msg["params"]["value"];result=dict(configOptions=options())
 elif method=="session/prompt":
  prompt=msg["params"]["prompt"][0]["text"];sock=os.environ.get("TINYEDITOR_SOCKET","")
  send(method="session/update",params=dict(sessionId="wt-sess-1",update=dict(sessionUpdate="agent_message_chunk",content=dict(type="text",text=f"ECHO:{prompt}|SOCK:{sock}|MODEL:{model}"))))
  result=dict(stopReason="end_turn")
 else:continue
 send(id=msg["id"],result=result)
"#;
