//! A change between turns (here the workspace `AGENTS.md` note) invalidates the thinking replayed
//! after it once: the next turn drops it before sending (or after one refusal, when the session
//! no longer has its previous request), the journal drops it too, and every later turn sends one
//! request that keeps the thinking produced since.

use super::*;
use context::thinking_cut::{self, Sent};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const ANTHROPIC: Wire = Wire::AnthropicMessages {
    adaptive_thinking: true,
};
const PATIENCE: Duration = Duration::from_secs(10);

/// An editor that reports a trusted workspace at `root` and offers no tools.
fn trusted_editor(root: &str) -> PathBuf {
    let socket = Path::new(root).join("cut-window");
    let listener = crate::LocalListener::bind_loopback_token(&socket).unwrap();
    let root = root.to_owned();
    std::thread::spawn(move || {
        while let Ok(stream) = listener.accept() {
            let root = root.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                while let Ok(Some(line)) = crate::rpc::read_line(&mut reader) {
                    let frame: Value = serde_json::from_str(&line).unwrap();
                    let result = if frame["method"] == "tools/list" {
                        json!({"tools": []})
                    } else {
                        let context = json!({"restricted": false, "root": root}).to_string();
                        json!({"content":[{"type":"text","text":context}]})
                    };
                    let reply = crate::rpc::response(frame["id"].clone(), result);
                    if crate::rpc::write_message(reader.get_mut(), &reply).is_err() {
                        break;
                    }
                }
            });
        }
    });
    socket
}

/// What the API's history check compares, in a canonical form.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| key.as_str() != "cache_control")
                .map(|(key, value)| match (key.as_str(), value) {
                    ("content", Value::String(text)) => {
                        (key.clone(), json!([{"type":"text","text":text}]))
                    }
                    _ => (key.clone(), canonical(value)),
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// The system prompt, the tool set and the rows before a block.
fn binding(body: &Value, before: usize) -> Value {
    let mut tools: Vec<String> = body["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|tool| canonical(tool).to_string())
        .collect();
    tools.sort();
    let rows: Vec<Value> = body["messages"].as_array().unwrap()[..before]
        .iter()
        .map(canonical)
        .collect();
    json!([canonical(&body["system"]), tools, rows])
}

/// A fake Messages API that runs the history check on every thinking block it produced.
/// Serves `replies` in order (a refusal does not use one); returns `(status, body)` per request.
fn history_checking_api(listener: &TcpListener, replies: Vec<Value>) -> Vec<(u16, Value)> {
    let mut bound: HashMap<String, Value> = HashMap::new();
    let mut seen = Vec::new();
    let mut replies = replies.into_iter().peekable();
    while replies.peek().is_some() {
        let mut status = 200;
        let payload = thinking_replay::serve(listener, PATIENCE, |body| {
            for (at, row) in body["messages"].as_array().unwrap().iter().enumerate() {
                for (index, block) in row["content"].as_array().into_iter().flatten().enumerate() {
                    let Some(sig) = block["signature"].as_str() else {
                        continue;
                    };
                    if bound.get(sig).is_some_and(|b| *b != binding(body, at)) {
                        status = 400;
                        let message = format!(
                            "messages.{at}.content.{index}: Invalid `signature` in `thinking` block. The block is bound to a different conversation."
                        );
                        return (
                            "400 Bad Request",
                            json!({"type":"error","error":{"type":"invalid_request_error","message":message}}),
                        );
                    }
                }
            }
            let reply = replies.next().unwrap();
            let sig = reply["content"][0]["signature"]
                .as_str()
                .unwrap()
                .to_owned();
            let rows = body["messages"].as_array().unwrap().len();
            bound.insert(sig, binding(body, rows));
            ("200 OK", reply)
        });
        let Some(payload) = payload else { break };
        seen.push((status, payload));
    }
    seen
}

fn reply(sig: &str, tool: bool) -> Value {
    let last = if tool {
        json!({"type":"tool_use","id":format!("call-{sig}"),"name":"notify","input":{}})
    } else {
        json!({"type":"text","text":"done"})
    };
    json!({
        "content":[{"type":"thinking","thinking":"","signature":sig}, last],
        "stop_reason": if tool { "tool_use" } else { "end_turn" },
        "usage": {"input_tokens": 10},
    })
}

struct Session {
    base: String,
    root: String,
    socket: PathBuf,
    journal: Arc<Mutex<Vec<Message>>>,
}

impl Session {
    /// One agent turn, journaled the way the session journals it; returns its last request.
    fn turn(&self, prompt: &str, previous: Option<Arc<Sent>>) -> Option<Arc<Sent>> {
        self.journal
            .lock()
            .unwrap()
            .push(Message::User(prompt.into()));
        let mut pending = request(self.base.clone(), ANTHROPIC);
        pending.messages = self.journal.lock().unwrap().clone();
        pending.options.previous = previous;
        let journal = Arc::clone(&self.journal);
        let scope = workspace_tools::ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: None,
            cwd: self.root.clone(),
            socket: Some(self.socket.clone()),
            external: Vec::new(),
            hot_mcp: std::collections::BTreeMap::new(),
            can_bash: false,
            permissions: Arc::default(),
            host_request: Box::new(move |method, params, _| {
                anyhow::ensure!(method == thinking_cut::METHOD, "unexpected {method}");
                let cut = params["blocks"].as_array().unwrap().iter();
                let cut = cut.map(|id| id.as_str().unwrap().to_owned()).collect();
                for message in journal.lock().unwrap().iter_mut() {
                    if let Message::ToolExchange { rows, .. } = message {
                        thinking_cut::strip_ids(rows, &cut);
                    }
                }
                Ok(json!({}))
            }),
            update: Box::new(|_| Ok(())),
        };
        let (tx, rx) = mpsc::channel();
        let turn = start_inner(pending, Some(scope), None, None, None, move |r| {
            tx.send(r).unwrap();
        })
        .unwrap();
        let (text, exchange) = rx.recv_timeout(PATIENCE).unwrap().unwrap();
        let sent = turn.0.lock().unwrap().sent.clone();
        let mut journal = self.journal.lock().unwrap();
        journal.push(Message::ToolExchange {
            rows: exchange,
            display: Arc::default(),
        });
        journal.push(Message::Assistant(text));
        sent
    }
}

/// Three turns; `AGENTS.md` changes after the first. `remembers`: the session still holds its
/// previous request (otherwise it restarted and only the journal is left).
fn three_turns(remembers: bool) -> Vec<(u16, Value)> {
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("AGENTS.md"), "Rule one.").unwrap();
    let root = root.to_string_lossy().into_owned();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let replies = ["t1-a", "t1-b", "t2-a", "t2-b", "t3"]
        .iter()
        .map(|sig| reply(sig, sig.ends_with("-a")))
        .collect();
    let api = std::thread::spawn(move || history_checking_api(&listener, replies));
    let session = Session {
        socket: trusted_editor(&root),
        base,
        root: root.clone(),
        journal: Arc::default(),
    };
    let first = session.turn("first", None);
    std::fs::write(Path::new(&root).join("AGENTS.md"), "Rule two.").unwrap();
    let second = session.turn("second", first.filter(|_| remembers));
    session.turn("third", second.filter(|_| remembers));
    api.join().unwrap()
}

fn check(seen: &[(u16, Value)], turn_two_refusals: usize) {
    let statuses: Vec<u16> = seen.iter().map(|(status, _)| *status).collect();
    let mut expected = vec![200, 200];
    expected.extend(std::iter::repeat_n(400, turn_two_refusals));
    expected.extend([200, 200, 200]);
    assert_eq!(statuses, expected);
    let (_, third) = seen.last().unwrap();
    let third = third["messages"].to_string();
    assert!(third.contains("Rule two.") && !third.contains(r#""signature":"t1-a""#));
    assert!(
        third.contains(r#""signature":"t2-a""#),
        "thinking produced after the change is kept"
    );
}

#[test]
fn a_changed_note_is_cut_before_sending_and_later_turns_send_once() {
    check(&three_turns(true), 0);
}

#[test]
fn after_a_restart_one_refusal_cuts_the_journal_and_later_turns_send_once() {
    check(&three_turns(false), 1);
}
