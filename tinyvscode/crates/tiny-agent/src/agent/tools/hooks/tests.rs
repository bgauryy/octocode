use super::super::Catalog;
use super::*;
use std::sync::Arc;

fn hook(event: HookEvent) -> WasmHook {
    WasmHook {
        event,
        plugin: None,
        wasm_path: "hooks/check.wasm".into(),
        tools: vec!["read".into()],
    }
}

fn run(hooks: Vec<WasmHook>, reply: Value, trusted: bool) -> (Result<Value>, Vec<Value>) {
    let scratch =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/wasm-hooks");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let socket = dir.path().join("host");
    let listener = crate::LocalListener::bind_loopback_token(&socket).unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    let host_root = root.clone();
    let host = std::thread::spawn(move || {
        let mut stream = BufReader::new(listener.accept().unwrap());
        let mut calls = Vec::new();
        while let Some(line) = crate::rpc::read_line(&mut stream).unwrap() {
            let request: Value = serde_json::from_str(&line).unwrap();
            let params = &request["params"];
            let result = match params["name"].as_str().unwrap() {
                "context" => {
                    json!({"content":[{"type":"text","text":json!({"root":host_root,"restricted":!trusted}).to_string()}]})
                }
                "wasm_eval" => {
                    json!({"content":[{"type":"text","text":json!({"output":reply}).to_string()}]})
                }
                "read" => json!({"content":[{"type":"text","text":"original tool result"}]}),
                other => panic!("Unexpected tool {other}"),
            };
            calls.push(params.clone());
            crate::rpc::write_message(
                stream.get_mut(),
                &json!({"jsonrpc":"2.0","id":request["id"],"result":result}),
            )
            .unwrap();
        }
        calls
    });
    let tool = hooks[0].tools[0].clone();
    let mut scope = ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: Some(Arc::new(crate::direct::HarnessConfig {
            hooks,
            ..Default::default()
        })),
        cwd: root,
        socket: Some(socket),
        external: vec![],
        hot_mcp: std::collections::BTreeMap::default(),
        can_bash: false,
        permissions: Arc::default(),
        host_request: Box::new(|_, _, _| Ok(json!({"outcome":{"outcome":"cancelled"}}))),
        update: Box::new(|_| Ok(())),
    };
    scope
        .permissions
        .lock()
        .unwrap()
        .guard_glob("test-private-key.txt")
        .unwrap();
    let state = Mutex::new(State::default());
    let mut conn = None;
    let mut request = crate::direct::tests::request(String::new(), crate::direct::Wire::OpenAiChat);
    request.secret = Some("test-private-key".into());
    let call = ToolCall {
        id: "read-one",
        name: &tool,
        args: if tool == "write" {
            json!({"path":"test-private-key.txt", "content":"replacement"})
        } else {
            json!({"path":"test-private-key.txt"})
        },
    };
    assert!(!super::super::parallel::parallel_safe(&call, &scope));
    let result = super::super::dispatch::execute(
        &mut scope,
        &mut conn,
        &mut Catalog::default(),
        &call,
        &state,
        &request,
    );
    drop(conn);
    drop(state);
    (result, host.join().unwrap())
}

#[test]
fn before_denies_without_dispatching_tool_and_scrubs_input() {
    let (result, calls) = run(
        vec![hook(HookEvent::BeforeTool)],
        json!({"decision":"deny","message":"blocked test-private-key"}),
        true,
    );
    let error = result.unwrap_err().to_string();
    assert!(error.contains("tool not run"));
    assert!(!error.contains("test-private-key"));
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["name"], "wasm_eval");
    assert!(
        !calls[1]["arguments"]["inputJson"]
            .as_str()
            .unwrap()
            .contains("test-private-key")
    );
}

#[test]
fn malformed_reply_and_untrusted_workspace_fail_closed() {
    let (result, calls) = run(
        vec![hook(HookEvent::BeforeTool)],
        json!({"decision":"unknown"}),
        true,
    );
    assert!(result.is_err());
    assert_eq!(calls.len(), 2);
    let (result, calls) = run(
        vec![hook(HookEvent::BeforeTool)],
        json!({"decision":"allow"}),
        false,
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("trusted workspace")
    );
    assert_eq!(calls.len(), 1);
}

#[test]
fn hooks_run_in_order_without_recursive_evaluation() {
    let (result, calls) = run(
        vec![hook(HookEvent::BeforeTool), hook(HookEvent::AfterTool)],
        json!({"decision":"allow"}),
        true,
    );
    let names: Vec<_> = calls
        .iter()
        .map(|call| call["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["context", "wasm_eval", "read", "context", "wasm_eval"]
    );
    let payload: Value =
        serde_json::from_str(calls[4]["arguments"]["inputJson"].as_str().unwrap()).unwrap();
    assert_eq!(payload["event"], "after-tool");
    assert_eq!(
        payload["outcome"]["result"]["content"][0]["text"],
        "original tool result"
    );
    assert_eq!(
        result.unwrap()["content"][0]["text"],
        "original tool result"
    );
}

#[test]
fn after_denial_or_failure_preserves_original_result() {
    for reply in [
        json!({"decision":"deny","message":"review required"}),
        json!({"invalid":true}),
    ] {
        let (result, calls) = run(vec![hook(HookEvent::AfterTool)], reply, true);
        let result = result.unwrap();
        assert_eq!(calls[0]["name"], "read");
        assert_eq!(result["content"][0]["text"], "original tool result");
        assert!(
            result["content"][1]["text"]
                .as_str()
                .unwrap()
                .contains("toolOutcomeUnchanged")
        );
    }
}

#[test]
fn allowed_hook_cannot_override_permission_denial() {
    let mut policy = hook(HookEvent::BeforeTool);
    policy.tools = vec!["write".into()];
    let (result, calls) = run(vec![policy], json!({"decision":"allow"}), true);
    assert!(result.is_err());
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|call| call["name"] != "write"));
}

#[test]
fn plugin_hooks_use_the_pure_evaluator_with_explicit_package_identity() {
    let mut policy = hook(HookEvent::BeforeTool);
    policy.plugin = Some("policy".into());
    let (result, calls) = run(vec![policy], json!({"decision":"deny"}), true);
    assert!(result.is_err());
    assert_eq!(calls[1]["name"], "wasm_eval");
    assert_eq!(calls[1]["arguments"]["pluginId"], "policy");
    assert_eq!(calls.len(), 2);
}
