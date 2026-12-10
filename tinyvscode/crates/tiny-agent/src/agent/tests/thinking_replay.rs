//! Preserved thinking on the Anthropic wire: a thinking block is replayed only while everything
//! sent before it is byte-identical to what produced it, through in-turn compaction, a refused
//! replay and the turns after a checkpoint.

use super::*;

const ANTHROPIC: Wire = Wire::AnthropicMessages {
    adaptive_thinking: true,
};

/// Serves one request if one arrives `within`; `answer` sees its body and picks the reply.
pub(super) fn serve(
    listener: &TcpListener,
    within: Duration,
    answer: impl FnOnce(&Value) -> (&'static str, Value),
) -> Option<Value> {
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + within;
    let mut socket = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(_) if std::time::Instant::now() < deadline => {
                std::thread::park_timeout(Duration::from_millis(5));
            }
            Err(_) => return None,
        }
    };
    socket.set_nonblocking(false).unwrap();
    let mut reader = BufReader::new(socket.try_clone().unwrap());
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut payload = vec![0; length];
    reader.read_exact(&mut payload).unwrap();
    let payload: Value = serde_json::from_slice(&payload).unwrap();
    let (status, reply) = answer(&payload);
    write!(
        socket,
        "HTTP/1.1 {status}\r\nConnection: close\r\n\r\n{reply}"
    )
    .unwrap();
    Some(payload)
}

const PATIENCE: Duration = Duration::from_secs(10);

fn thinking_reply(sig: &str, call: Option<usize>, input_tokens: u64) -> Value {
    let mut content = vec![json!({"type":"thinking","thinking":"","signature":sig})];
    content.push(match call {
        Some(n) => json!({"type":"tool_use","id":format!("t{n}"),"name":"notify","input":{"n":n}}),
        None => json!({"type":"text","text":"done"}),
    });
    let stop = if call.is_some() {
        "tool_use"
    } else {
        "end_turn"
    };
    json!({"content":content,"stop_reason":stop,"usage":{"input_tokens":input_tokens}})
}

fn scope(updates: Arc<Mutex<Vec<Value>>>) -> workspace_tools::ToolScope {
    workspace_tools::ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: "/tmp".into(),
        socket: None,
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::default(),
        host_request: Box::new(|method, _, _| {
            anyhow::ensure!(
                method == compact::METHOD,
                "unexpected host request {method}"
            );
            Ok(json!({"compacted": true}))
        }),
        update: Box::new(move |u| {
            updates.lock().unwrap().push(u);
            Ok(())
        }),
    }
}

/// What the history check compares: rows without `cache_control` markers (moving them is not
/// an edit), with string content in its block form.
fn checked_rows(body: &Value) -> Vec<Value> {
    fn clean(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.remove("cache_control");
                map.values_mut().for_each(clean);
            }
            Value::Array(items) => items.iter_mut().for_each(clean),
            _ => {}
        }
    }
    let mut rows = body["messages"].as_array().cloned().unwrap_or_default();
    for row in &mut rows {
        if let Some(text) = row["content"].as_str() {
            row["content"] = json!([{"type":"text","text":text}]);
        }
        clean(row);
    }
    rows
}

fn signatures(row: &Value) -> Vec<String> {
    row["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["signature"].as_str().map(str::to_owned))
        .collect()
}

/// Every replayed `sig-k` block (produced by the reply to request `k`) sits right after request
/// `k`'s rows, which are unchanged: the history the API binds the block to.
fn assert_replays_bound_thinking(requests: &[Value]) {
    for (j, request) in requests.iter().enumerate() {
        let rows = checked_rows(request);
        for (at, row) in rows.iter().enumerate() {
            for sig in signatures(row) {
                let Some(k) = sig
                    .strip_prefix("sig-")
                    .and_then(|n| n.parse::<usize>().ok())
                else {
                    continue;
                };
                assert!(k < j, "request {j} carries {sig} before it was produced");
                assert_eq!(
                    rows[..at],
                    checked_rows(&requests[k])[..],
                    "request {j} replays {sig} after an edited history"
                );
            }
        }
    }
}

fn earlier_turns() -> Vec<Message> {
    vec![
        Message::User("old task".into()),
        Message::ToolExchange {
            rows: vec![
                json!({"role":"assistant","content":[{"type":"thinking","thinking":"","signature":"old-sig"},{"type":"tool_use","id":"o1","name":"notify","input":{}}]}),
                json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"o1","content":"old result"}]}),
            ],
            display: Arc::default(),
        },
        Message::Assistant("old answer".into()),
        Message::User("current task".into()),
    ]
}

#[test]
fn in_turn_compaction_replays_only_thinking_produced_after_the_edit() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut pending = request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        ANTHROPIC,
    );
    pending.messages = earlier_turns();
    let replies = [
        thinking_reply("sig-0", Some(0), 1_000),
        // 160k of a 200k window: the turn compacts after this round.
        thinking_reply("sig-1", Some(1), 160_000),
        thinking_reply("sig-2", Some(2), 1_000),
        thinking_reply("sig-3", None, 1_000),
    ];
    let model = std::thread::spawn(move || {
        replies
            .into_iter()
            .map_while(|reply| serve(&listener, PATIENCE, |_| ("200 OK", reply)))
            .collect::<Vec<_>>()
    });
    let updates = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = mpsc::channel();
    let turn = start_inner(
        pending,
        Some(scope(Arc::clone(&updates))),
        None,
        None,
        None,
        move |r| {
            tx.send(r).unwrap();
        },
    )
    .unwrap();
    let (text, exchange) = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    assert_eq!(text, "done");
    let requests = model.join().unwrap();
    drop(turn);
    assert!(
        updates
            .lock()
            .unwrap()
            .iter()
            .any(|u| u["sessionUpdate"] == compact::STATUS_UPDATE && u["status"] == "completed")
    );
    assert_replays_bound_thinking(&requests);
    let after = requests[2]["messages"].to_string();
    assert!(after.contains("harness:auto_compact"));
    assert!(!after.contains("old-sig") && !after.contains("sig-0") && !after.contains("sig-1"));
    assert!(requests[3]["messages"].to_string().contains("sig-2"));
    // The journal keeps thinking produced before the edit, and none produced after it.
    let journaled: Vec<_> = exchange.iter().flat_map(signatures).collect();
    assert_eq!(journaled, ["sig-0", "sig-1"]);
    next_turn_replays_the_checkpoint_without_stale_thinking(&exchange);
}

/// The session journals the checkpoint after the rounds it already recorded; the next turns
/// replay none of the compacted turn's thinking, and each request extends the one before.
fn next_turn_replays_the_checkpoint_without_stale_thinking(exchange: &[Value]) {
    let mut history = earlier_turns();
    let (before, after) = exchange.split_at(4);
    history.push(Message::ToolExchange {
        rows: before.to_vec(),
        display: Arc::default(),
    });
    history.push(Message::Checkpoint {
        covered: 3,
        summary: "checkpoint".into(),
        bytes: None,
    });
    history.push(Message::ToolExchange {
        rows: after.to_vec(),
        display: Arc::default(),
    });
    history.push(Message::Assistant("done".into()));
    history.push(Message::User("next".into()));
    let next = ANTHROPIC.body("m", &compact::projection(&history));
    assert!(!next.to_string().contains("signature"));
    history.push(Message::Assistant("next answer".into()));
    history.push(Message::User("later".into()));
    let later = ANTHROPIC.body("m", &compact::projection(&history));
    let (next, later) = (checked_rows(&next), checked_rows(&later));
    assert_eq!(later[..next.len()], next[..]);
}

fn refusal_of(rows: &Value, sig: &str) -> Value {
    let at = rows
        .as_array()
        .unwrap()
        .iter()
        .position(|row| signatures(row).iter().any(|s| s == sig))
        .unwrap();
    json!({"type":"error","error":{"type":"invalid_request_error","message":format!(
        "messages.{at}.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation. Remove the block, or set `thinking.block_binding.prefix_mismatch_behavior` to \"drop_block\"."
    )}})
}

fn replayed_history() -> Vec<Message> {
    let round = |sig: &str, id: &str| Message::ToolExchange {
        rows: vec![
            json!({"role":"assistant","content":[{"type":"thinking","thinking":"","signature":sig},{"type":"tool_use","id":id,"name":"notify","input":{}}]}),
            json!({"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]}),
        ],
        display: Arc::default(),
    };
    vec![
        Message::User("q1".into()),
        round("kept-sig", "a1"),
        Message::Assistant("a".into()),
        Message::User("q2".into()),
        round("refused-sig", "b1"),
        Message::Assistant("b".into()),
        Message::User("q3".into()),
    ]
}

/// The turn's outcome, the requests the provider saw and the notices the client got.
type Refused = (Result<(String, Vec<Value>)>, Vec<Value>, Vec<Value>);

/// The API refuses replayed thinking (history check): the turn sends the same request once more
/// without the named block and the thinking after it, says so, and never asks a third time.
fn refused_turn(second: (&'static str, Value)) -> Refused {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    // No `thinking` parameter: the recovery needs no `block_binding` and no beta header.
    let wire = Wire::AnthropicMessages {
        adaptive_thinking: false,
    };
    let mut pending = request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        wire,
    );
    pending.messages = replayed_history();
    let model = std::thread::spawn(move || {
        let first = serve(&listener, PATIENCE, |body| {
            (
                "400 Bad Request",
                refusal_of(&body["messages"], "refused-sig"),
            )
        });
        let again = first
            .is_some()
            .then(|| serve(&listener, PATIENCE, |_| second))
            .flatten();
        let third = serve(&listener, Duration::from_millis(300), |_| {
            ("500 Internal Server Error", json!({}))
        });
        assert!(third.is_none(), "a refused replay is retried once");
        first.into_iter().chain(again).collect::<Vec<_>>()
    });
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&notices);
    let sinks = Sinks {
        notice: Some(Arc::new(move |u| {
            sink.lock().unwrap().push(u);
            Ok(())
        })),
        ..Sinks::default()
    };
    let (tx, rx) = mpsc::channel();
    let scope = scope(Arc::default());
    let turn = start_inner_with_thoughts(pending, Some(scope), None, sinks, None, move |r| {
        tx.send(r).unwrap();
    })
    .unwrap();
    let outcome = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let requests = model.join().unwrap();
    drop(turn);
    let notices = notices.lock().unwrap().clone();
    (outcome, requests, notices)
}

#[test]
fn a_refused_replay_is_sent_once_more_without_the_refused_thinking() {
    let (outcome, requests, notices) = refused_turn(("200 OK", thinking_reply("sig-1", None, 10)));
    assert_eq!(outcome.unwrap().0, "done");
    let (first, retry) = (checked_rows(&requests[0]), checked_rows(&requests[1]));
    let at = first
        .iter()
        .position(|row| signatures(row) == ["refused-sig"])
        .unwrap();
    assert_eq!(retry.len(), first.len());
    assert_eq!(
        retry[..at],
        first[..at],
        "earlier rows and their thinking stay"
    );
    assert!(
        retry[..at]
            .iter()
            .any(|row| signatures(row) == ["kept-sig"])
    );
    assert!(retry[at..].iter().all(|row| signatures(row).is_empty()));
    assert_eq!(retry[at]["content"][0]["type"], "tool_use");
    assert!(requests[1].get("thinking").is_none());
    assert!(
        notices
            .iter()
            .any(|n| n["sessionUpdate"] == "_tinyeditor/retry"
                && n["reason"] == context::thinking::REPLAY_DROPPED)
    );
}

#[test]
fn a_second_refusal_ends_the_turn_instead_of_looping() {
    let refused = json!({"type":"error","error":{"type":"invalid_request_error","message":"messages.1.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation."}});
    let (outcome, requests, _) = refused_turn(("400 Bad Request", refused));
    assert!(outcome.unwrap_err().to_string().contains("HTTP 400"));
    assert_eq!(requests.len(), 2);
}
