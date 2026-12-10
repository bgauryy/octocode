use super::*;
use crate::direct::{CachePolicy, TurnOptions, tests::model_turn};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

#[test]
fn hybrid_and_prewarm_cache_controls_obey_anthropic_and_openai_invariants() {
    let anth = Wire::AnthropicMessages {
        adaptive_thinking: false,
    };
    let mut req = crate::direct::tests::request("https://api.anthropic.com/v1".into(), anth);
    req.options.cache_policy = CachePolicy::Hybrid;
    let mut body = req.wire.body(&req.model, &req.messages);
    body["tools"] = json!([{"name": "search"}]);
    super::super::instructions::prepend_note(&mut body, req.wire, "workspace note");
    super::super::instructions::cache_core_tools(&mut body, &req, 1);
    super::super::instructions::cache_workspace_notes(&mut body, &req, 1);
    super::super::instructions::conversation_cache(&req, &mut body);

    for ptr in [
        "/tools/0/cache_control/ttl",
        "/system/0/cache_control/ttl",
        "/messages/0/content/0/cache_control/ttl",
    ] {
        assert_eq!(body.pointer(ptr), Some(&json!("1h")));
    }
    assert_eq!(body["cache_control"], json!({"type": "ephemeral"}));

    let mut prewarm_req = req;
    prewarm_req.options.role = super::super::TurnRole::Prewarm;
    let mut pre_body = prewarm_req
        .wire
        .body(&prewarm_req.model, &prewarm_req.messages);
    super::super::instructions::conversation_cache(&prewarm_req, &mut pre_body);
    assert_eq!(pre_body["system"][0]["cache_control"]["ttl"], json!("1h"));
    assert!(pre_body.get("cache_control").is_none());

    let mut oai =
        crate::direct::tests::request("https://api.openai.com/v1".into(), Wire::OpenAiChat);
    oai.options.routing_key = Some("sticky-key".into());
    oai.options.cache_policy = CachePolicy::Long;
    let mut oai_body = oai.wire.body(&oai.model, &oai.messages);
    super::super::instructions::conversation_cache(&oai, &mut oai_body);
    assert_eq!(oai_body["prompt_cache_key"], json!("sticky-key"));
    assert_eq!(oai_body["prompt_cache_retention"], json!("24h"));
}

#[test]
fn openai_retention_rejection_automatically_retries_without_retention() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut req = crate::direct::tests::request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let server = std::thread::spawn(move || {
        // First request carries `prompt_cache_retention: "24h"` -> simulate 400 unsupported_parameter.
        let (mut s1, _) = listener.accept().unwrap();
        let mut r1 = BufReader::new(s1.try_clone().unwrap());
        let mut len = 0usize;
        loop {
            let mut line = String::new();
            r1.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                len = v.trim().parse().unwrap();
            }
        }
        let mut buf = vec![0; len];
        r1.read_exact(&mut buf).unwrap();
        let first: Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(first["prompt_cache_retention"], json!("24h"));
        let err = json!({"error":{"code":"unsupported_parameter","param":"prompt_cache_retention","message":"Unsupported parameter: prompt_cache_retention"}}).to_string();
        let hdr = format!(
            "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{err}",
            err.len()
        );
        write!(s1, "{hdr}").unwrap();
        drop((r1, s1));
        let ok = json!({"choices":[{"finish_reason":"stop","message":{"content":"ok"}}]});
        assert!(
            model_turn(&listener, &ok)
                .get("prompt_cache_retention")
                .is_none()
        );
    });
    req.options.cache_policy = CachePolicy::Long;
    let mut body = req.wire.body(&req.model, &req.messages);
    body["prompt_cache_retention"] = json!("24h");
    let reply = transport::send_tool_step(&req, &mut body, &Mutex::new(State::default())).unwrap();
    assert_eq!(req.wire.decode(&reply).unwrap(), "ok");
    server.join().unwrap();
}

#[test]
fn warm_follow_subagent_omits_tools_and_preserves_history() {
    for wire in [
        Wire::OpenAiChat,
        Wire::AnthropicMessages {
            adaptive_thinking: true,
        },
        Wire::GeminiGenerateContent,
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let scope_factory = || ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: None,
            cwd: "/workspace".into(),
            socket: None,
            external: Vec::new(),
            hot_mcp: std::collections::BTreeMap::new(),
            can_bash: false,
            permissions: Arc::default(),
            host_request: Box::new(|_, _, _| anyhow::bail!("no host requests allowed")),
            update: Box::new(|_| Ok(())),
        };
        let parent_messages = vec![
            Message::User("Initial context".into()),
            Message::Assistant("Recorded findings".into()),
        ];
        let mut sub_messages = parent_messages.clone();
        sub_messages.push(Message::User(
            subagent_turn_text("Audit edge cases", Some("src/lib.rs:10")).unwrap(),
        ));

        let parent_req = Request {
            options: TurnOptions::default(),
            wire,
            base_url: base.clone(),
            model: "fixture".into(),
            secret: Some("fixture-secret".into()),
            messages: {
                let mut m = parent_messages;
                m.push(Message::User("Next parent step".into()));
                m
            },
        };
        let sub_req = Request {
            options: TurnOptions {
                role: super::super::TurnRole::WarmSubagent,
                ..TurnOptions::default()
            },
            wire,
            base_url: base,
            model: "fixture".into(),
            secret: Some("fixture-secret".into()),
            messages: sub_messages,
        };

        let state = Mutex::new(State::default());
        let mut parent_scope = scope_factory();
        let parent_body = build_warm_body(&parent_req, &mut parent_scope, &state).unwrap();

        let server = std::thread::spawn(move || {
            let reply = match wire {
                Wire::OpenAiChat => {
                    json!({"choices":[{"finish_reason":"stop","message":{"content":"Subagent verdict"}}]})
                }
                _ => {
                    crate::direct::tests::native_tools::native_reply(wire, &[], "Subagent verdict")
                }
            };
            model_turn(&listener, &reply)
        });

        let mut sub_scope = scope_factory();
        let answer = run_warm_subagent(&sub_req, &mut sub_scope, &state).unwrap();
        assert_eq!(answer, "Subagent verdict");
        let sub_body = server.join().unwrap();

        // Tools, system instructions, thinking config, and all prior messages MUST match byte-for-byte!
        assert!(
            sub_body
                .get("tools")
                .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
        );
        assert_eq!(sub_body["system"], parent_body["system"]);
        assert_eq!(
            sub_body["systemInstruction"],
            parent_body["systemInstruction"]
        );
        assert_eq!(sub_body["thinking"], parent_body["thinking"]);
        let p_rows = parent_body[wire.rows_key()].as_array().unwrap();
        let s_rows = sub_body[wire.rows_key()].as_array().unwrap();
        assert_eq!(&s_rows[..s_rows.len() - 1], &p_rows[..p_rows.len() - 1]);
    }
}
