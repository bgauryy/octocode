//! A tool loop always ends in a terminal state: a model that closes silently after its tools
//! still completes the turn on every wire.

use super::*;

fn silent_close(wire: Wire) -> Value {
    match wire {
        Wire::OpenAiChat => {
            json!({"choices":[{"finish_reason":"stop","message":{"content":null}}]})
        }
        Wire::AnthropicMessages { .. } => json!({"content":[],"stop_reason":"end_turn"}),
        Wire::GeminiGenerateContent => {
            json!({"candidates":[{"content":{"role":"model","parts":[]},"finishReason":"STOP"}]})
        }
        Wire::OpenAiResponses => json!({"status":"completed","output":[]}),
    }
}

#[test]
fn a_model_that_ends_silently_after_its_tools_still_completes_the_turn() {
    use crate::{LocalListener, mcp::serve_local, tests::FakeWindow};
    for wire in [
        Wire::OpenAiChat,
        Wire::OpenAiResponses,
        Wire::AnthropicMessages {
            adaptive_thinking: false,
        },
        Wire::GeminiGenerateContent,
    ] {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let socket = dir.path().join("window");
        let editor = LocalListener::bind_loopback_token(&socket).unwrap();
        let editor_handle = std::thread::spawn(move || {
            let mut win = FakeWindow::with_files(&[("a.rs", "body", false)]);
            serve_local(editor.accept().unwrap(), &mut win).unwrap();
        });
        let model = TcpListener::bind("127.0.0.1:0").unwrap();
        let pending = request(format!("http://{}/v1", model.local_addr().unwrap()), wire);
        let model_handle = std::thread::spawn(move || {
            let read = json!({"action": "read", "path": "a.rs"});
            let first = match wire {
                Wire::OpenAiChat => {
                    json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[call("r1", "search", &read)]}}]})
                }
                _ => native_tools::native_reply(wire, &[("r1", "search", read)], ""),
            };
            let _ = model_turn(&model, &first);
            model_turn(&model, &silent_close(wire))
        });
        let scope = workspace_tools::ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: None,
            cwd: dir.path().to_string_lossy().into_owned(),
            socket: Some(socket),
            external: Vec::new(),
            hot_mcp: std::collections::BTreeMap::new(),
            can_bash: false,
            permissions: Arc::default(),
            host_request: Box::new(|method, _, _| panic!("unexpected host request {method}")),
            update: Box::new(|_| Ok(())),
        };
        let (tx, rx) = mpsc::channel();
        let turn = start_inner(pending, Some(scope), None, None, None, move |r| {
            tx.send(r).unwrap();
        })
        .unwrap();
        let (text, exchange) = rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .expect("a silent close after tools is a completed turn");
        assert!(text.is_empty());
        assert!(exchange.len() >= 2, "the tool round is kept");
        drop(turn);
        let last = model_handle.join().unwrap();
        assert!(last.to_string().contains("body"));
        editor_handle.join().unwrap();
    }
}

/// An editor whose `read` answers only once `width` reads are in flight at the same time: a
/// sequential batch can never satisfy it, a concurrent one passes at once.
fn barrier_editor(root: String, width: usize) -> std::path::PathBuf {
    use std::sync::{Condvar, Mutex};
    let socket = std::path::Path::new(&root).join("barrier-window");
    let listener = crate::LocalListener::bind_loopback_token(&socket).unwrap();
    let gate = Arc::new((Mutex::new(0usize), Condvar::new()));
    std::thread::spawn(move || {
        while let Ok(stream) = listener.accept() {
            let (gate, root) = (Arc::clone(&gate), root.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                while let Ok(Some(line)) = crate::rpc::read_line(&mut reader) {
                    let frame: Value = serde_json::from_str(&line).unwrap();
                    let name = frame["params"]["name"].as_str().unwrap_or_default();
                    let result = if frame["method"] == "tools/list" {
                        json!({"tools": []})
                    } else if name == "context" {
                        json!({"content":[{"type":"text","text":json!({"restricted":false,"root":root}).to_string()}]})
                    } else {
                        let (count, ready) = &*gate;
                        let mut inflight = count.lock().unwrap();
                        *inflight += 1;
                        ready.notify_all();
                        let (inflight, waited) = ready
                            .wait_timeout_while(inflight, Duration::from_secs(10), |n| *n < width)
                            .unwrap();
                        drop(inflight);
                        let path = frame["params"]["arguments"]["path"]
                            .as_str()
                            .unwrap_or_default();
                        if waited.timed_out() {
                            json!({"content":[{"type":"text","text":"reads did not overlap"}],"isError":true})
                        } else {
                            json!({"content":[
                                {"type":"text","text":json!({"path":path,"line":1,"revision":"r"}).to_string()},
                                {"type":"text","text":format!("body of {path}")}
                            ]})
                        }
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

#[test]
fn independent_reads_in_one_batch_run_concurrently_and_keep_call_order() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    let socket = barrier_editor(root.clone(), 4);
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let pending = request(
        format!("http://{}/v1", model.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let model_handle = std::thread::spawn(move || {
        let calls: Vec<Value> = (0..4)
            .map(|i| {
                call(
                    &format!("r{i}"),
                    "search",
                    &json!({"action":"read","path":format!("f{i}.rs")}),
                )
            })
            .collect();
        let batch =
            json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":calls}}]});
        let _ = model_turn(&model, &batch);
        model_turn(
            &model,
            &json!({"choices":[{"finish_reason":"stop","message":{"content":"Read all."}}]}),
        )
    });
    let updates = Arc::new(Mutex::new(Vec::<Value>::new()));
    let sink = Arc::clone(&updates);
    let scope = workspace_tools::ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: root,
        socket: Some(socket),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::default(),
        host_request: Box::new(|method, _, _| panic!("unexpected host request {method}")),
        update: Box::new(move |u| {
            sink.lock().unwrap().push(u);
            Ok(())
        }),
    };
    let (tx, rx) = mpsc::channel();
    let turn = start_inner(pending, Some(scope), None, None, None, move |r| {
        tx.send(r).unwrap();
    })
    .unwrap();
    let (text, _) = rx.recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
    assert_eq!(text, "Read all.");
    drop(turn);
    let last = model_handle.join().unwrap();
    let tool_rows: Vec<&Value> = last["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["role"] == "tool")
        .collect();
    assert_eq!(tool_rows.len(), 4);
    for (i, row) in tool_rows.iter().enumerate() {
        assert_eq!(
            row["tool_call_id"],
            format!("r{i}"),
            "results keep call order"
        );
        let content = row["content"].as_str().unwrap();
        assert!(content.contains(&format!("body of f{i}.rs")), "{content}");
    }
    let updates = updates.lock().unwrap();
    for i in 0..4 {
        assert!(
            updates
                .iter()
                .any(|u| u["toolCallId"] == format!("r{i}") && u["status"] == "completed")
        );
    }
}

#[test]
fn stop_ends_every_in_flight_parallel_read() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    // Five must overlap but at most four run: the reads hang until Stop.
    let socket = barrier_editor(root.clone(), 5);
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let pending = request(
        format!("http://{}/v1", model.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    std::thread::spawn(move || {
        let calls: Vec<Value> = (0..4)
            .map(|i| {
                call(
                    &format!("r{i}"),
                    "search",
                    &json!({"action":"read","path":format!("f{i}.rs")}),
                )
            })
            .collect();
        let batch =
            json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":calls}}]});
        let _ = model_turn(&model, &batch);
    });
    let (started, running) = mpsc::channel();
    let scope = workspace_tools::ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: root,
        socket: Some(socket),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::default(),
        host_request: Box::new(|method, _, _| panic!("unexpected host request {method}")),
        update: Box::new(move |u| {
            if u["status"] == "in_progress" {
                let _ = started.send(());
            }
            Ok(())
        }),
    };
    let (tx, rx) = mpsc::channel();
    let turn = start_inner(pending, Some(scope), None, None, None, move |r| {
        tx.send(r).unwrap();
    })
    .unwrap();
    for _ in 0..4 {
        running.recv_timeout(Duration::from_secs(10)).unwrap();
    }
    turn.cancel();
    let outcome = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(outcome.unwrap_err().to_string(), "Turn cancelled");
}
