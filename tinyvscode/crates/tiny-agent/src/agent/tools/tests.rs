use super::*;

#[test]
fn approval_arriving_after_cancellation_cannot_dispatch() {
    let state = Mutex::new(State::default());
    let mut statuses = Vec::new();
    let (updates, received) = std::sync::mpsc::channel();
    let mut scope = ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: "/workspace".to_owned(),
        socket: Some(PathBuf::new()),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: std::sync::Arc::default(),
        host_request: Box::new(|method, _, state| {
            assert_eq!(method, "session/request_permission");
            state.lock().unwrap().cancelled = true;
            Ok(json!({"outcome":{"outcome":"selected","optionId":"allow"}}))
        }),
        update: Box::new(move |update| Ok(updates.send(update)?)),
    };
    // Ordinary edits are allowed; explicitly guard this path to exercise approval races.
    scope
        .permissions
        .lock()
        .unwrap()
        .guard_glob("source.rs")
        .unwrap();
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
        &History(dir.path().to_path_buf(), None),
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
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: dir.path().to_string_lossy().into_owned(),
        socket: Some(address),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::default(),
        host_request: Box::new(move |method, _, _| {
            assert_eq!(method, "session/request_permission");
            active.store(false, Ordering::Release);
            Ok(json!({"outcome":{"outcome":"selected","optionId":"allow"}}))
        }),
        update: Box::new(|_| Ok(())),
    };
    // Ordinary edits are allowed; explicitly guard this path to exercise approval races.
    scope
        .permissions
        .lock()
        .unwrap()
        .guard_glob("source.rs")
        .unwrap();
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

#[cfg(unix)]
pub(in crate::agent) fn governed_external(
    catalog: &mut Catalog,
    server: &str,
    tool: &str,
    args: &Value,
    state: &Mutex<State>,
    allow: bool,
) -> Result<Value> {
    let mut scope = ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: "/workspace".into(),
        socket: None,
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: std::sync::Arc::default(),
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
            name: "mcp",
            args: json!({"type":"call","server":server,"tool":tool,"arguments":args}),
        },
        state,
        &crate::direct::tests::request(String::new(), crate::direct::Wire::OpenAiChat),
    )
}

#[test]
fn debug_approval_after_cancellation_cannot_start_adapter() {
    let state = Mutex::new(State::default());
    let mut statuses = Vec::new();
    let (updates, received) = std::sync::mpsc::channel();
    let mut scope = ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: "/workspace".to_owned(),
        socket: Some(PathBuf::new()),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: std::sync::Arc::default(),
        host_request: Box::new(|method, _, state| {
            assert_eq!(method, "session/request_permission");
            state.lock().unwrap().cancelled = true;
            Ok(json!({"outcome":{"outcome":"selected","optionId":"allow"}}))
        }),
        update: Box::new(move |update| Ok(updates.send(update)?)),
    };
    let call = ToolCall {
        id: "one",
        name: "debug",
        args: json!({"action":"start","adapter":"python3 -m debugpy.adapter","arguments":{}}),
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

/// A prompt's size counts what Anthropic read from and wrote to its cache, so a well-cached
/// conversation still triggers compaction; `OpenAI`'s `prompt_tokens` already includes it.
#[test]
fn prompt_size_counts_cached_input() {
    let anthropic = json!({"input_tokens":12,"cache_read_input_tokens":90_000,"cache_creation_input_tokens":3_000});
    assert_eq!(prompt_tokens(&anthropic), Some(93_012));
    let openai =
        serde_json::json!({"prompt_tokens":5_000,"prompt_tokens_details":{"cached_tokens":4_000}});
    assert_eq!(prompt_tokens(&openai), Some(5_000));
}
