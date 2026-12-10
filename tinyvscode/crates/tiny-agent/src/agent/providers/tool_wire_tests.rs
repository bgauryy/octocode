use super::*;
use std::collections::BTreeSet;

fn gemini_reply(reason: &str, parts: &Value) -> Value {
    json!({"candidates":[{"content":{"role":"model","parts":parts},"finishReason":reason}]})
}

const GEMINI: Wire = Wire::GeminiGenerateContent;

#[test]
fn a_gemini_answer_cut_at_its_token_limit_keeps_its_text_and_says_so() {
    let reply = gemini_reply("MAX_TOKENS", &json!([{"text":"The first half"}]));
    assert!(GEMINI.batch(&reply, 0).unwrap().is_none());
    for text in [
        GEMINI.decode(&reply).unwrap(),
        GEMINI.final_text(&reply).unwrap(),
    ] {
        assert!(text.starts_with("The first half"), "{text}");
        assert!(
            text.ends_with(&GEMINI.cut_notice(&reply).unwrap()),
            "{text}"
        );
    }
    let whole = gemini_reply("STOP", &json!([{"text":"Done"}]));
    assert_eq!(GEMINI.cut_notice(&whole), None);
    assert_eq!(GEMINI.decode(&whole).unwrap(), "Done");
}

#[test]
fn tool_calls_cut_at_the_token_limit_never_run() {
    let reply = gemini_reply(
        "MAX_TOKENS",
        &json!([{"functionCall":{"id":"c1","name":"write","args":{"path":"a"}}}]),
    );
    let error = GEMINI.batch(&reply, 0).err().unwrap().to_string();
    assert!(
        error.contains("MAX_TOKENS") && error.contains("not run"),
        "{error}"
    );
}

#[test]
fn every_gemini_stop_that_ends_the_turn_says_why_in_its_own_words() {
    let reasons = [
        "SAFETY",
        "RECITATION",
        "PROHIBITED_CONTENT",
        "BLOCKLIST",
        "SPII",
        "MALFORMED_FUNCTION_CALL",
        "MISSING_THOUGHT_SIGNATURE",
    ];
    let generic = GEMINI
        .check_stop(&gemini_reply("SOMETHING_NEW", &json!([])))
        .unwrap_err()
        .to_string();
    let mut seen = BTreeSet::new();
    for reason in reasons {
        let reply = gemini_reply(reason, &json!([{"text":"partial"}]));
        let error = GEMINI.check_stop(&reply).unwrap_err().to_string();
        assert!(error.contains(reason), "{error}");
        assert_ne!(
            error.replace(reason, "SOMETHING_NEW"),
            generic,
            "{reason} reads as an unknown stop"
        );
        assert!(
            seen.insert(error),
            "{reason} shares another reason's message"
        );
        assert!(GEMINI.batch(&reply, 0).is_err());
    }
}

#[test]
fn gemini_tool_images_travel_inside_their_function_response() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    let call =
        |id: &str| json!({"id":id,"type":"function","function":{"name":"shot","arguments":"{}"}});
    let output = json!({"content":[
        {"type":"text","text":"Captured"},
        {"type":"image","mimeType":"image/png","data":png}
    ]});
    let assistant = json!({"parts":[
        {"functionCall":{"id":"a","name":"shot"}},
        {"functionCall":{"id":"b","name":"shot"}}
    ]});
    let rows = GEMINI.results(
        &assistant,
        &[
            (call("a"), output.clone()),
            (call("b"), json!({"content":[]})),
        ],
    );
    let parts = rows[0]["parts"].as_array().unwrap();
    // One part per call, in call order: no media between function responses.
    assert_eq!(parts.len(), 2);
    assert!(
        parts
            .iter()
            .all(|part| part.get("functionResponse").is_some())
    );
    let first = &parts[0]["functionResponse"];
    assert_eq!(first["id"], "a");
    assert_eq!(first["parts"][0]["inlineData"]["mimeType"], "image/png");
    assert_eq!(first["parts"][0]["inlineData"]["data"], png);
    assert!(!first["response"].to_string().contains(png));
    assert!(first["response"].to_string().contains("Captured"));
    assert!(parts[1]["functionResponse"].get("parts").is_none());
}

/// `OpenAI` `length` and Anthropic `max_tokens` keep the partial answer with the same note as
/// Gemini; a cut-off reply that was writing tool calls never runs them.
#[test]
fn every_wire_keeps_text_cut_at_the_output_limit_and_refuses_cut_tool_calls() {
    let openai = json!({"choices":[{"message":{"role":"assistant","content":"half"},"finish_reason":"length"}]});
    let text = Wire::OpenAiChat.final_text(&openai).unwrap();
    assert!(
        text.starts_with("half") && text.contains("(length)"),
        "{text}"
    );
    let anthropic = Wire::AnthropicMessages {
        adaptive_thinking: true,
    };
    let reply = json!({"content":[{"type":"text","text":"half"}],"stop_reason":"max_tokens"});
    let text = anthropic.final_text(&reply).unwrap();
    assert!(
        text.starts_with("half") && text.contains("(max_tokens)"),
        "{text}"
    );
    let cut_call = json!({"content":[{"type":"tool_use","id":"t","name":"read","input":{}}],"stop_reason":"max_tokens"});
    let error = anthropic.check_stop(&cut_call).unwrap_err().to_string();
    assert!(
        error.contains("max_tokens") && error.contains("not run"),
        "{error}"
    );
    let whole = json!({"choices":[{"message":{"role":"assistant","content":"all"},"finish_reason":"stop"}]});
    assert_eq!(Wire::OpenAiChat.cut_notice(&whole), None);
}
