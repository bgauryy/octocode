//! Each vendor's stream as its official SDK reads it: what repeats, what may be missing, what
//! is new, and what a refusal looks like.
use super::*;
use serde_json::json;

fn run(wire: Wire, events: &[Value]) -> Result<Value> {
    let mut input = String::new();
    for event in events {
        input.push_str("data: ");
        input.push_str(&event.to_string());
        input.push_str("\n\n");
    }
    decode(&mut input.as_bytes(), wire, None, &mut |_| Ok(()))
}

/// `OpenAI`'s SDK sets a call's id and name and appends only its arguments, so a compatible
/// server that repeats them, skips an index or sends a call whole without one still yields
/// the calls it meant.
#[test]
fn openai_calls_survive_repeated_names_skipped_and_missing_indexes() {
    let call = |extra: Value| {
        let mut delta = json!({"choices":[{"delta":{"tool_calls":[extra]}}]});
        delta["choices"][0]["delta"]["role"] = json!("assistant");
        delta
    };
    let native = run(
        Wire::OpenAiChat,
        &[
            call(json!({"index":0,"id":"a","function":{"name":"read","arguments":"{\"p\":"}})),
            call(json!({"index":0,"id":"a","function":{"name":"read","arguments":"1}"}})),
            call(json!({"index":3,"id":"b","function":{"name":"grep","arguments":"{}"}})),
            call(json!({"id":"c","function":{"name":"open","arguments":"{}"}})),
            json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}),
        ],
    )
    .unwrap();
    let calls = native["choices"][0]["message"]["tool_calls"]
        .as_array()
        .unwrap();
    let names: Vec<_> = calls
        .iter()
        .map(|c| c["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["read", "grep", "open"]);
    assert_eq!(calls[0]["id"], "a");
    assert_eq!(calls[0]["function"]["arguments"], "{\"p\":1}");
}

/// The Messages API adds delta types over time; one this client does not know is skipped,
/// and the turn still completes.
#[test]
fn an_unknown_anthropic_delta_does_not_fail_the_turn() {
    let native = run(
        Wire::AnthropicMessages {
            adaptive_thinking: true,
        },
        &[
            json!({"type":"message_start","message":{"usage":{"input_tokens":3}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"future_delta","x":1}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"ok"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}),
            json!({"type":"message_stop"}),
        ],
    )
    .unwrap();
    assert_eq!(native["content"][0]["text"], "ok");
}

/// A prompt Gemini refuses comes back with no candidate and a `blockReason`: the turn says
/// so, instead of reporting a broken stream.
#[test]
fn a_prompt_gemini_blocks_names_its_reason() {
    let err = run(
        Wire::GeminiGenerateContent,
        &[json!({"promptFeedback":{"blockReason":"SAFETY"},"usageMetadata":{"promptTokenCount":4}})],
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("blocked this prompt (SAFETY)"),
        "{err}"
    );
}
