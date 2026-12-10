//! Recorded stream fixtures: reasoning reaches the thought sink on every wire and round, signed
//! thinking replays unchanged on adaptive models, and provider refusals or stream errors say why.
use super::*;
use crate::direct::Message;
use serde_json::json;

fn sse(parts: &[Value]) -> String {
    use std::fmt::Write as _;
    let mut input = String::new();
    for part in parts {
        writeln!(input, "data: {part}\n").unwrap();
    }
    input
}

fn decode_split(wire: Wire, input: &str, key: Option<&str>) -> Result<(Value, String, String)> {
    let (mut public, mut thought) = (String::new(), String::new());
    let native = decode_with_thoughts(
        &mut input.as_bytes(),
        wire,
        key,
        &mut |s| {
            public.push_str(&s);
            Ok(())
        },
        &mut |s| {
            thought.push_str(&s);
            Ok(())
        },
    )?;
    Ok((native, public, thought))
}

#[test]
fn adaptive_summarized_thinking_streams_in_tool_rounds_and_replays_with_its_signature() {
    let adaptive = Wire::AnthropicMessages {
        adaptive_thinking: true,
    };
    let body = adaptive.body("claude-sonnet-5", &[Message::User("think".into())]);
    assert_eq!(
        body["thinking"],
        json!({"type":"adaptive","display":"summarized"})
    );
    let tool_round = sse(&[
        json!({"type":"message_start","message":{"usage":{"input_tokens":10}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"First I list "}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"the files."}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig-1"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"search","input":{}}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"action\":\"read\"}"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":5}}),
        json!({"type":"message_stop"}),
    ]);
    let (native, public, thought) = decode_split(adaptive, &tool_round, None).unwrap();
    assert_eq!(thought, "First I list the files.");
    assert!(public.is_empty());
    let batch = adaptive.batch(&native, 0).unwrap().unwrap();
    let exchange = Message::ToolExchange {
        rows: vec![batch.assistant.clone()],
        display: std::sync::Arc::default(),
    };
    let history = [Message::User("think".into()), exchange];
    let replayed = adaptive.body("claude-sonnet-5", &history);
    assert_eq!(
        replayed["messages"][1], batch.assistant,
        "signed thinking replays unchanged"
    );
    // Without the `thinking` parameter the block still goes back: the API drops what the
    // current model cannot read, and models that think by default need it unchanged.
    let unset = Wire::AnthropicMessages {
        adaptive_thinking: false,
    }
    .body("claude-haiku", &history);
    assert_eq!(unset["messages"][1], batch.assistant);
    assert!(unset.get("thinking").is_none());
}

#[test]
fn gateway_reasoning_deltas_reach_the_thought_sink_without_becoming_public_text() {
    for delta in [
        json!({"reasoning_content":"weigh options"}),
        json!({"reasoning":"weigh options"}),
        json!({"reasoning_details":[{"type":"reasoning.summary","summary":"weigh "},{"type":"reasoning.text","text":"options"}]}),
    ] {
        let input = sse(&[
            json!({"choices":[{"index":0,"delta":delta}]}),
            json!({"choices":[{"index":0,"delta":{"content":"Answer."},"finish_reason":"stop"}]}),
        ]) + "data: [DONE]\n\n";
        let (native, public, thought) = decode_split(Wire::OpenAiChat, &input, None).unwrap();
        assert_eq!(thought, "weigh options");
        assert_eq!(public, "Answer.");
        assert_eq!(Wire::OpenAiChat.decode(&native).unwrap(), "Answer.");
    }
}

#[test]
fn refusals_and_stream_errors_name_their_cause() {
    let adaptive = Wire::AnthropicMessages {
        adaptive_thinking: true,
    };
    let refused = json!({"content":[],"stop_reason":"refusal"});
    for err in [
        adaptive.decode(&refused).unwrap_err(),
        adaptive.batch(&refused, 0).err().unwrap(),
    ] {
        assert!(err.to_string().contains("declined"), "{err}");
    }
    let failing = sse(&[
        json!({"type":"message_start","message":{}}),
        json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded for key-123"}}),
    ]);
    // Overloaded before any text reached the person: a 529 the transport retries, still in
    // the provider's own (redacted) words.
    let err = decode_split(adaptive, &failing, Some("key-123")).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Provider returned HTTP 529: Provider stream failed: Overloaded for [redacted]"
    );
    let late = sse(&[
        json!({"type":"message_start","message":{}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}),
        json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}),
    ]);
    // After text was shown, sending again would show it twice: the turn fails instead.
    let err = decode_split(adaptive, &late, None).unwrap_err();
    assert_eq!(err.to_string(), "Provider stream failed: Overloaded");
}
