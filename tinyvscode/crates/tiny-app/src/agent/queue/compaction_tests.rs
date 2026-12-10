//! A real ACP child that compacts: in the middle of a turn (`_tinyeditor/compaction`) and on
//! request (`/compact`). The chat locks, queues, and drains once the turn ends.
use super::flow_tests::{answers, chat_with, idle, pump};
use crate::agent::acp::{AcpPhase, ChatEntry};
use crate::app::App;

/// Answers `got:<prompt>`. A prompt starting with `auto` compacts mid-turn, pausing for the
/// test at each gate file (`a`, `b`, `c` in `argv[1]`); `auto fail` reports a failed
/// compaction. A prompt starting with `wait` ends at gate `d`. `/compact` is a host request.
const AGENT: &str = r#"
import sys,json,os,time
gates=sys.argv[1]
def send(obj):
    print(json.dumps(dict(jsonrpc="2.0",**obj)),flush=True)
def update(**update):
    send(dict(method="session/update",params=dict(sessionId="q",update=update)))
def say(text):
    update(sessionUpdate="agent_message_chunk",content=dict(type="text",text=text))
def gate(name):
    path=os.path.join(gates,name)
    while not os.path.exists(path):
        time.sleep(0.01)
    os.remove(path)
for line in sys.stdin:
    obj=json.loads(line)
    method=obj.get("method")
    if method=="initialize":
        send(dict(id=obj["id"],result=dict(protocolVersion=1,agentCapabilities={"_meta":{"tinyeditor/sessionCompact":True}})))
    elif method=="session/new":
        send(dict(id=obj["id"],result=dict(sessionId="q")))
    elif method=="_tinyeditor/session/compact":
        assert obj["params"]["summary"]=="keep the plan"
        update(sessionUpdate="_tinyeditor/context_checkpoint",bytes=[5000,800])
        send(dict(id=obj["id"],result=dict(sessionId="q",compacted=True,beforeBytes=5000,afterBytes=800,coveredMessages=2)))
    elif method=="session/prompt":
        turn=obj["id"]
        text=obj["params"]["prompt"][0]["text"]
        say("got:"+text)
        if text.startswith("auto"):
            gate("a")
            update(sessionUpdate="_tinyeditor/compaction",status="in_progress",reason="threshold")
            gate("b")
            update(sessionUpdate="_tinyeditor/context_checkpoint",bytes=[9000,1200])
            status="failed" if text=="auto fail" else "completed"
            update(sessionUpdate="_tinyeditor/compaction",status=status,beforeBytes=9000,afterBytes=1200)
            say(" resumed")
            gate("c")
        elif text.startswith("wait"):
            gate("d")
        send(dict(id=turn,result=dict(stopReason="end_turn")))
"#;

fn open(home: &tempfile::TempDir, gate: &str) {
    std::fs::write(home.path().join(gate), "").unwrap();
}

fn notes(app: &App, wanted: &str) -> usize {
    app.agent
        .acp
        .entries
        .iter()
        .filter(|entry| matches!(entry, ChatEntry::Note { text, .. } if text.contains(wanted)))
        .count()
}

fn phase(app: &App) -> AcpPhase {
    app.agent.acp.phase
}

#[test]
fn a_mid_turn_compaction_locks_the_chat_returns_to_the_turn_and_then_drains_the_queue() {
    let (home, _root, mut app) = chat_with(AGENT);
    app.send_acp_prompt("auto one");
    pump(&mut app, "turn starts", |app| {
        phase(app) == AcpPhase::Busy && answers(app).iter().any(|a| a == "got:auto one")
    });
    open(&home, "a");
    pump(&mut app, "compaction starts", |app| {
        phase(app) == AcpPhase::Compacting
    });
    app.send_acp_prompt("x");
    app.send_acp_prompt("y");
    assert_eq!(
        app.agent.acp.queue.len(),
        2,
        "messages wait while compacting"
    );
    open(&home, "b");
    pump(&mut app, "turn resumes", |app| {
        phase(app) == AcpPhase::Busy && answers(app).iter().any(|a| a.ends_with(" resumed"))
    });
    assert_eq!(
        app.agent.acp.queue.len(),
        2,
        "the turn, not the queue, continues"
    );
    open(&home, "c");
    pump(&mut app, "queue drains", |app| {
        idle(app) && answers(app).last().is_some_and(|a| a == "got:x\n\ny")
    });
    assert!(app.agent.acp.queue.is_empty());
    assert_eq!(
        notes(&app, "Model context reduced from 9000 to 1200 bytes."),
        1
    );
}

#[test]
fn a_compact_command_sent_during_a_turn_runs_alone_after_it() {
    let (home, _root, mut app) = chat_with(AGENT);
    app.send_acp_prompt("wait here");
    pump(&mut app, "turn starts", |app| phase(app) == AcpPhase::Busy);
    app.send_acp_prompt("/compact keep the plan");
    app.send_acp_prompt("after compact");
    assert_eq!(app.agent.acp.queue.len(), 2);
    open(&home, "d");
    pump(&mut app, "compact then prompt", |app| {
        idle(app)
            && answers(app)
                .last()
                .is_some_and(|a| a == "got:after compact")
    });
    let reduced = "Model context reduced from 5000 to 800 bytes.";
    assert_eq!(notes(&app, reduced), 1, "one receipt for one compaction");
    let order: Vec<usize> = [reduced, "got:after compact"]
        .iter()
        .map(|wanted| {
            app.agent
                .acp
                .entries
                .iter()
                .position(|entry| match entry {
                    ChatEntry::Note { text, .. } | ChatEntry::Agent { text, .. } => {
                        text.contains(wanted)
                    }
                    _ => false,
                })
                .unwrap()
        })
        .collect();
    assert!(
        order[0] < order[1],
        "compaction runs before the next prompt"
    );
    assert!(app.agent.acp.queue.is_empty());
}

#[test]
fn a_failed_compaction_pauses_the_queue_for_later_messages_too_until_resume() {
    let (home, _root, mut app) = chat_with(AGENT);
    app.send_acp_prompt("auto fail");
    pump(&mut app, "turn starts", |app| phase(app) == AcpPhase::Busy);
    open(&home, "a");
    pump(&mut app, "compaction starts", |app| {
        phase(app) == AcpPhase::Compacting
    });
    app.send_acp_prompt("x");
    open(&home, "b");
    pump(&mut app, "turn resumes", |app| phase(app) == AcpPhase::Busy);
    assert!(
        app.agent.acp.queue.is_held(),
        "the failure paused the queue"
    );
    app.send_acp_prompt("y");
    open(&home, "c");
    pump(&mut app, "turn ends", idle);
    let queue = &app.agent.acp.queue;
    assert!(queue.is_held() && queue.compaction_failed() && queue.len() == 2);
    assert!(!answers(&app).iter().any(|a| a.starts_with("got:x")));
    app.apply_queue_action(0, crate::agent::composer::queue_rows::QueueAction::Resume);
    pump(&mut app, "resumed", |app| {
        idle(app) && answers(app).last().is_some_and(|a| a == "got:x\n\ny")
    });
}
