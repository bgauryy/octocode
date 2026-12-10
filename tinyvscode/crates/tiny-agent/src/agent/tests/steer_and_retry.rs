//! Steer messages join the running turn at a round boundary (also right after a closing
//! answer), and provider retries are announced before the agent waits.

use super::*;

fn steer_scope(updates: Arc<Mutex<Vec<Value>>>) -> workspace_tools::ToolScope {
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
        host_request: Box::new(|method, _, _| bail_host(method)),
        update: Box::new(move |u| {
            updates.lock().unwrap().push(u);
            Ok(())
        }),
    }
}

fn bail_host(method: &str) -> Result<Value> {
    anyhow::bail!("unexpected host request {method}")
}

#[test]
fn a_steer_sent_while_the_model_answers_continues_the_same_turn_with_the_new_message() {
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let pending = request(
        format!("http://{}/v1", model.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let (go, gate) = mpsc::channel::<()>();
    let model_handle = std::thread::spawn(move || {
        // Answer the first request only after the steer is queued.
        gate.recv().unwrap();
        let first = json!({"choices":[{"finish_reason":"stop","message":{"content":"Plan A."}}]});
        let _ = model_turn(&model, &first);
        let second =
            json!({"choices":[{"finish_reason":"stop","message":{"content":"Plan B, as asked."}}]});
        model_turn(&model, &second)
    });
    let updates = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = mpsc::channel();
    let turn = start_inner(
        pending,
        Some(steer_scope(Arc::clone(&updates))),
        None,
        None,
        None,
        move |r| tx.send(r).unwrap(),
    )
    .unwrap();
    turn.0
        .lock()
        .unwrap()
        .steer
        .push("Use plan B instead".into());
    go.send(()).unwrap();
    let (text, exchange) = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    assert_eq!(text, "Plan B, as asked.");
    let second = model_handle.join().unwrap();
    let rows = second["messages"].as_array().unwrap();
    let n = rows.len();
    assert_eq!(rows[n - 2], json!({"role":"assistant","content":"Plan A."}));
    assert_eq!(
        rows[n - 1],
        json!({"role":"user","content":"Use plan B instead"})
    );
    assert_eq!(
        exchange,
        vec![json!({"role":"assistant","content":"Plan A."})]
    );
    let updates = updates.lock().unwrap();
    assert!(
        updates
            .iter()
            .any(|u| u["sessionUpdate"] == workspace_tools::steer::STEERED
                && u["text"] == "Use plan B instead")
    );
    assert!(
        updates
            .iter()
            .any(|u| u["sessionUpdate"] == "agent_message_chunk"
                && u["content"]["text"] == "Plan A.")
    );
    drop(turn);
}

#[test]
fn a_rate_limited_request_announces_its_retry_before_waiting() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let req = request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let server = std::thread::spawn(move || {
        let _ = model_response(
            &listener,
            &json!({"error":"slow down"}),
            "429 Too Many Requests",
        );
        let ok = json!({"choices":[{"finish_reason":"stop","message":{"content":"done"}}]});
        model_turn(&listener, &ok)
    });
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&notices);
    let state = Mutex::new(State {
        notice: Some(Arc::new(move |u| {
            sink.lock().unwrap().push(u);
            Ok(())
        })),
        ..State::default()
    });
    assert_eq!(transport::send(&req, &state).unwrap(), "done");
    server.join().unwrap();
    let notices = notices.lock().unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0]["sessionUpdate"], "_tinyeditor/retry");
    assert_eq!(notices[0]["attempt"], 2);
    assert_eq!(notices[0]["maxAttempts"], 5);
    assert_eq!(notices[0]["reason"], "rate_limited");
    assert!(notices[0]["retryInMs"].as_u64().unwrap() >= 300);
}

#[test]
fn retry_now_ends_a_long_backoff_at_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let req = request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let server = std::thread::spawn(move || {
        // The provider asks for the longest backoff the transport honors (5 s).
        let slow = "429 Too Many Requests\r\nRetry-After: 30";
        let _ = model_response(&listener, &json!({"error":"slow down"}), slow);
        let ok = json!({"choices":[{"finish_reason":"stop","message":{"content":"done"}}]});
        model_turn(&listener, &ok)
    });
    let (announced, retrying) = mpsc::channel();
    let state = Arc::new(Mutex::new(State {
        notice: Some(Arc::new(move |u| {
            let _ = announced.send(u["retryInMs"].as_u64());
            Ok(())
        })),
        ..State::default()
    }));
    let worker = Arc::clone(&state);
    let started = std::time::Instant::now();
    let turn = std::thread::spawn(move || transport::send(&req, &worker));
    let wait = retrying
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    // The provider's own Retry-After is kept whole, not cut short to be refused again.
    assert_eq!(wait, 30_000);
    // What the agent does on `_tinyeditor/retry/now`, once the backoff is running.
    loop {
        let mut st = state.lock().unwrap();
        if st.retry.pending {
            st.retry.now = true;
            break;
        }
        drop(st);
        std::thread::yield_now();
    }
    assert_eq!(turn.join().unwrap().unwrap(), "done");
    assert!(
        started.elapsed() < Duration::from_millis(wait),
        "the retry went out before its backoff ended"
    );
    server.join().unwrap();
    let st = state.lock().unwrap();
    assert!(!st.retry.pending && !st.retry.now);
}
