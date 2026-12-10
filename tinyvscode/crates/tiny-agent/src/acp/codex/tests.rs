use super::bridge::Bridge;
use super::*;
use std::io::Cursor;

fn records(rows: &[Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for r in rows {
        rpc::write_message(&mut bytes, r).unwrap();
    }
    bytes
}

#[test]
fn handshake_confirms_api_account_before_listing_models() {
    for route in ["apiKey", "chatgpt"] {
        let fixture = records(&[
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"type":"apiKey"}}),
            json!({"id":3,"result":{"account":{"type":route}}}),
            json!({"id":4,"result":{"data":[]}}),
        ]);
        let mut sent = Vec::new();
        assert_eq!(
            handshake(&mut sent, &mut Cursor::new(fixture), "mock-key").is_ok(),
            route == "apiKey"
        );
        let text = std::str::from_utf8(&sent).unwrap();
        assert_eq!(text.contains("model/list"), route == "apiKey");
        assert!(!text.contains("thread/start"));
        assert_eq!(text.matches("mock-key").count(), 1);
    }
}

#[test]
fn model_catalog_reads_every_page_and_excludes_hidden_entries() {
    let fixture = records(&[
        json!({"id":1,"result":{}}),
        json!({"id":2,"result":{"type":"apiKey"}}),
        json!({"id":3,"result":{"account":{"type":"apiKey"}}}),
        json!({"id":4,"result":{"data":[{"id":"ui-id","model":"vendor-id","displayName":"Display"},{"model":"hidden","hidden":true}],"nextCursor":"second"}}),
        json!({"id":4,"result":{"data":[{"model":"other","displayName":"Other"}],"nextCursor":null}}),
    ]);
    let mut out = Vec::new();
    let catalog = handshake(&mut out, &mut Cursor::new(fixture), "fixture-key").unwrap();
    assert_eq!(
        catalog,
        [
            ("vendor-id".into(), "Display".into()),
            ("other".into(), "Other".into())
        ]
        .into()
    );
    let requests = String::from_utf8(out).unwrap();
    assert!(requests.contains(r#""cursor":"second""#));
}

#[test]
fn turn_and_permission_remain_bound_to_their_origin() {
    let root = std::env::current_dir().unwrap().canonicalize().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut b = Bridge::new(
        root.clone(),
        "fixture",
        "test-secret".into(),
        sessions::Sessions::open(dir.path(), "test-secret", &[]).unwrap(),
    );
    b.editor(&json!({"id":1,"method":"initialize","params":{"protocolVersion":1}}))
        .unwrap();
    let new = b
        .editor(&json!({"id":2,"method":"session/new","params":{"cwd":root}}))
        .unwrap();
    assert_eq!(new[0].1["method"], "thread/start");
    assert_eq!(new[0].1["params"]["modelProvider"], "openai");
    let bound = b
        .server(&json!({"id":new[0].1["id"],"result":{"thread":{"id":"thread1"}}}))
        .unwrap();
    assert_eq!(bound[0].1["result"]["sessionId"], "thread1");
    let start=b.editor(&json!({"id":3,"method":"session/prompt","params":{"sessionId":"thread1","prompt":[{"type":"text","text":"hello"}]}})).unwrap();
    b.server(&json!({"id":start[0].1["id"],"result":{"turn":{"id":"turn1"}}}))
        .unwrap();
    let mut delta = json!({"method":"item/agentMessage/delta","params":{"threadId":"thread1","turnId":"stale","delta":"answer"}});
    assert!(b.server(&delta).unwrap().is_empty());
    delta["params"]["turnId"] = json!("turn1");
    assert_eq!(
        b.server(&delta).unwrap()[0].1["params"]["update"]["content"]["text"],
        "answer"
    );
    let permission=b.server(&json!({"id":11,"method":"item/commandExecution/requestApproval","params":{"threadId":"thread1","turnId":"turn1","itemId":"tool","command":"echo fixture"}})).unwrap();
    let response=b.editor(&json!({"id":permission[0].1["id"],"result":{"outcome":{"outcome":"selected","optionId":"allow"}}})).unwrap();
    assert_eq!(
        response[0].1,
        json!({"id":11,"result":{"decision":"accept"}})
    );
    let cancel = b
        .editor(&json!({"method":"session/cancel","params":{"sessionId":"thread1"}}))
        .unwrap();
    assert_eq!(
        cancel[0].1["params"],
        json!({"threadId":"thread1","turnId":"turn1"})
    );
    assert!(b.server(&delta).unwrap().is_empty());
    let usage = |turn: &str, input: u64| json!({"method":"thread/tokenUsage/updated","params":{"threadId":"thread1","turnId":turn,"tokenUsage":{"total":{"inputTokens":input,"outputTokens":5,"cachedInputTokens":2},"last":{"inputTokens":input,"outputTokens":5,"cachedInputTokens":2}}}});
    b.server(&usage("turn1", 20)).unwrap();
    b.server(&usage("wrong-turn", 900)).unwrap();
    let finished=b.server(&json!({"method":"turn/completed","params":{"threadId":"thread1","turn":{"id":"turn1","status":"interrupted"}}})).unwrap();
    let r = crate::usage::TurnUsage::from_metadata(&finished[0].1["result"]).unwrap();
    assert_eq!(r.input.tokens, Some(20));
    assert!(r.partial_turn);
    assert!(r.cache_write.tokens.is_none());
    assert_eq!(finished[0].1["id"], 3);
    assert_eq!(finished[0].1["result"]["stopReason"], "cancelled");
}

#[test]
fn resume_needs_the_acknowledged_binding_and_same_account() {
    let scope = tempfile::tempdir().unwrap();
    let root = std::env::current_dir().unwrap().canonicalize().unwrap();
    let account = |key| sessions::Sessions::open(scope.path(), key, &[]).unwrap();
    let first = account("key-a");
    let id = "thread-durable";
    let guard = first.lock(id, true).unwrap();
    assert!(first.lock(id, false).is_err());
    assert!(!account("key-b").bound(id));
    assert!(!first.bound("../thread-durable"));
    drop(guard);
    let mut b = Bridge::new(root.clone(), "fixture", "key-a".into(), account("key-a"));
    b.editor(&json!({"id":1,"method":"initialize","params":{"protocolVersion":1}}))
        .unwrap();
    let load = |id| json!({"id":2,"method":"session/load","params":{"cwd":root,"sessionId":id}});
    assert!(
        b.editor(&load("other-thread")).unwrap()[0]
            .1
            .get("error")
            .is_some()
    );
    let ask = b.editor(&load(id)).unwrap();
    assert_eq!(ask[0].1["method"], "thread/resume", "{}", ask[0].1);
    let turn = json!({"items":[{"type":"userMessage","content":[{"type":"text","text":"prior request"}]},{"type":"agentMessage","text":"prior answer"}]});
    let reply=b.server(&json!({"id":ask[0].1["id"],"result":{"thread":{"id":id,"cwd":root,"modelProvider":"openai","turns":[turn]}}})).unwrap();
    let text: Vec<_> = reply
        .iter()
        .filter_map(|(_, msg)| {
            msg.pointer("/params/update/content/text")
                .and_then(Value::as_str)
        })
        .collect();
    assert_eq!(text, ["prior request", "prior answer"]);
    assert_eq!(reply.last().unwrap().1["id"], 2);
}

#[test]
fn codex_advertises_only_exact_personal_mcp_wrappers() {
    let dir = tempfile::tempdir().unwrap();
    let expected = crate::acp::ExternalMcpServer {
        name: "catalog".into(),
        command: "/fixture/tinyeditor".into(),
        args: vec![
            "--mcp-server".into(),
            "catalog".into(),
            "revision".into(),
            "/personal".into(),
        ],
        env: vec![("TINYEDITOR_MCP_RELAY".into(), "/approved.sock".into())],
    };
    let allowed = crate::acp::build_mcp_servers(None, None, std::slice::from_ref(&expected));
    let state = sessions::Sessions::open(dir.path(), "fixture", &[expected]).unwrap();
    let good = state.config(&allowed).unwrap();
    assert_eq!(
        good["mcp_servers"]["catalog"]["env"]["TINYEDITOR_MCP_RELAY"],
        "/approved.sock"
    );
    for altered in [
        json!({"name":"catalog","command":"/bin/sh","args":[],"env":[]}),
        {
            let mut changed = allowed[0].clone();
            changed["env"][0]["value"] = json!("/rogue.sock");
            changed
        },
        {
            let mut changed = allowed[0].clone();
            changed["args"][2] = json!("stale-revision");
            changed
        },
    ] {
        assert_eq!(
            state.config(&json!([altered])).unwrap()["mcp_servers"],
            json!({})
        );
    }
}

#[cfg(unix)]
#[test]
fn installed_process_protocol_runs_a_complete_offline_turn() {
    use std::os::unix::{fs::PermissionsExt, net::UnixStream};
    use std::{fs, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("codex-fixture");
    fs::write(&bin,r#"#!/bin/sh
set -eu
[ "$1" = app-server ]
[ -n "$CODEX_HOME" ]
[ -z "${OPENAI_API_KEY:-}" ]
[ "$5" = 'cli_auth_credentials_store="ephemeral"' ]
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) echo '{"id":1,"result":{}}';;
    *'"method":"initialized"'*) ;;
    *'"method":"account/login/start"'*'') case "$line" in *'"apiKey":"fixture-only"'*) echo '{"id":2,"result":{"type":"apiKey"}}';; *) exit 2;; esac;;
    *'"method":"account/read"'*) echo '{"id":3,"result":{"account":{"type":"apiKey"}}}';;
    *'"method":"model/list"'*) echo '{"id":4,"result":{"data":[]}}';;
    *'"method":"thread/start"'*) echo '{"id":5,"result":{"thread":{"id":"local-fixture"}}}';;
    *'"method":"turn/start"'*) echo '{"id":6,"result":{"turn":{"id":"turn"}}}'
      echo '{"method":"item/agentMessage/delta","params":{"threadId":"local-fixture","turnId":"turn","delta":"Offline answer"}}'
      echo '{"method":"item/started","params":{"threadId":"local-fixture","turnId":"turn","item":{"id":"shell","type":"commandExecution","command":"echo output"}}}'
      echo '{"method":"item/commandExecution/outputDelta","params":{"threadId":"local-fixture","turnId":"turn","itemId":"shell","delta":"streamed output"}}'
      echo '{"method":"item/completed","params":{"threadId":"local-fixture","turnId":"turn","item":{"id":"shell","type":"commandExecution","exitCode":0}}}'
      echo '{"method":"thread/tokenUsage/updated","params":{"threadId":"local-fixture","turnId":"turn","tokenUsage":{"total":{"inputTokens":80,"cachedInputTokens":20,"outputTokens":11,"reasoningOutputTokens":8,"totalTokens":91},"last":{"inputTokens":80,"cachedInputTokens":20,"outputTokens":11,"reasoningOutputTokens":8,"totalTokens":91}}}}'
      echo '{"method":"turn/completed","params":{"threadId":"local-fixture","turn":{"id":"turn","status":"completed"}}}';;
    *) exit 3;;
  esac
done
"#).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let sessions = sessions::Sessions::open(dir.path(), "fixture-only", &[]).unwrap();
    let (mut client, worker) = UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut input = BufReader::new(client.try_clone().unwrap());
    let handle = std::thread::spawn(move || {
        let mut writer = worker.try_clone().unwrap();
        run(
            &bin,
            sessions,
            "fixture-only".into(),
            ModelProfile {
                default: "mock",
                allowed: &[],
            },
            BufReader::new(worker),
            &mut writer,
            || Ok(Some("fixture-only".into())),
        )
    });
    let mut request = |id, method: &str, params: Value| {
        rpc::write_message(
            &mut client,
            &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
        )
        .unwrap();
        serde_json::from_str::<Value>(&rpc::read_line(&mut input).unwrap().unwrap()).unwrap()
    };
    let init = request(1, "initialize", json!({"protocolVersion":1}));
    assert_eq!(init["result"]["protocolVersion"], 1);
    let session = request(
        2,
        "session/new",
        json!({"cwd":std::env::current_dir().unwrap(),"mcpServers":[]}),
    );
    let answer = request(
        3,
        "session/prompt",
        json!({"sessionId":session["result"]["sessionId"],"prompt":[{"type":"text","text":"hello"}]}),
    );
    assert_eq!(
        answer["params"]["update"]["content"]["text"],
        "Offline answer"
    );
    assert_shell_stream(&mut input);
    let end: Value = serde_json::from_str(&rpc::read_line(&mut input).unwrap().unwrap()).unwrap();
    assert_eq!(end["result"]["stopReason"], "end_turn");
    let report = crate::usage::TurnUsage::from_metadata(&end["result"]).unwrap();
    assert_eq!(
        report.label(),
        "Tokens · 80 in · 11 out · 20 cache read · — cache write"
    );
    assert_eq!(report.responses, None);
    client.shutdown(std::net::Shutdown::Both).unwrap();
    handle.join().unwrap().unwrap();
}

#[test]
fn advertised_model_switch_is_thread_local_and_lasts_across_resume() {
    let root = std::env::current_dir().unwrap().canonicalize().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let sessions = || sessions::Sessions::open(dir.path(), "key", &[]).unwrap();
    let mut bridge = Bridge::new(root.clone(), "first", "key".into(), sessions());
    bridge.catalog = [
        ("first".into(), "First".into()),
        ("second".into(), "Second".into()),
    ]
    .into();
    bridge
        .editor(&json!({"id":1,"method":"initialize","params":{"protocolVersion":1}}))
        .unwrap();
    for id in ["a", "b"] {
        let start = bridge
            .editor(&json!({"id":2,"method":"session/new","params":{"cwd":root}}))
            .unwrap();
        let result = bridge
            .server(&json!({"id":start[0].1["id"],"result":{"thread":{"id":id},"model":"first"}}))
            .unwrap();
        assert_eq!(
            result[0].1["result"]["configOptions"][0]["currentValue"],
            "first"
        );
    }
    let select = |model: &str| json!({"id":4,"method":"session/set_config_option","params":{"sessionId":"a","configId":"model","value":model}});
    assert!(
        bridge.editor(&select("unlisted")).unwrap()[0]
            .1
            .get("error")
            .is_some()
    );
    assert_eq!(
        bridge.editor(&select("second")).unwrap()[0].1["result"]["configOptions"][0]["currentValue"],
        "second"
    );
    let prompt = |thread: &str| json!({"id":5,"method":"session/prompt","params":{"sessionId":thread,"prompt":[{"type":"text","text":"hello"}]}});
    assert_eq!(
        bridge.editor(&prompt("b")).unwrap()[0].1["params"]["model"],
        "first"
    );
    let turn = bridge.editor(&prompt("a")).unwrap();
    assert_eq!(turn[0].1["params"]["model"], "second");
    assert!(
        bridge.editor(&select("first")).unwrap()[0]
            .1
            .get("error")
            .is_some()
    );
    let failed = bridge
        .server(&json!({"id":turn[0].1["id"],"error":{"code":-32602,"message":"rejected"}}))
        .unwrap();
    assert!(
        failed
            .iter()
            .any(
                |(_, r)| r["params"]["update"]["sessionUpdate"] == "config_option_update"
                    && r.pointer("/params/update/configOptions/0/currentValue")
                        == Some(&json!("first"))
            )
    );
    assert!(failed.iter().any(|(_, r)| r.get("error").is_some()));
    bridge.editor(&select("second")).unwrap();
    drop(bridge);
    let mut resumed = Bridge::new(root.clone(), "first", "key".into(), sessions());
    resumed.catalog = [
        ("first".into(), "First".into()),
        ("second".into(), "Second".into()),
    ]
    .into();
    resumed
        .editor(&json!({"id":1,"method":"initialize","params":{"protocolVersion":1}}))
        .unwrap();
    let load = resumed
        .editor(&json!({"id":2,"method":"session/load","params":{"cwd":root,"sessionId":"a"}}))
        .unwrap();
    assert_eq!(load[0].1["params"]["model"], "second");
    let ack=resumed.server(&json!({"id":load[0].1["id"],"result":{"model":"second","thread":{"id":"a","cwd":root,"modelProvider":"openai","turns":[]}}})).unwrap();
    assert_eq!(
        ack.last().unwrap().1["result"]["configOptions"][0]["currentValue"],
        "second"
    );
}

#[cfg(unix)]
fn assert_shell_stream(input: &mut impl BufRead) {
    let mut rows = Vec::new();
    for _ in 0..3 {
        let event: Value = serde_json::from_str(&rpc::read_line(input).unwrap().unwrap()).unwrap();
        assert_eq!(event["params"]["update"]["toolCallId"], "shell");
        rows.push(event["params"]["update"].clone());
    }
    assert_eq!(rows[0]["status"], "in_progress");
    assert_eq!(rows[1]["content"][0]["content"]["text"], "streamed output");
    assert_eq!(rows[2]["status"], "completed");
    assert_eq!(rows[2]["content"], rows[1]["content"]);
}
