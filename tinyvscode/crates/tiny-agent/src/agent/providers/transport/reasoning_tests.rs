use super::*;
use crate::direct::tests::{model_response, model_turn, request};
use crate::direct::{State, TurnOptions};
use std::sync::Mutex;

const ANTHROPIC: Wire = Wire::AnthropicMessages {
    adaptive_thinking: true,
};

fn sent(wire: Wire, model: &str, reasoning: Reasoning, streaming: bool) -> Value {
    let mut req = request("https://provider.example/v1".into(), wire);
    req.model = model.into();
    req.options = TurnOptions::with_reasoning(reasoning);
    let mut body = wire.body(&req.model, &req.messages);
    apply(&req, &mut body, streaming, false);
    body
}

fn level(level: ReasoningLevel) -> Reasoning {
    Reasoning {
        level: Some(level),
        max_output_tokens: None,
    }
}

#[test]
fn anthropic_unset_keeps_model_defaults_and_streams_with_room_for_thinking() {
    let plain = Wire::AnthropicMessages {
        adaptive_thinking: false,
    };
    for (wire, streaming, max_tokens) in [
        (ANTHROPIC, true, 64_000),
        (ANTHROPIC, false, 16_384),
        (plain, true, 8_192),
        (plain, false, 8_192),
    ] {
        let body = sent(wire, "claude-opus-5-5", Reasoning::default(), streaming);
        assert_eq!(body["max_tokens"], max_tokens);
        assert!(body.get("output_config").is_none(), "{body}");
    }
    // Opus 5.5, Sonnet 5.5 and Fable refuse disabled thinking and `budget_tokens`.
    let body = sent(
        ANTHROPIC,
        "claude-opus-5-5",
        level(ReasoningLevel::Low),
        true,
    );
    assert_eq!(
        body["thinking"],
        json!({"type":"adaptive","display":"summarized"})
    );
    assert!(!body.to_string().contains("budget_tokens"));
    assert!(!body.to_string().contains("disabled"));
}

#[test]
fn anthropic_levels_map_to_output_config_effort_and_the_ceiling_to_max_tokens() {
    for (choice, effort) in [
        (ReasoningLevel::Low, "low"),
        (ReasoningLevel::Medium, "medium"),
        (ReasoningLevel::High, "high"),
        (ReasoningLevel::Xhigh, "xhigh"),
        (ReasoningLevel::Max, "max"),
    ] {
        let body = sent(ANTHROPIC, "claude-sonnet-5-5", level(choice), true);
        assert_eq!(body["output_config"], json!({"effort": effort}));
        assert!(body.get("reasoning_effort").is_none());
    }
    let ceiling = Reasoning {
        level: None,
        max_output_tokens: Some(4_096),
    };
    for streaming in [true, false] {
        assert_eq!(
            sent(ANTHROPIC, "c", ceiling, streaming)["max_tokens"],
            4_096
        );
    }
}

#[test]
fn openai_sends_reasoning_effort_and_max_completion_tokens_only_when_set() {
    let body = sent(Wire::OpenAiChat, "gpt-5.5", Reasoning::default(), true);
    for field in ["reasoning_effort", "max_completion_tokens", "max_tokens"] {
        assert!(body.get(field).is_none(), "{field}");
    }
    for (choice, effort) in [
        (ReasoningLevel::Low, "low"),
        (ReasoningLevel::Medium, "medium"),
        (ReasoningLevel::High, "high"),
        (ReasoningLevel::Xhigh, "xhigh"),
        (ReasoningLevel::Max, "xhigh"),
    ] {
        let body = sent(Wire::OpenAiChat, "o4", level(choice), true);
        assert_eq!(body["reasoning_effort"], effort);
    }
    let ceiling = Reasoning {
        level: None,
        max_output_tokens: Some(9_000),
    };
    let body = sent(Wire::OpenAiChat, "o4", ceiling, false);
    assert_eq!(body["max_completion_tokens"], 9_000);
    assert!(body.get("max_tokens").is_none());
}

#[test]
fn gemini_thinking_config_follows_the_model_family() {
    let gemini = Wire::GeminiGenerateContent;
    for model in [
        "gemini-2.0-flash",
        "gemini-1.5-pro",
        "gemma-3-27b-it",
        "test",
    ] {
        for reasoning in [Reasoning::default(), level(ReasoningLevel::High)] {
            let body = sent(gemini, model, reasoning, true);
            assert!(body.get("generationConfig").is_none(), "{model}: {body}");
        }
    }
    let thoughts = json!({"includeThoughts": true});
    for model in [
        "gemini-2.5-pro",
        "models/gemini-2.5-flash",
        "gemini-3-pro-preview",
        "gemini-3.5-flash",
        "gemini-flash-latest",
    ] {
        let body = sent(gemini, model, Reasoning::default(), true);
        assert_eq!(
            body["generationConfig"]["thinkingConfig"], thoughts,
            "{model}"
        );
    }
    for (choice, thinking_level, budget) in [
        (ReasoningLevel::Low, "low", 1_024),
        (ReasoningLevel::Medium, "medium", 8_192),
        (ReasoningLevel::High, "high", 24_576),
        (ReasoningLevel::Max, "high", 24_576),
    ] {
        let three = sent(gemini, "gemini-3.1-pro", level(choice), true);
        let config = &three["generationConfig"]["thinkingConfig"];
        assert_eq!(config["thinkingLevel"], thinking_level);
        assert!(config.get("thinkingBudget").is_none(), "both is a 400");
        let two = sent(gemini, "gemini-2.5-flash", level(choice), true);
        let config = &two["generationConfig"]["thinkingConfig"];
        assert_eq!(config["thinkingBudget"], budget);
        assert!(config.get("thinkingLevel").is_none(), "both is a 400");
    }
    let ceiling = Reasoning {
        level: None,
        max_output_tokens: Some(2_048),
    };
    let body = sent(gemini, "gemini-2.0-flash", ceiling, true);
    assert_eq!(body["generationConfig"], json!({"maxOutputTokens": 2_048}));
}

#[test]
fn a_prewarm_keeps_its_output_cap_but_the_same_reasoning_fields() {
    let reasoning = Reasoning {
        level: Some(ReasoningLevel::High),
        max_output_tokens: Some(32_000),
    };
    for (wire, model, cap) in [
        (ANTHROPIC, "claude", "/max_tokens"),
        (Wire::OpenAiChat, "gpt", "/max_completion_tokens"),
        (Wire::OpenAiResponses, "gpt", "/max_output_tokens"),
        (
            Wire::GeminiGenerateContent,
            "gemini-3-flash",
            "/generationConfig/maxOutputTokens",
        ),
    ] {
        let mut req = request("https://provider.example/v1".into(), wire);
        req.model = model.into();
        req.options = TurnOptions::with_reasoning(reasoning);
        req.options.role = TurnRole::Prewarm;
        let mut body = wire.body(&req.model, &req.messages);
        body["max_tokens"] = json!(0);
        body["max_completion_tokens"] = json!(64);
        body["max_output_tokens"] = json!(64);
        body["generationConfig"] = json!({"maxOutputTokens": 16});
        let before = body.pointer(cap).cloned();
        apply(&req, &mut body, false, false);
        assert_eq!(body.pointer(cap).cloned(), before, "{model}");
        let full = sent(wire, model, reasoning, false);
        for field in [
            "/output_config",
            "/reasoning_effort",
            "/reasoning",
            "/include",
            "/generationConfig/thinkingConfig",
        ] {
            assert_eq!(body.pointer(field), full.pointer(field), "{model} {field}");
        }
    }
}

#[test]
fn strip_removes_every_reasoning_field_once() {
    let mut body = json!({
        "reasoning_effort": "high",
        "output_config": {"effort": "max"},
        "generationConfig": {"thinkingConfig": {"includeThoughts": true}, "maxOutputTokens": 8},
        "max_tokens": 10
    });
    assert!(strip(&mut body));
    assert_eq!(
        body,
        json!({"generationConfig": {"maxOutputTokens": 8}, "max_tokens": 10})
    );
    assert!(!strip(&mut body));
}

/// A compatible server that does not know `reasoning_effort` refuses it once; the turn retries
/// without it and later requests of the turn no longer send it.
#[test]
fn a_refused_reasoning_effort_is_stripped_and_retried() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut req = request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    req.options = TurnOptions::with_reasoning(level(ReasoningLevel::High));
    let server = std::thread::spawn(move || {
        let refusal = json!({"error":{"message":"Unrecognized request argument supplied: reasoning_effort","type":"invalid_request_error"}});
        let first = model_response(&listener, &refusal, "400 Bad Request");
        assert_eq!(first["reasoning_effort"], "high");
        let ok = json!({"choices":[{"finish_reason":"stop","message":{"content":"ok"}}]});
        let retried = model_turn(&listener, &ok);
        assert!(retried.get("reasoning_effort").is_none());
        let next = model_turn(&listener, &ok);
        assert!(next.get("reasoning_effort").is_none());
    });
    let state = Mutex::new(State::default());
    for _ in 0..2 {
        let mut body = req.wire.body(&req.model, &req.messages);
        let reply = super::super::send_tool_step(&req, &mut body, &state).unwrap();
        assert_eq!(req.wire.decode(&reply).unwrap(), "ok");
    }
    server.join().unwrap();
}
