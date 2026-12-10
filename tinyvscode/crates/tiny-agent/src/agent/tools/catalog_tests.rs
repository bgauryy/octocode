//! The attached editor owns available plugins. Consent and the pinned root govern dispatch.
use super::*;
use crate::direct::{Message, Wire};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn editor_catalog_is_stable_and_dispatches_only_approved_plugin_calls() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let socket = dir.path().join("plugin");
    let root = dir.path().canonicalize().unwrap();
    let cwd = root.to_str().unwrap().to_owned();
    let host_root = cwd.clone();
    let listener = crate::LocalListener::bind_loopback_token(&socket).unwrap();
    let name = "plugin__radar__todos";
    let expected_args = json!({"tag":"FIXME"});
    let args = expected_args.clone();
    let handler = std::thread::spawn(move || {
        let mut stream = BufReader::new(listener.accept().unwrap());
        // Denied request must never reach the connector. Approval causes a fresh trust check.
        for expected in ["tools/list", "context", name] {
            let frame: Value =
                serde_json::from_str(&rpc::read_line(&mut stream).unwrap().unwrap()).unwrap();
            let result = if expected == "tools/list" {
                assert_eq!(frame["method"], expected);
                json!({"tools":[{"name":name,"description":"Find TODOs","inputSchema":{"type":"object","properties":{"tag":{"type":"string"}}}}]})
            } else {
                assert_eq!(frame["method"], "tools/call");
                assert_eq!(frame["params"]["name"], expected);
                if expected == "context" {
                    json!({"content":[{"type":"text","text":json!({"restricted":false,"root":host_root}).to_string()}]})
                } else {
                    assert_eq!(frame["params"]["arguments"], args);
                    json!({"content":[{"type":"text","text":"one result"}]})
                }
            };
            rpc::write_message(
                stream.get_mut(),
                &rpc::response(frame["id"].clone(), result),
            )
            .unwrap();
        }
    });
    let allow = Arc::new(AtomicBool::new(false));
    let consent = allow.clone();
    let mut scope = ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: Some(Arc::new(crate::direct::HarnessConfig {
            http_servers: vec![],
            default_model: "fixture".into(),
            models: vec!["fixture".into()],
            personal_home: root,
            anthropic_cache_one_hour: false,
            ..crate::direct::HarnessConfig::default()
        })),
        cwd,
        socket: Some(socket),
        external: vec![],
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: true,
        permissions: Arc::default(),
        host_request: Box::new(move |method, p, _| {
            assert_eq!(method, "session/request_permission");
            assert!(p["toolCall"]["title"].as_str().unwrap().contains(name));
            Ok(
                json!({"outcome":{"outcome":"selected","optionId":if consent.load(Ordering::Relaxed) {"allow"} else {"deny"}}}),
            )
        }),
        update: Box::new(|_| Ok(())),
    };
    let state = Mutex::new(State::default());
    let mut connector = None;
    let mut catalog = scope.catalog(true, &mut connector, &state).unwrap();
    let list = catalog.list_mcp(&json!({"server":"tinyeditor"})).unwrap();
    let tool = &list["tools"][0];
    assert_eq!(tool["name"], name);
    assert_eq!(tool["inputSchema"]["properties"]["tag"]["type"], "string");
    let call = ToolCall {
        id: "call",
        name: "mcp",
        args: json!({"type":"call","server":"tinyeditor","tool":name,"arguments":expected_args}),
    };
    stable_prefix(&scope, name);
    let req = crate::direct::tests::request(String::new(), Wire::OpenAiChat);
    let mut invoke = || {
        execute(
            &mut scope,
            &mut connector,
            &mut catalog,
            &call,
            &state,
            &req,
        )
    };
    assert!(invoke().unwrap_err().to_string().contains("denied"));
    allow.store(true, Ordering::Relaxed);
    assert!(invoke().unwrap().to_string().contains("one result"));
    handler.join().unwrap();
}

fn stable_prefix(scope: &ToolScope, name: &str) {
    let plain = Catalog::default();
    let mut with_ocr = Catalog::default();
    with_ocr.register_editor_offered(&serde_json::json!({"tools": [{"name": "ocr"}]}));
    for catalog in [&plain, &with_ocr] {
        stable_prefix_with(scope, name, catalog);
    }
}

fn stable_prefix_with(scope: &ToolScope, name: &str, catalog: &Catalog) {
    for wire in [
        Wire::OpenAiChat,
        Wire::AnthropicMessages {
            adaptive_thinking: true,
        },
        Wire::GeminiGenerateContent,
    ] {
        let mut req = crate::direct::tests::request(String::new(), wire);
        let mut prefix = None;
        for changes in [
            vec![],
            vec![
                Message::Assistant("answer".into()),
                Message::User("continue".into()),
            ],
            vec![Message::Checkpoint {
                covered: 2,
                bytes: None,
                summary: "summary".into(),
            }],
        ] {
            req.messages.extend(changes);
            let projected = crate::direct::compact::projection(&req.messages);
            let mut body = wire.body(&req.model, &projected);
            register_tools(scope, &req, &mut body, true, catalog);
            let entries = if matches!(wire, Wire::GeminiGenerateContent) {
                &body["tools"][0]["functionDeclarations"]
            } else {
                &body["tools"]
            };
            let names: Vec<_> = entries
                .as_array()
                .unwrap()
                .iter()
                .map(|tool| {
                    let function = tool.get("function").unwrap_or(tool);
                    function["name"].as_str().unwrap()
                })
                .collect();
            assert_eq!(
                names,
                [
                    "skill", "memory", "a2a", "mcp", "bash", "swarm", "plan", "compact", "ask",
                    "search", "edit", "debug", "lsp", "open", "codemod"
                ]
            );
            assert!(!body["tools"].to_string().contains(name));
            let search = body["tools"]
                .to_string()
                .contains(r#""enum":["read","ocr","search","context"]"#);
            assert_eq!(
                search,
                catalog.editor_offers("ocr"),
                "ocr only where offered"
            );
            let signature = json!([
                body["tools"],
                body["system"],
                body["systemInstruction"],
                if matches!(wire, Wire::OpenAiChat) {
                    body["messages"][0].clone()
                } else {
                    Value::Null
                }
            ]);
            assert_eq!(prefix.get_or_insert_with(|| signature.clone()), &signature);
        }
    }
}
