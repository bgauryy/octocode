//! The `OpenAI` Responses event stream (`openai-python` `types/responses/response_stream_event.py`):
//! deltas reach the person as they arrive; the items, their order and the status come from the
//! events that close them.
use super::*;
use serde_json::json;

const WIRE: Wire = Wire::OpenAiResponses;

/// Each event as the API writes it: an `event:` line naming its type, then its `data:` line.
fn stream(events: &[Value]) -> String {
    use std::fmt::Write as _;
    let mut input = String::new();
    for event in events {
        let kind = event["type"].as_str().unwrap();
        write!(input, "event: {kind}\ndata: {event}\n\n").unwrap();
    }
    input
}

fn run(events: &[Value]) -> (Result<Value>, String, String) {
    let (mut text, mut thought) = (String::new(), String::new());
    let native = decode_with_thoughts(
        &mut stream(events).as_bytes(),
        WIRE,
        Some("fixture-secret"),
        &mut |t| {
            text.push_str(&t);
            Ok(())
        },
        &mut |t| {
            thought.push_str(&t);
            Ok(())
        },
    );
    (native, text, thought)
}

fn completed(output: &Value, status: &str) -> Value {
    json!({"type":format!("response.{status}"),"response":{"id":"resp_1","status":status,
        "output":output,"usage":{"input_tokens":9,"output_tokens":3,
        "input_tokens_details":{"cached_tokens":4},"output_tokens_details":{"reasoning_tokens":2}}}})
}

fn reasoning_item(encrypted: &str) -> Value {
    json!({"id":"rs_1","type":"reasoning","summary":[],"encrypted_content":encrypted})
}

/// Summary parts are separated in the thought stream; text reaches the person redacted; a
/// function call's arguments arrive in pieces; `output_item.done` gives each item whole, the
/// reasoning item with its complete `encrypted_content`.
#[test]
fn deltas_stream_and_closed_items_become_the_reply() {
    let call =
        json!({"id":"fc_1","type":"function_call","call_id":"call_a","name":"read","arguments":""});
    let done_call = json!({"id":"fc_1","type":"function_call","call_id":"call_a","name":"read",
        "arguments":"{\"path\":\"a\"}","status":"completed"});
    let message = json!({"id":"msg_1","type":"message","role":"assistant","content":[]});
    let (native, text, thought) = run(&[
        json!({"type":"response.created","response":{"id":"resp_1","status":"in_progress","output":[]}}),
        json!({"type":"response.output_item.added","output_index":0,"item":reasoning_item("partial")}),
        json!({"type":"response.reasoning_summary_text.delta","output_index":0,"summary_index":0,"delta":"First"}),
        json!({"type":"response.reasoning_summary_text.delta","output_index":0,"summary_index":1,"delta":"Second"}),
        json!({"type":"response.output_item.done","output_index":0,"item":reasoning_item("whole-blob")}),
        json!({"type":"response.output_item.added","output_index":1,"item":message}),
        json!({"type":"response.output_text.delta","output_index":1,"content_index":0,"delta":"Reading fixture-"}),
        json!({"type":"response.output_text.delta","output_index":1,"content_index":0,"delta":"secret now."}),
        json!({"type":"response.output_item.added","output_index":2,"item":call}),
        json!({"type":"response.function_call_arguments.delta","output_index":2,"item_id":"fc_1","delta":"{\"path\""}),
        json!({"type":"response.function_call_arguments.delta","output_index":2,"item_id":"fc_1","delta":":\"a\"}"}),
        completed(&json!([]), "completed"),
    ]);
    let native = native.unwrap();
    assert_eq!(text, "Reading [redacted] now.");
    assert_eq!(thought, "First\n\nSecond");
    let output = native["output"].as_array().unwrap();
    assert_eq!(output[0]["encrypted_content"], "whole-blob");
    assert_eq!(
        output[1]["content"][0]["text"],
        "Reading fixture-secret now."
    );
    assert_eq!(output[2]["arguments"], "{\"path\":\"a\"}");
    assert_eq!(native["usage"]["input_tokens_details"]["cached_tokens"], 4);
    let batch = WIRE.batch(&native, 0).unwrap().unwrap();
    assert_eq!(batch.calls[0]["function"]["arguments"], "{\"path\":\"a\"}");
    let (whole, _, _) = run(&[
        json!({"type":"response.output_item.added","output_index":0,"item":call}),
        json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"{\"pa"}),
        json!({"type":"response.function_call_arguments.done","output_index":0,"arguments":"{}"}),
        json!({"type":"response.output_item.done","output_index":0,"item":done_call}),
        completed(&json!([]), "completed"),
    ]);
    assert_eq!(whole.unwrap()["output"][0], done_call);
}

/// A response that only closes (`response.completed` carrying its output) is read whole.
#[test]
fn a_closing_response_with_its_output_is_the_reply() {
    let output = json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"ok"}]}]);
    let (native, _, _) = run(&[completed(&output, "completed")]);
    assert_eq!(WIRE.decode(&native.unwrap()).unwrap(), "ok");
}

#[test]
fn an_answer_cut_at_its_token_limit_streams_its_cut_off_line() {
    let mut cut = completed(&json!([]), "incomplete");
    cut["response"]["incomplete_details"] = json!({"reason":"max_output_tokens"});
    let (native, text, _) = run(&[
        json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","role":"assistant","content":[]}}),
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"Half"}),
        cut,
    ]);
    let native = native.unwrap();
    assert_eq!(text, format!("Half{}", WIRE.cut_notice(&native).unwrap()));
}

/// An `error` event before anything was shown is the HTTP status it stands for, so the turn
/// retries; `response.failed` and an error after shown text end the turn with the message.
#[test]
fn errors_retry_before_anything_was_shown_and_end_the_turn_after() {
    let overloaded =
        json!({"type":"error","code":"server_error","message":"The server had an error"});
    let (native, ..) = run(std::slice::from_ref(&overloaded));
    let error = native.unwrap_err();
    let status = error
        .downcast_ref::<super::super::transport::HttpStatus>()
        .unwrap();
    assert_eq!(status.status, 500);
    let limited = json!({"type":"error","code":"rate_limit_exceeded","message":"slow down"});
    let (native, ..) = run(&[limited]);
    assert_eq!(
        native
            .unwrap_err()
            .downcast_ref::<super::super::transport::HttpStatus>()
            .unwrap()
            .status,
        429
    );
    let (native, ..) = run(&[
        json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","content":[]}}),
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"Hi"}),
        overloaded,
    ]);
    let error = native.unwrap_err();
    assert!(
        error
            .downcast_ref::<super::super::transport::HttpStatus>()
            .is_none()
    );
    assert!(
        error.to_string().contains("The server had an error"),
        "{error}"
    );
    let failed = json!({"type":"response.failed","response":{"status":"failed",
        "error":{"code":"invalid_prompt","message":"Prompt fixture-secret refused"}}});
    let error = run(&[failed]).0.unwrap_err().to_string();
    assert!(error.contains("Prompt [redacted] refused"), "{error}");
}

#[test]
fn a_stream_must_close_and_nothing_may_follow_its_close() {
    let (native, ..) = run(&[
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"x"}),
    ]);
    assert!(
        native
            .unwrap_err()
            .to_string()
            .contains("Incomplete provider stream")
    );
    let (native, ..) = run(&[
        completed(&json!([]), "completed"),
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"late"}),
    ]);
    assert!(native.is_err());
    let (native, ..) = run(&[
        json!({"type":"response.output_text.delta","output_index":0,"content_index":5,"delta":"x"}),
    ]);
    assert!(native.is_err());
}
