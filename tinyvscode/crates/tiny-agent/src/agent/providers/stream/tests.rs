use super::*;

#[test]
fn credential_split_across_unicode_deltas_never_enters_a_public_event() {
    let mut out = Vec::new();
    let mut r = Redaction::new("xyx");
    for s in ["one λx", "y", "xλx", "yz."] {
        r.push(s, &mut |s| {
            out.push(s);
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(out.concat(), "one λ[redacted]λxyz.");
    assert_eq!(r.matched, 0);
}

use crate::direct::{State, tests::request, transport};
use serde_json::json;
use std::{
    io::{BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

fn accept(listener: &TcpListener) -> (TcpStream, String, Value) {
    let (socket, _) = listener.accept().unwrap();
    let mut input = BufReader::new(socket.try_clone().unwrap());
    let mut route = String::new();
    input.read_line(&mut route).unwrap();
    let mut size = None;
    loop {
        let mut line = String::new();
        assert!(input.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            size = Some(n.trim().parse().unwrap());
        }
    }
    let mut data = vec![0; size.unwrap()];
    input.read_exact(&mut data).unwrap();
    (socket, route, serde_json::from_slice(&data).unwrap())
}

fn events(wire: Wire) -> (Vec<Value>, Vec<Value>) {
    match wire {
        Wire::OpenAiChat => (
            vec![
                json!({"choices":[{"delta":{"content":"First fixture-","reasoning_content":"private"}}]}),
            ],
            vec![
                json!({"choices":[{"delta":{"content":"secret last"},"finish_reason":"stop"}]}),
                json!({"choices":[],"usage":{"prompt_tokens_details":{"cached_tokens":12}}}),
            ],
        ),
        Wire::OpenAiResponses => (
            vec![
                json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","role":"assistant","content":[]}}),
                json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"First fixture-"}),
            ],
            vec![
                json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"secret last"}),
                json!({"type":"response.completed","response":{"status":"completed","output":[],"usage":{"input_tokens_details":{"cached_tokens":12}}}}),
            ],
        ),
        Wire::AnthropicMessages { .. } => (
            vec![
                json!({"type":"message_start","message":{"usage":{"cache_read_input_tokens":12}}}),
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"First fixture-"}}),
            ],
            vec![
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"secret last"}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":3}}),
                json!({"type":"message_stop"}),
            ],
        ),
        Wire::GeminiGenerateContent => (
            vec![
                json!({"candidates":[{"content":{"parts":[{"thought":true,"text":"private"},{"text":"First fixture-"}]}}]}),
            ],
            vec![
                json!({"candidates":[{"content":{"parts":[{"text":"secret last"}]},"finishReason":"STOP"}],"usageMetadata":{"cachedContentTokenCount":12}}),
            ],
        ),
    }
}

#[test]
fn every_wire_delivers_public_text_before_eof_and_accounts_usage_once() {
    for wire in [
        Wire::OpenAiChat,
        Wire::OpenAiResponses,
        Wire::AnthropicMessages {
            adaptive_thinking: true,
        },
        Wire::GeminiGenerateContent,
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let req = request(format!("http://{}", listener.local_addr().unwrap()), wire);
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(State {
            public_delta: Some(Arc::new(move |s| {
                tx.send(s).unwrap();
                Ok(())
            })),
            ..Default::default()
        }));
        let worker_state = state.clone();
        let worker = std::thread::spawn(move || transport::send(&req, &worker_state));
        let (mut socket, route, body) = accept(&listener);
        if matches!(wire, Wire::GeminiGenerateContent) {
            assert!(route.contains(":streamGenerateContent?alt=sse"));
        } else {
            assert_eq!(body["stream"], true);
        }
        if matches!(wire, Wire::OpenAiChat) {
            assert_eq!(body["stream_options"]["include_usage"], true);
        }
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream;charset=UTF-8\r\nConnection: close\r\n\r\n: heartbeat\r\n\r\n").unwrap();
        let (first, last) = events(wire);
        for part in first {
            write!(socket, "data: {part}\r\n\r\n").unwrap();
        }
        socket.flush().unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "First ");
        for part in last {
            write!(socket, "data: {part}\r\n\r\n").unwrap();
        }
        drop(socket);
        assert_eq!(worker.join().unwrap().unwrap(), "First [redacted] last");
        assert_eq!(rx.try_iter().collect::<String>(), "[redacted] last");
        let mut result = json!({});
        state.lock().unwrap().cache.attach(&mut result);
        assert_eq!(
            result["_meta"]["tinyeditor/cacheUsage"]["reportedReadTokens"],
            12
        );
        assert_eq!(result["_meta"]["tinyeditor/cacheUsage"]["responses"], 1);
    }
}

#[test]
fn json_host_is_used_once_and_an_explicit_stream_rejection_retries_without_stream() {
    for rejected in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let req = request(
            format!("http://{}", listener.local_addr().unwrap()),
            Wire::OpenAiChat,
        );
        let state = Mutex::new(State {
            public_delta: Some(Arc::new(|_| {
                panic!("Buffered JSON must be emitted once after committing the turn")
            })),
            ..Default::default()
        });
        let worker = std::thread::spawn(move || transport::send(&req, &state));
        let (mut socket, _, body) = accept(&listener);
        assert_eq!(body["stream"], true);
        if rejected {
            write!(
                socket,
                "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n{}",
                json!({"error":{"param":"stream","code":"unsupported_parameter"}})
            )
            .unwrap();
            drop(socket);
            let (next, _, body) = accept(&listener);
            assert!(body.get("stream").is_none());
            socket = next;
        }
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}",
            json!({"choices":[{"message":{"content":"OK"}}]})
        )
        .unwrap();
        drop(socket);
        assert_eq!(worker.join().unwrap().unwrap(), "OK");
    }
}

#[test]
fn cancelling_a_live_stream_after_a_delta_never_replays_the_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let req = request(
        format!("http://{}", listener.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let (tx, rx) = mpsc::channel();
    let (done, result) = mpsc::channel();
    let turn = crate::direct::start_inner(
        req,
        None,
        None,
        Some(Arc::new(move |s| {
            tx.send(s).unwrap();
            Ok(())
        })),
        None,
        move |r| done.send(r).unwrap(),
    )
    .unwrap();
    let (mut socket, _, _) = accept(&listener);
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {}\n\n",
        json!({"choices":[{"delta":{"content":"before stop"}}]})
    )
    .unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        "before stop"
    );
    turn.cancel();
    assert_eq!(
        result
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap_err()
            .to_string(),
        "Turn cancelled"
    );
    assert!(rx.try_recv().is_err());
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

fn native_events(wire: Wire, parts: &[Value]) -> Result<(Value, String)> {
    use std::fmt::Write as _;
    let mut input = String::new();
    for part in parts {
        writeln!(input, "data: {part}\n").unwrap();
    }
    let mut public = String::new();
    let native = decode(&mut input.as_bytes(), wire, None, &mut |s| {
        public.push_str(&s);
        Ok(())
    })?;
    Ok((native, public))
}

#[test]
fn fragmented_parallel_tool_calls_retain_ids_arguments_and_signed_thinking() {
    let wire = Wire::OpenAiChat;
    let parts = [
        json!({"choices":[{"delta":{"content":"Looking.","tool_calls":[{"index":0,"id":"one","function":{"name":"read","arguments":"{\"path\":"}},{"index":1,"id":"two","function":{"name":"list","arguments":"{"}}]}}]}),
        json!({"choices":[{"delta":{"tool_calls":[{"index":1,"function":{"arguments":"}"}},{"index":0,"function":{"arguments":"\"lib.rs\"}"}}]},"finish_reason":"tool_calls"}]}),
    ];
    let (native, text) = native_events(wire, &parts).unwrap();
    assert_eq!(text, "Looking.");
    let calls = wire.batch(&native, 0).unwrap().unwrap().calls;
    assert_eq!(calls[0]["id"], "one");
    assert_eq!(calls[0]["function"]["arguments"], r#"{"path":"lib.rs"}"#);
    assert_eq!(calls[1]["id"], "two");
    assert_eq!(calls[1]["function"]["arguments"], "{}");
    let wire = Wire::AnthropicMessages {
        adaptive_thinking: true,
    };
    let events = [
        json!({"type":"message_start","message":{}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"never display"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"signed bytes"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"two","name":"list","input":{}}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"dir\":"}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"src\"}"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}),
        json!({"type":"message_stop"}),
    ];
    let (reply, text) = native_events(wire, &events).unwrap();
    assert!(text.is_empty());
    let batch = wire.batch(&reply, 0).unwrap().unwrap();
    assert_eq!(batch.assistant["content"][0]["thinking"], "never display");
    assert_eq!(batch.assistant["content"][0]["signature"], "signed bytes");
    assert_eq!(batch.assistant["content"][1]["input"], json!({"dir":"src"}));
    let wire = Wire::GeminiGenerateContent;
    let fn_call = json!({"functionCall":{"id":"c","name":"list","args":{"dir":"src"}},"thoughtSignature":"opaque"});
    let (reply, text) = native_events(
        wire,
        &[json!({"candidates":[{"content":{"parts":[fn_call]},"finishReason":"STOP"}]})],
    )
    .unwrap();
    assert!(text.is_empty());
    let batch = wire.batch(&reply, 0).unwrap().unwrap();
    assert_eq!(batch.assistant["parts"][0], fn_call);
    assert_eq!(batch.calls[0]["id"], "c");
}

#[test]
fn incomplete_failed_or_invalid_streams_cannot_become_tool_requests() {
    let fragment = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"run","function":{"name":"write","arguments":"{}"}}]}}]});
    let bad_index = json!({"choices":[{"delta":{"tool_calls":[{"index":4_294_967_295_u64}]}}]});
    for bad in [
        vec![fragment.clone()],
        vec![
            fragment.clone(),
            json!({"error":{"message":"provider error including secret"}}),
        ],
        vec![
            fragment,
            json!({"choices":[{"delta":{},"finish_reason":"length"}]}),
        ],
        vec![bad_index],
    ] {
        assert!(native_events(Wire::OpenAiChat, &bad).is_err());
    }
    let partial = json!({"candidates":[{"content":{"parts":[{"functionCall":{"name":"write","partialArgs":[],"willContinue":true}}]},"finishReason":"STOP"}]});
    assert!(native_events(Wire::GeminiGenerateContent, &[partial]).is_err());
}
