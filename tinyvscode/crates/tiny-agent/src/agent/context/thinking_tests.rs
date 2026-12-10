use super::*;
use crate::agent::{Message, compact::projection};
use std::sync::Arc;

const ANTHROPIC: Wire = Wire::AnthropicMessages {
    adaptive_thinking: true,
};

fn reply(sig: &str, id: &str) -> Value {
    json!({"role":"assistant","content":[
        {"type":"thinking","thinking":"","signature":sig},
        {"type":"tool_use","id":id,"name":"search","input":{}}
    ]})
}

fn result(id: &str) -> Value {
    json!({"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]})
}

fn signatures(rows: &Value) -> Vec<String> {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["content"].as_array())
        .flatten()
        .filter_map(|block| block["signature"].as_str().map(str::to_owned))
        .collect()
}

fn refusal(text: &str) -> anyhow::Error {
    anyhow::anyhow!("Provider returned HTTP 400: {text}")
}

fn two_rounds() -> Value {
    json!({"messages":[
        {"role":"user","content":"task"},
        reply("sig-a", "a"), result("a"),
        reply("sig-b", "b"), result("b"),
        {"role":"user","content":"more"},
    ]})
}

#[test]
fn a_refused_block_goes_with_every_later_block_and_earlier_ones_stay() {
    let mut body = two_rounds();
    let before = body.clone();
    let error = refusal(
        "messages.3.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation.",
    );
    assert!(drop_refused(ANTHROPIC, &mut body, &error));
    assert_eq!(signatures(&body["messages"]), ["sig-a"]);
    let rows = |v: &Value| v["messages"].as_array().unwrap().clone();
    assert_eq!(rows(&body)[..3], rows(&before)[..3]);
    assert_eq!(body["messages"][3]["content"][0]["type"], "tool_use");
    // A refusal naming a block already gone drops all thinking; with none left, no retry.
    let mut again = body.clone();
    let named_twice = refusal("messages.3.content.0: Invalid `signature` in `thinking` block.");
    assert!(drop_refused(ANTHROPIC, &mut again, &named_twice));
    assert!(signatures(&again["messages"]).is_empty());
    assert!(!drop_refused(ANTHROPIC, &mut again, &named_twice));
}

#[test]
fn a_refusal_naming_no_block_drops_all_thinking_and_other_errors_drop_none() {
    let mut body = two_rounds();
    let unnamed = refusal("The block is bound to a different conversation (thinking).");
    assert!(drop_refused(ANTHROPIC, &mut body, &unnamed));
    assert!(signatures(&body["messages"]).is_empty());
    for (wire, error) in [
        (ANTHROPIC, refusal("prompt is too long: 210000 tokens")),
        (
            Wire::OpenAiChat,
            refusal("bound to a different conversation (thinking)"),
        ),
    ] {
        let mut body = two_rounds();
        assert!(!drop_refused(wire, &mut body, &error));
        assert_eq!(body, two_rounds());
    }
}

#[test]
fn a_turn_that_only_thought_keeps_a_non_empty_reply() {
    let mut row = json!({"role":"assistant","content":[{"type":"redacted_thinking","data":"x"}]});
    assert!(strip_row(&mut row, 0));
    assert_eq!(row["content"][0]["type"], "text");
    assert!(!row["content"][0]["text"].as_str().unwrap().is_empty());
}

#[test]
fn gemini_thought_signatures_and_openai_rows_are_never_touched() {
    let gemini = json!({"contents":[
        {"role":"model","parts":[{"text":"t","thought":true},{"functionCall":{"name":"read","args":{}},"thoughtSignature":"opaque"}]},
        {"role":"user","parts":[{"functionResponse":{"name":"read","response":{}}}]}
    ]});
    let mut edited = gemini.clone();
    assert!(!drop_after_edit(
        Wire::GeminiGenerateContent,
        &mut edited,
        0
    ));
    assert_eq!(edited.to_string(), gemini.to_string());
    let openai =
        json!({"messages":[{"role":"assistant","content":[{"type":"thinking","thinking":"x"}]}]});
    let mut edited = openai.clone();
    assert!(!drop_after_edit(Wire::OpenAiChat, &mut edited, 0));
    assert_eq!(edited, openai);
}

fn exchange(rows: Vec<Value>) -> Message {
    Message::ToolExchange {
        rows,
        display: Arc::default(),
    }
}

/// A checkpoint replaces the history its kept turns were produced with: their thinking goes,
/// while turns recorded after it keep theirs, and the projection only grows by appending.
#[test]
fn a_checkpoint_drops_thinking_only_from_turns_recorded_before_it() {
    let mut history = vec![
        Message::User("old".into()),
        exchange(vec![reply("sig-old", "o"), result("o")]),
        Message::Assistant("old answer".into()),
        Message::User("current".into()),
        exchange(vec![reply("sig-kept", "k"), result("k")]),
        Message::Assistant("current answer".into()),
        Message::Checkpoint {
            covered: 3,
            summary: "summary".into(),
            bytes: None,
        },
        Message::User("next".into()),
        exchange(vec![reply("sig-next", "n"), result("n")]),
        Message::Assistant("next answer".into()),
    ];
    let first = ANTHROPIC.body("m", &projection(&history));
    assert_eq!(signatures(&first["messages"]), ["sig-next"]);
    let kept = first["messages"].to_string();
    assert!(kept.contains("\"k\"") && kept.contains("summary") && !kept.contains("old answer"));
    history.push(Message::User("later".into()));
    let later = ANTHROPIC.body("m", &projection(&history));
    let (first, later) = (
        first["messages"].as_array().unwrap(),
        later["messages"].as_array().unwrap(),
    );
    assert_eq!(later[..first.len()], first[..]);
}
