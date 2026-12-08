use super::*;

#[test]
fn approval_arriving_after_cancellation_cannot_dispatch() {
    let state = Mutex::new(State::default());
    let mut statuses = Vec::new();
    let (updates, received) = std::sync::mpsc::channel();
    let mut scope = ToolScope {
        harness: None,
        cwd: "/workspace".to_owned(),
        socket: Some(PathBuf::new()),
        external: Vec::new(),
        can_bash: false,
        host_request: Box::new(|method, _, state| {
            assert_eq!(method, "session/request_permission");
            state.lock().unwrap().cancelled = true;
            Ok(json!({"outcome":{"outcome":"selected","optionId":"allow"}}))
        }),
        update: Box::new(move |update| Ok(updates.send(update)?)),
    };
    let call = ToolCall {
        id: "one",
        name: "write",
        args: json!({"path":"source.rs","content":"replacement"}),
    };
    let mut connector = None;
    let result = execute(
        &mut scope,
        &mut connector,
        &mut Catalog::default(),
        &call,
        &state,
        &crate::direct::tests::request(String::new(), crate::direct::Wire::OpenAiChat),
    );
    assert_eq!(result.unwrap_err().to_string(), "Turn cancelled");
    assert!(connector.is_none());
    statuses.extend(received.try_iter().map(|update| update["status"].clone()));
    assert_eq!(statuses, ["pending", "failed"]);
}

#[test]
fn a_key_revoked_while_waiting_for_approval_blocks_the_mutation() {
    use crate::direct::{binding::Binding, history::History};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&path).unwrap();
    let dir = tempfile::tempdir_in(path).unwrap();
    let active = Arc::new(AtomicBool::new(true));
    let probe = active.clone();
    let (_, binding) = Binding::prepare(
        &History(dir.path().to_path_buf()),
        Some("initial-key"),
        move || {
            Ok(probe
                .load(Ordering::Acquire)
                .then(|| "initial-key".to_owned()))
        },
    )
    .unwrap();
    let state = Mutex::new(State {
        binding: Some(binding),
        ..State::default()
    });
    let address = dir.path().join("caller");
    let listener = crate::LocalListener::bind_loopback_token(&address).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut scope = ToolScope {
        harness: None,
        cwd: dir.path().to_string_lossy().into_owned(),
        socket: Some(address),
        external: Vec::new(),
        can_bash: false,
        host_request: Box::new(move |method, _, _| {
            assert_eq!(method, "session/request_permission");
            active.store(false, Ordering::Release);
            Ok(json!({"outcome":{"outcome":"selected","optionId":"allow"}}))
        }),
        update: Box::new(|_| Ok(())),
    };
    let call = ToolCall {
        id: "one",
        name: "write",
        args: json!({"path":"source.rs","content":"replacement"}),
    };
    let result = execute(
        &mut scope,
        &mut None,
        &mut Catalog::default(),
        &call,
        &state,
        &crate::direct::tests::request(String::new(), crate::direct::Wire::OpenAiChat),
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("credential or profile changed")
    );
    assert!(listener.accept().is_err());
}

#[test]
fn delegation_previews_the_full_scope_and_requires_an_allowed_model_and_consent() {
    let request = crate::direct::tests::request(String::new(), crate::direct::Wire::OpenAiChat);
    let mut scope = ToolScope {
        cwd: "/workspace".into(),
        socket: Some(PathBuf::new()),
        external: Vec::new(),
        can_bash: false,
        harness: Some(std::sync::Arc::new(crate::direct::HarnessConfig {
            http_servers: Vec::new(),
            default_model: request.model.clone(),
            models: vec!["configured-child".into()],
            personal_home: "/personal".into(),
        })),
        host_request: Box::new(|method, params, _| {
            assert_eq!(method, "session/request_permission");
            let title = params["toolCall"]["title"].as_str().unwrap();
            for expected in ["configured-child", "Separate task", "Only this excerpt"] {
                assert!(title.contains(expected));
            }
            Ok(json!({"outcome":{"outcome":"selected","optionId":"deny"}}))
        }),
        update: Box::new(|_| Ok(())),
    };
    let mut call = ToolCall {
        id: "delegate1",
        name: "delegate",
        args: json!({"model":"configured-child","task":"Separate task","context":"Only this excerpt"}),
    };
    assert!(
        execute(
            &mut scope,
            &mut None,
            &mut Catalog::default(),
            &call,
            &Mutex::new(State::default()),
            &request
        )
        .unwrap_err()
        .to_string()
        .contains("denied")
    );
    call.args["model"] = json!("other-profile");
    assert!(extensions::preview(&call, &scope, &request).is_err());
    call.args["model"] = json!("configured-child");
    call.args["tools"] = json!(["bash"]);
    assert!(extensions::preview(&call, &scope, &request).is_err());
}

#[test]
fn managed_write_without_a_revision_is_create_only() {
    let payload = |args: &Value| {
        json!({
            "type":"function","id":"create","function":{"name":"write","arguments":args.to_string()}
        })
    };
    let create = payload(&json!({"path":"new.txt","content":"one"}));
    assert_eq!(
        ToolCall::parse(&create).unwrap().args["expectedRevision"],
        crate::window::ABSENT_REVISION
    );
    let revision = crate::window::file_revision(b"prior");
    let replace = payload(&json!({"path":"new.txt","content":"two","expectedRevision":revision}));
    assert_eq!(
        ToolCall::parse(&replace).unwrap().args["expectedRevision"],
        revision
    );
}

#[cfg(unix)]
pub(in crate::direct) fn governed_external(
    catalog: &mut Catalog,
    name: &str,
    args: &Value,
    state: &Mutex<State>,
    allow: bool,
) -> Result<Value> {
    let mut scope = ToolScope {
        harness: None,
        cwd: "/workspace".into(),
        socket: None,
        external: Vec::new(),
        can_bash: false,
        host_request: Box::new(move |method, preview, _| {
            assert_eq!(method, "session/request_permission");
            assert!(
                preview["toolCall"]["title"]
                    .as_str()
                    .unwrap()
                    .contains("MCP skill server")
            );
            Ok(
                json!({"outcome":{"outcome":"selected","optionId": if allow { "allow" } else { "deny" }}}),
            )
        }),
        update: Box::new(|_| Ok(())),
    };
    execute(
        &mut scope,
        &mut None,
        catalog,
        &ToolCall {
            id: "fixture",
            name,
            args: args.clone(),
        },
        state,
        &crate::direct::tests::request(String::new(), crate::direct::Wire::OpenAiChat),
    )
}

#[test]
fn approved_delegate_receives_only_the_shown_task_and_workspace_excerpt() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(
        root.join("AGENTS.md"),
        "Approved excerpt\nPrivate parent-only guidance.",
    )
    .unwrap();
    let socket = root.join("editor");
    let editor = crate::LocalListener::bind_loopback_token(&socket).unwrap();
    let cwd = root.to_str().unwrap().to_owned();
    let host_cwd = cwd.clone();
    let attached = std::thread::spawn(move || {
        let mut stream = BufReader::new(editor.accept().unwrap());
        let frame: Value =
            serde_json::from_str(&rpc::read_line(&mut stream).unwrap().unwrap()).unwrap();
        assert_eq!(frame["params"]["name"], "context");
        let content = json!({"root":host_cwd,"restricted":false}).to_string();
        rpc::write_message(
            stream.get_mut(),
            &rpc::response(
                frame["id"].clone(),
                json!({"content":[{"type":"text","text":content}]}),
            ),
        )
        .unwrap();
    });
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let parent = crate::direct::tests::request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        crate::direct::Wire::OpenAiChat,
    );
    let child = std::thread::spawn(move || {
        crate::direct::tests::model_turn(
            &listener,
            &json!({"choices":[{"message":{"content":"Checked."}}]}),
        )
    });
    let mut scope = ToolScope {
        cwd,
        socket: Some(socket),
        external: vec![],
        can_bash: false,
        harness: None,
        host_request: Box::new(|method, params, _| {
            assert_eq!(method, "session/request_permission");
            let title = params["toolCall"]["title"].as_str().unwrap();
            assert!(title.contains("Review") && title.contains("Approved excerpt"));
            Ok(json!({"outcome":{"outcome":"selected","optionId":"allow"}}))
        }),
        update: Box::new(|_| Ok(())),
    };
    let call = ToolCall {
        id: "delegate",
        name: "delegate",
        args: json!({"task":"Review","context":"Approved excerpt"}),
    };
    let result = execute(
        &mut scope,
        &mut None,
        &mut Catalog::default(),
        &call,
        &Mutex::new(State::default()),
        &parent,
    )
    .unwrap();
    assert!(result.to_string().contains("Checked."));
    let payload = child.join().unwrap();
    attached.join().unwrap();
    assert_eq!(
        payload["messages"][0]["content"],
        crate::direct::instructions::CHILD
    );
    assert_eq!(payload["messages"].as_array().unwrap().len(), 2);
    let shared: Value =
        serde_json::from_str(payload["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(shared, call.args);
    assert!(payload.get("tools").is_none());
    assert!(!payload.to_string().contains("parent-only"));
}
