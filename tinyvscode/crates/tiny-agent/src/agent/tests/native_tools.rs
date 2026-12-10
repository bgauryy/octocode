use super::*;
pub(in crate::agent) fn native_reply(
    wire: Wire,
    calls: &[(&str, &str, Value)],
    text: &str,
) -> Value {
    match wire {
        Wire::AnthropicMessages { adaptive_thinking } => {
            let mut content = Vec::new();
            if adaptive_thinking {
                content.push(json!({"type":"thinking","thinking":"fixture reasoning","signature":"signed-fixture"}));
            }
            content.push(json!({"type":"text","text":text}));
            content.extend(calls.iter().map(
                |(id, name, args)| json!({"type":"tool_use","id":id,"name":name,"input":args}),
            ));
            json!({"id":"msg_1","type":"message","role":"assistant","content":content,"stop_reason":if calls.is_empty(){"end_turn"}else{"tool_use"}})
        }
        Wire::GeminiGenerateContent => {
            let mut parts = vec![json!({"text":text})];
            for (i, (id, name, args)) in calls.iter().enumerate() {
                let mut call = json!({"functionCall":{"name":name,"args":args},"thoughtSignature":"opaque-signature"});
                // Some models omit IDs. Echo them only when supplied.
                if i != 0 || args["action"] != "read" {
                    call["functionCall"]["id"] = json!(id);
                }
                parts.push(call);
            }
            json!({"candidates":[{"content":{"role":"model","parts":parts},"finishReason":"STOP"}]})
        }
        Wire::OpenAiResponses => providers::responses::tests::reply(calls, text),
        Wire::OpenAiChat => unreachable!(),
    }
}

pub(super) fn exercise_native_tool_model(model: &TcpListener, wire: Wire) {
    let input = json!({"action":"read","path":"notes.txt"});
    let read = native_reply(wire, &[("first", "search", input)], "Checking the buffer.");
    let begin = model_turn(model, &read);
    let anthropic = matches!(wire, Wire::AnthropicMessages { .. });
    if anthropic {
        assert_eq!(begin["system"][0]["text"], instructions::AGENT);
        if matches!(
            wire,
            Wire::AnthropicMessages {
                adaptive_thinking: true
            }
        ) {
            assert_eq!(
                begin["thinking"],
                json!({"type":"adaptive","display":"summarized"})
            );
        } else {
            assert!(begin.get("thinking").is_none());
        }
    } else {
        assert_eq!(
            begin["systemInstruction"]["parts"][0]["text"],
            instructions::AGENT
        );
    }
    let definitions = if anthropic {
        &begin["tools"]
    } else {
        &begin["tools"][0]["functionDeclarations"]
    };
    let read_definition = definitions
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "search")
        .unwrap();
    let schema = if anthropic {
        "input_schema"
    } else {
        "parametersJsonSchema"
    };
    assert_eq!(read_definition[schema]["type"], "object");
    let revision = crate::window::file_revision(b"live unsaved");
    let edit = native_reply(
        wire,
        &[
            (
                "denied",
                "edit",
                json!({"action":"write","path":"notes.txt","content":"wrong","expectedRevision":revision}),
            ),
            (
                "approved",
                "edit",
                json!({"action":"replace","path":"notes.txt","oldText":"unsaved","newText":"updated","expectedRevision":revision}),
            ),
        ],
        "Applying the approved edit.",
    );
    let step = model_turn(model, &edit);
    assert_eq!(step["tools"], begin["tools"]);
    assert_eq!(step["system"], begin["system"]);
    let messages = step[wire.rows_key()].as_array().unwrap();
    assert!(messages[2].to_string().contains("live unsaved"));
    if anthropic {
        assert_eq!(messages[1]["content"], read["content"]);
        assert_eq!(messages[2]["content"][0]["tool_use_id"], "first");
    } else {
        assert_eq!(messages[1], read["candidates"][0]["content"]);
        assert!(
            messages[2]["parts"][0]["functionResponse"]
                .get("id")
                .is_none()
        );
    }
    let done = native_reply(wire, &[], "Updated the notes.");
    let step = model_turn(model, &done);
    let results = &step[wire.rows_key()][4];
    assert!(results.to_string().contains("denied this tool"));
    assert!(results.to_string().contains("Saved"));
    if anthropic {
        assert_eq!(results["content"][0]["is_error"], true);
        assert_eq!(results["content"][1]["tool_use_id"], "approved");
    } else {
        assert_eq!(results["parts"][0]["functionResponse"]["id"], "denied");
        assert_eq!(results["parts"][1]["functionResponse"]["id"], "approved");
    }
}

#[test]
fn truncated_or_blocked_batches_never_reach_the_tool_executor() {
    let calls = [(
        "approved",
        "write",
        json!({"path":"notes.txt","content":"wrong"}),
    )];
    for (wire, mut reply) in [
        (
            Wire::OpenAiChat,
            json!({"choices":[{"finish_reason":"length","message":{"tool_calls":[call("approved","write",&calls[0].2)]}}]}),
        ),
        (
            Wire::AnthropicMessages {
                adaptive_thinking: false,
            },
            {
                let mut r = native_reply(
                    Wire::AnthropicMessages {
                        adaptive_thinking: false,
                    },
                    &calls,
                    "partial",
                );
                r["stop_reason"] = json!("max_tokens");
                r
            },
        ),
        (Wire::GeminiGenerateContent, {
            let mut r = native_reply(Wire::GeminiGenerateContent, &calls, "partial");
            r["candidates"][0]["finishReason"] = json!("SAFETY");
            r
        }),
        (Wire::OpenAiResponses, {
            let mut r = native_reply(Wire::OpenAiResponses, &calls, "partial");
            r["status"] = json!("incomplete");
            r["incomplete_details"] = json!({"reason":"max_output_tokens"});
            r
        }),
    ] {
        assert!(wire.batch(&reply, 0).is_err());
        assert!(wire.decode(&reply).is_err());
        let stop_pointer = match wire {
            Wire::OpenAiChat => "/choices/0/finish_reason",
            Wire::AnthropicMessages { .. } => "/stop_reason",
            Wire::GeminiGenerateContent => "/candidates/0/finishReason",
            Wire::OpenAiResponses => "/status",
        };
        *reply.pointer_mut(stop_pointer).unwrap() = Value::Null;
        assert!(wire.batch(&reply, 0).is_err());
    }
}

#[test]
fn custom_openai_host_does_not_forward_a_bearer_key_on_redirect() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    let target_url = format!("http://{}/other", target.local_addr().unwrap());
    let pending = request(
        format!("http://{}/prefix/v1", origin.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let fixture = std::thread::spawn(move || {
        let (mut connection, _) = origin.accept().unwrap();
        let mut reader = BufReader::new(connection.try_clone().unwrap());
        let mut request = String::new();
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            request.push_str(&line);
        }
        assert!(request.starts_with("POST /prefix/v1/chat/completions HTTP/"));
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer fixture-secret")
        );
        let length = request
            .to_lowercase()
            .lines()
            .find_map(|l| {
                l.strip_prefix("content-length: ")
                    .and_then(|n| n.parse().ok())
            })
            .unwrap();
        reader.read_exact(&mut vec![0; length]).unwrap();
        write!(connection,"HTTP/1.1 307 Temporary Redirect\r\nLocation: {target_url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let err = transport::send(&pending, &Mutex::new(State::default())).unwrap_err();
    assert_eq!(err.to_string(), "Provider returned HTTP 307");
    fixture.join().unwrap();
    target.set_nonblocking(true).unwrap();
    assert!(matches!(target.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock));
}

#[test]
fn compatible_anthropic_gateway_omits_first_party_cache_extensions() {
    let req = request(
        "http://127.0.0.1/v1".into(),
        Wire::AnthropicMessages {
            adaptive_thinking: false,
        },
    );
    let body = req.wire.body(&req.model, &req.messages);
    assert!(body["system"][0].get("cache_control").is_none());
    assert_eq!(body["system"][0]["text"], instructions::AGENT);
}
