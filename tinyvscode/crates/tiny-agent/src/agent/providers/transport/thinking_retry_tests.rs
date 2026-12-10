//! A refused thinking replay on the paths without a tool loop (a text-only request, a warm
//! subagent, a pre-warm): sent once more without the refused block, announced, and a second
//! refusal ends the request instead of looping.
use super::*;
use crate::direct::tests::{model_response, model_turn, native_tools::native_reply, request};
use crate::direct::warm_follow::{run_prewarm, run_warm_subagent};
use crate::direct::{Message, TurnRole, workspace_tools::ToolScope};
use serde_json::{Value, json};
use std::net::TcpListener;
use std::sync::Arc;

const ANTHROPIC: Wire = Wire::AnthropicMessages {
    adaptive_thinking: true,
};

/// A conversation whose second row replays a signed thinking block.
fn replayed(base: String) -> Request {
    let mut req = request(base, ANTHROPIC);
    let rows = vec![
        json!({"role":"assistant","content":[
            {"type":"thinking","thinking":"plan","signature":"sig-1"},
            {"type":"tool_use","id":"t1","name":"read","input":{}}
        ]}),
        json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"x"}]}),
    ];
    req.messages = vec![
        Message::User("first".into()),
        Message::ToolExchange {
            rows,
            display: Arc::from([]),
        },
        Message::Assistant("done".into()),
        Message::User("next".into()),
    ];
    req
}

fn refusal() -> Value {
    json!({"type":"error","error":{"type":"invalid_request_error","message":
        "messages.1.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation."}})
}

fn scope() -> ToolScope {
    ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: "/workspace".into(),
        socket: None,
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::default(),
        host_request: Box::new(|_, _, _| anyhow::bail!("no host requests allowed")),
        update: Box::new(|_| Ok(())),
    }
}

/// Serves one refusal, then `then` (a reply, or a second refusal when `None`); returns the
/// two request bodies.
fn serve(listener: TcpListener, then: Option<Value>) -> std::thread::JoinHandle<(Value, Value)> {
    std::thread::spawn(move || {
        let first = model_response(&listener, &refusal(), "400 Bad Request");
        let second = match then {
            Some(reply) => model_turn(&listener, &reply),
            None => model_response(&listener, &refusal(), "400 Bad Request"),
        };
        (first, second)
    })
}

/// Both requests the fake server expects; fails instead of hanging when one never comes.
fn requests(server: std::thread::JoinHandle<(Value, Value)>) -> (Value, Value) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !server.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(server.is_finished(), "the request was not sent again");
    server.join().unwrap()
}

fn assert_dropped(first: &Value, second: &Value) {
    assert!(first.to_string().contains("sig-1"));
    assert!(!second.to_string().contains("sig-1"), "{second}");
    assert_eq!(second["messages"][1]["content"][0]["type"], "tool_use");
}

fn notices() -> (Mutex<State>, Arc<Mutex<Vec<Value>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let state = State {
        notice: Some(Arc::new(move |v| {
            sink.lock().unwrap().push(v);
            Ok(())
        })),
        ..State::default()
    };
    (Mutex::new(state), seen)
}

#[test]
fn a_text_only_request_is_sent_once_more_without_the_refused_thinking() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let req = replayed(format!("http://{}/v1", listener.local_addr().unwrap()));
    let ok = json!({"content":[{"type":"text","text":"answer"}],"stop_reason":"end_turn"});
    let server = serve(listener, Some(ok));
    let (state, seen) = notices();
    assert_eq!(send(&req, &state).unwrap(), "answer");
    let (first, second) = requests(server);
    assert_dropped(&first, &second);
    let seen = seen.lock().unwrap();
    assert!(seen.iter().any(|n| n["reason"] == thinking::REPLAY_DROPPED));
}

#[test]
fn a_second_refusal_ends_the_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let req = replayed(format!("http://{}/v1", listener.local_addr().unwrap()));
    let server = serve(listener, None);
    let err = send(&req, &Mutex::new(State::default())).unwrap_err();
    assert!(format!("{err:#}").contains("HTTP 400"));
    requests(server);
}

#[test]
fn a_warm_subagent_and_a_prewarm_drop_the_refused_thinking_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut req = replayed(format!("http://{}/v1", listener.local_addr().unwrap()));
    req.options.role = TurnRole::WarmSubagent;
    let server = serve(listener, Some(native_reply(ANTHROPIC, &[], "verdict")));
    let state = Mutex::new(State::default());
    assert_eq!(
        run_warm_subagent(&req, &mut scope(), &state).unwrap(),
        "verdict"
    );
    let (first, second) = requests(server);
    assert_dropped(&first, &second);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let req = replayed(format!("http://{}/v1", listener.local_addr().unwrap()));
    let server = serve(listener, Some(native_reply(ANTHROPIC, &[], "ok")));
    run_prewarm(req, &mut scope(), &Mutex::new(State::default())).unwrap();
    let (first, second) = requests(server);
    assert_dropped(&first, &second);
}
