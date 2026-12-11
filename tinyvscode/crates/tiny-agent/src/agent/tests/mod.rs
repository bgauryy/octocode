use super::*;
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::Duration,
};
pub(in crate::agent) fn request(base: String, wire: Wire) -> Request {
    Request {
        options: TurnOptions::default(),
        wire,
        base_url: base,
        model: "test".into(),
        secret: Some("fixture-secret".into()),
        messages: vec![Message::User("a \"quoted\" prompt\nwith newline".into())],
    }
}

#[test]
fn all_wires_deliver_the_bound_prompt_and_hide_credentials() {
    for (wire, path, header, response) in [
        (
            Wire::OpenAiChat,
            "/v1/chat/completions",
            "authorization: bearer fixture-secret",
            json!({"choices":[{"message":{"content":"answer fixture-secret"}}]}),
        ),
        (
            Wire::AnthropicMessages {
                adaptive_thinking: false,
            },
            "/v1/messages",
            "x-api-key: fixture-secret",
            json!({"content":[{"type":"text","text":"answer fixture-secret"}]}),
        ),
        (
            Wire::GeminiGenerateContent,
            "/v1/models/test:generateContent",
            "x-goog-api-key: fixture-secret",
            json!({"candidates":[{"content":{"parts":[{"text":"answer fixture-secret"}]}}]}),
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let pending = request(base, wire);
        let expected = pending.wire.body(&pending.model, &pending.messages);
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line);
            }
            assert!(headers.starts_with(&format!("POST {path} HTTP/")));
            let headers = headers.to_ascii_lowercase();
            assert!(headers.contains(header));
            let length = headers
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{response}"
            )
            .unwrap();
        });
        let (tx, rx) = mpsc::channel();
        let _turn = start(pending, move |r| tx.send(r).unwrap()).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap(),
            "answer [redacted]"
        );
        server.join().unwrap();
    }
}

#[test]
fn cancellation_terminates_a_connected_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let req = request(
        format!("http://{}", listener.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let (tx, rx) = mpsc::channel();
    let turn = start(req, move |r| tx.send(r).unwrap()).unwrap();
    let (_socket, _) = listener.accept().unwrap();
    turn.cancel();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap_err()
            .to_string(),
        "Turn cancelled"
    );
}

pub(in crate::agent) fn model_turn(listener: &TcpListener, reply: &Value) -> Value {
    model_response(listener, reply, "200 OK")
}

pub(in crate::agent) fn model_response(
    listener: &TcpListener,
    reply: &Value,
    status: &str,
) -> Value {
    let (mut socket, _) = listener.accept().unwrap();
    let mut reader = BufReader::new(socket.try_clone().unwrap());
    let mut length = None;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            length = Some(value.trim().parse().unwrap());
        }
    }
    let mut payload = vec![0; length.unwrap()];
    reader.read_exact(&mut payload).unwrap();
    let payload: Value = serde_json::from_slice(&payload).unwrap();
    assert!(!payload.to_string().contains("fixture-secret"));
    write!(
        socket,
        "HTTP/1.1 {status}\r\nConnection: close\r\n\r\n{reply}"
    )
    .unwrap();
    payload
}

/// Serves every connection a turn opens (the first, then any parallel-read connections) with
/// its own [`crate::tests::FakeWindow`] over `files`, like an editor serving concurrent clients.
/// Returns the windows once all connections closed, the first connection's window first.
pub(in crate::agent) fn serve_windows(
    listener: crate::LocalListener,
    files: &'static [(&'static str, &'static str, bool)],
) -> std::thread::JoinHandle<Vec<crate::tests::FakeWindow>> {
    use crate::{mcp::serve_local, tests::FakeWindow};
    use std::sync::{Condvar, Mutex};
    std::thread::spawn(move || {
        let primary = listener.accept().unwrap();
        // (accepted extra connections, finished extra windows)
        let extras = Arc::new((Mutex::new((0usize, Vec::new())), Condvar::new()));
        let shared = Arc::clone(&extras);
        std::thread::spawn(move || {
            while let Ok(stream) = listener.accept() {
                shared.0.lock().unwrap().0 += 1;
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || {
                    let mut win = FakeWindow::with_files(files);
                    let _ = serve_local(stream, &mut win);
                    shared.0.lock().unwrap().1.push(win);
                    shared.1.notify_all();
                });
            }
        });
        let mut win = FakeWindow::with_files(files);
        serve_local(primary, &mut win).unwrap();
        let (lock, done) = &*extras;
        let guard = done
            .wait_while(lock.lock().unwrap(), |(accepted, windows)| {
                windows.len() < *accepted
            })
            .unwrap();
        let mut windows = vec![win];
        windows.extend(guard.1.iter().map(|w| FakeWindow {
            calls: w.calls.clone(),
            ..FakeWindow::with_files(files)
        }));
        windows
    })
}

fn call(id: &str, name: &str, args: &Value) -> Value {
    json!({"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}})
}

#[test]
fn direct_tools_read_live_buffers_and_only_apply_approved_edits() {
    for wire in [
        Wire::OpenAiChat,
        Wire::OpenAiResponses,
        Wire::AnthropicMessages {
            adaptive_thinking: false,
        },
        Wire::AnthropicMessages {
            adaptive_thinking: true,
        },
        Wire::GeminiGenerateContent,
    ] {
        run_workspace_turn(wire);
    }
}

fn run_workspace_turn(wire: Wire) {
    use crate::{LocalListener, mcp::serve_local, tests::FakeWindow};

    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let temporary = tempfile::tempdir_in(scratch).unwrap();
    let socket = temporary.path().join("window");
    let editor = LocalListener::bind_loopback_token(&socket).unwrap();
    let (send_editor, receive_editor) = mpsc::channel();
    let editor = std::thread::spawn(move || {
        let mut window = FakeWindow::with_files(&[("notes.txt", "live unsaved", true)]);
        serve_local(editor.accept().unwrap(), &mut window).unwrap();
        send_editor.send(window).unwrap();
    });
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let pending = request(format!("http://{}/v1", model.local_addr().unwrap()), wire);
    let model = std::thread::spawn(move || match wire {
        Wire::OpenAiChat => exercise_tool_model(&model),
        Wire::OpenAiResponses => responses_turn::exercise(&model),
        _ => native_tools::exercise_native_tool_model(&model, wire),
    });
    let (approvals, decisions) = mpsc::channel();
    let client_name = "Tiny Agent · direct-fixture";
    let scope = workspace_tools::ToolScope {
        client_name: client_name.into(),
        selected_skill: None,
        harness: None,
        cwd: temporary.path().to_str().unwrap().to_owned(),
        socket: Some(socket),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        // Agent sessions auto-allow edits; a guarded path still asks before each change.
        permissions: Arc::new(Mutex::new({
            let mut guarded = SessionPermissions::default();
            guarded.guard_glob("notes.txt").unwrap();
            guarded
        })),
        host_request: Box::new(move |method, params, _| {
            assert_eq!(method, "session/request_permission");
            let call_id = params["toolCall"]["toolCallId"].as_str().unwrap();
            approvals.send(call_id.to_owned()).unwrap();
            let option = if call_id == "approved" {
                "allow"
            } else {
                "deny"
            };
            Ok(json!({"outcome":{"outcome":"selected","optionId":option}}))
        }),
        update: Box::new(|_| Ok(())),
    };
    let (tx, rx) = mpsc::channel();
    let turn = start_inner(pending, Some(scope), None, None, None, move |r| {
        tx.send(r).unwrap();
    })
    .unwrap();
    let (text, exchange) = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    assert_eq!(text, "Updated the notes.");
    check_resumed_request(temporary.path(), wire, text, exchange);
    drop(turn);
    model.join().unwrap();
    editor.join().unwrap();
    let window = receive_editor.recv().unwrap();
    assert_eq!(
        decisions.try_iter().collect::<Vec<_>>(),
        ["denied", "approved"]
    );
    assert_eq!(window.files["notes.txt"].0, "live updated");
    assert_eq!(
        window.calls,
        [
            ("context".to_owned(), Some(client_name.to_owned())),
            ("read".to_owned(), Some(client_name.to_owned())),
            ("edit".to_owned(), Some(client_name.to_owned())),
        ]
    );
}

fn check_resumed_request(root: &std::path::Path, wire: Wire, text: String, exchange: Vec<Value>) {
    let journal = history::History(root.join("sessions"), None);
    journal.prepare().unwrap();
    let history = vec![
        Message::User("edit the notes".into()),
        Message::ToolExchange {
            rows: exchange,
            display: Arc::default(),
        },
        Message::Assistant(text),
    ];
    journal
        .write("direct-1", "scope", &history, false, "selected")
        .unwrap();
    assert!(journal.load("direct-1", "different workspace").is_err());
    let reopened = history::History(root.join("sessions"), None);
    let (mut resumed, interrupted, model) = reopened.load("direct-1", "scope").unwrap();
    assert!(!interrupted);
    assert_eq!(model.as_deref(), Some("selected"));
    resumed.push(Message::User("what changed?".into()));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut next = request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        wire,
    );
    next.messages = resumed;
    let fixture = std::thread::spawn(move || {
        let rejected = model_response(&listener, &json!({"error":"busy"}), "429 Too Many Requests");
        let reply = match wire {
            Wire::OpenAiChat => {
                json!({"choices":[{"finish_reason":"stop","message":{"content":"resumed"}}]})
            }
            _ => native_tools::native_reply(wire, &[], "resumed"),
        };
        let accepted = model_turn(&listener, &reply);
        assert_eq!(rejected, accepted);
        accepted
    });
    let (tx, rx) = mpsc::channel();
    let _resumed = start(next, move |r| tx.send(r).unwrap()).unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap(),
        "resumed"
    );
    let body = fixture.join().unwrap();
    let rows = body[wire.rows_key()].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r.to_string().contains("denied this tool"))
    );
    assert!(rows.iter().any(|r| r.to_string().contains("live unsaved")));
    if let Wire::AnthropicMessages {
        adaptive_thinking: true,
    } = wire
    {
        assert_eq!(rows[1]["content"][0]["signature"], "signed-fixture");
    }
    assert!(rows.last().unwrap().to_string().contains("what changed?"));
}

fn exercise_tool_model(model: &TcpListener) {
    let reply = json!({"choices":[{"message":{"tool_calls":[call("a","search",&json!({"action":"read","path":"notes.txt"}))]}}]});
    let begin = model_turn(model, &reply);
    assert_eq!(begin["messages"][0]["role"], "system");
    let functions: Vec<_> = begin["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|definition| definition["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        functions,
        [
            "mcp", "swarm", "plan", "compact", "ask", "search", "edit", "debug", "lsp", "open"
        ]
    );
    let expected_revision = crate::window::file_revision(b"live unsaved");
    let reply = json!({"choices":[{"message":{"tool_calls":[
        call("denied","edit",&json!({"action":"write","path":"notes.txt","content":"wrong","expectedRevision":expected_revision})),
        call("approved","edit",&json!({"action":"replace","path":"notes.txt","oldText":"unsaved","newText":"updated","expectedRevision":expected_revision})),
        call("unsupported","notify",&json!({"path":"notes.txt"})),
    ]}}]});
    let read = model_turn(model, &reply);
    assert!(
        read["messages"][3]["content"]
            .as_str()
            .unwrap()
            .contains("live unsaved")
    );

    let finish = json!({"choices":[{"message":{"content":"Updated the notes."}}]});
    let feedback = model_turn(model, &finish);
    let results = feedback["messages"].as_array().unwrap();
    assert!(
        results[5]["content"]
            .as_str()
            .unwrap()
            .contains("denied this tool")
    );
    assert!(results[6]["content"].as_str().unwrap().contains("Saved"));
    assert!(
        results[7]["content"]
            .as_str()
            .unwrap()
            .contains("unavailable")
    );
}

mod flow_and_permissions;
mod loop_recovery;
pub(in crate::agent) mod native_tools;
mod responses_turn;
mod steer_and_retry;
mod thinking_cut;
mod thinking_replay;
