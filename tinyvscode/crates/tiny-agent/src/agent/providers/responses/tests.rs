use serde_json::{Value, json};

use crate::agent::context::multimodal::MediaPart;
use crate::agent::tests::request;
use crate::agent::transport::reasoning::{self, Reasoning};
use crate::agent::{Message, TurnOptions, Wire};
use tiny_config::ReasoningLevel;

const WIRE: Wire = Wire::OpenAiResponses;

/// A reply in the Responses shape: a reasoning item, an optional message, then the calls.
pub(in crate::agent) fn reply(calls: &[(&str, &str, Value)], text: &str) -> Value {
    let mut output = vec![json!({
        "id":"rs_1","type":"reasoning","summary":[{"type":"summary_text","text":"Plan"}],
        "encrypted_content":"opaque-reasoning-blob","created_by":"model"
    })];
    if !text.is_empty() {
        output.push(
            json!({"id":"msg_1","type":"message","role":"assistant","status":"completed",
            "phase":"commentary","content":[{"type":"output_text","text":text,"annotations":[]}]}),
        );
    }
    for (id, name, args) in calls {
        output.push(
            json!({"id":format!("fc_{id}"),"type":"function_call","call_id":id,
            "name":name,"arguments":args.to_string(),"status":"completed"}),
        );
    }
    json!({"id":"resp_1","object":"response","status":"completed","output":output,
        "usage":{"input_tokens":10,"output_tokens":4,"total_tokens":14}})
}

fn sent(body: &Value) -> Value {
    serde_json::to_value(super::input::Sent { wire: WIRE, body }).unwrap()
}

#[test]
fn the_body_is_stateless_input_led_by_a_developer_message() {
    let body = WIRE.body("gpt-test", &[Message::User("hi".into())]);
    assert_eq!(WIRE.rows_key(), "input");
    assert_eq!(body["store"], false);
    assert!(body.get("instructions").is_none());
    assert!(body.get("previous_response_id").is_none());
    assert_eq!(body["input"][0]["role"], "developer");
    assert_eq!(WIRE.instruction_rows(), 1);
    assert_eq!(body["input"][1], json!({"role":"user","content":"hi"}));
}

#[test]
fn a_round_goes_back_unchanged_and_its_results_name_their_call_ids() {
    let reply = reply(&[("call_a", "search", json!({"path":"a"}))], "Looking.");
    let batch = WIRE.batch(&reply, 0).unwrap().unwrap();
    assert_eq!(
        batch.calls,
        [
            json!({"id":"call_a","type":"function","function":{"name":"search","arguments":"{\"path\":\"a\"}"}})
        ]
    );
    let items = batch.assistant["output"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["encrypted_content"], "opaque-reasoning-blob");
    assert!(items[0].get("created_by").is_none());
    assert_eq!(items[1], reply["output"][1]);
    let results = WIRE.results(
        &batch.assistant,
        &[(batch.calls[0].clone(), json!({"ok":1}))],
    );
    assert_eq!(
        results,
        [json!({"type":"function_call_output","call_id":"call_a","output":"{\"ok\":1}"})]
    );
    let mut body = WIRE.body("gpt-test", &[Message::User("go".into())]);
    let rows = body["input"].as_array_mut().unwrap();
    rows.push(batch.assistant.clone());
    rows.extend(results);
    let input = sent(&body)["input"].as_array().unwrap().clone();
    assert_eq!(input.len(), 6);
    assert_eq!(input[2]["type"], "reasoning");
    assert_eq!(input[4]["type"], "function_call");
    assert_eq!(input[5]["call_id"], "call_a");
    assert!(WIRE.batch(&self::reply(&[], "Done."), 1).unwrap().is_none());
    assert_eq!(WIRE.decode(&self::reply(&[], "Done.")).unwrap(), "Done.");
}

#[test]
fn tool_images_travel_inside_their_function_output() {
    let call = json!({"id":"shot","type":"function","function":{"name":"read","arguments":"{}"}});
    let png = "iVBORw0KGgo=";
    let result = json!({"content":[{"type":"image","mimeType":"image/png","data":png}]});
    let rows = WIRE.results(&json!({}), &[(call, result)]);
    assert_eq!(rows.len(), 1);
    let output = rows[0]["output"].as_array().unwrap();
    assert_eq!(output[0]["type"], "input_text");
    assert!(!output[0]["text"].as_str().unwrap().contains(png));
    assert_eq!(
        output[1]["image_url"],
        format!("data:image/png;base64,{png}")
    );
}

#[test]
fn tools_are_declared_flat_and_best_effort() {
    let mut body = WIRE.body("gpt-test", &[]);
    let definition = json!({"type":"function","function":{"name":"read","description":"Read",
        "parameters":{"type":"object"}}});
    WIRE.register(&mut body, vec![definition]);
    assert_eq!(
        body["tools"],
        json!([{"type":"function","name":"read","description":"Read",
            "parameters":{"type":"object"},"strict":false}])
    );
}

#[test]
fn a_cut_reply_keeps_its_text_and_cut_tool_calls_never_run() {
    let mut text_only = reply(&[], "The first half");
    text_only["status"] = json!("incomplete");
    text_only["incomplete_details"] = json!({"reason":"max_output_tokens"});
    let text = WIRE.decode(&text_only).unwrap();
    assert!(text.starts_with("The first half"), "{text}");
    assert!(text.ends_with(&WIRE.cut_notice(&text_only).unwrap()));
    assert!(text.contains("max_output_tokens"));
    let mut calls = reply(&[("c", "write", json!({}))], "");
    calls["status"] = json!("incomplete");
    calls["incomplete_details"] = json!({"reason":"max_output_tokens"});
    let error = WIRE.batch(&calls, 0).err().unwrap().to_string();
    assert!(error.contains("not run"), "{error}");
}

#[test]
fn a_refused_filtered_or_failed_response_ends_the_turn_and_says_why() {
    let mut refusal = reply(&[], "");
    refusal["output"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"message","role":"assistant",
        "content":[{"type":"refusal","refusal":"I can't help with that."}]}));
    let error = WIRE.decode(&refusal).unwrap_err().to_string();
    assert!(error.contains("declined"), "{error}");
    let mut filtered = reply(&[], "partial");
    filtered["status"] = json!("incomplete");
    filtered["incomplete_details"] = json!({"reason":"content_filter"});
    let error = WIRE.decode(&filtered).unwrap_err().to_string();
    assert!(error.contains("content_filter"), "{error}");
    let mut failed = reply(&[], "");
    failed["status"] = json!("failed");
    failed["error"] = json!({"code":"server_error","message":"echo fixture-secret"});
    let error = WIRE.batch(&failed, 0).err().unwrap().to_string();
    assert!(error.contains("server_error") && !error.contains("fixture-secret"));
}

#[test]
fn reasoning_asks_for_summaries_and_encrypted_reasoning_and_strips_in_two_steps() {
    let mut req = request("https://api.openai.com/v1".into(), WIRE);
    req.options = TurnOptions::with_reasoning(Reasoning {
        level: Some(ReasoningLevel::Max),
        max_output_tokens: Some(9_000),
    });
    let mut body = WIRE.body(&req.model, &req.messages);
    reasoning::apply(&req, &mut body, true, false);
    assert_eq!(
        body["reasoning"],
        json!({"summary":"auto","effort":"xhigh"})
    );
    assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(body["max_output_tokens"], 9_000);
    // An organization not verified for summaries refuses `reasoning.summary` alone.
    assert!(reasoning::strip(&mut body));
    assert_eq!(body["reasoning"], json!({"effort":"xhigh"}));
    assert!(reasoning::strip(&mut body));
    assert!(body.get("reasoning").is_none() && body.get("include").is_none());
    assert!(!reasoning::strip(&mut body));
    let mut refused = WIRE.body(&req.model, &req.messages);
    reasoning::apply(&req, &mut refused, true, true);
    assert!(refused.get("reasoning").is_none() && refused.get("include").is_none());
    assert_eq!(refused["max_output_tokens"], 9_000);
}

#[test]
fn attachments_become_input_parts_and_audio_is_named_not_sent() {
    let parts = [
        MediaPart::Image {
            mime_type: "image/png".into(),
            data: "AAAA".into(),
        },
        MediaPart::Document {
            mime_type: "application/pdf".into(),
            name: None,
            data: "BBBB".into(),
        },
        MediaPart::Audio {
            mime_type: "audio/wav".into(),
            data: "CCCC".into(),
        },
    ];
    let row = crate::agent::context::multimodal::encode_user_media(WIRE, "look", &parts);
    let content = row["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "input_text");
    assert!(content[0]["text"].as_str().unwrap().contains("audio/wav"));
    assert_eq!(content[1]["image_url"], "data:image/png;base64,AAAA");
    assert_eq!(content[2]["type"], "input_file");
    assert_eq!(content[2]["file_data"], "data:application/pdf;base64,BBBB");
    assert!(!row.to_string().contains("CCCC"));
}

#[test]
fn usage_counts_cached_and_reasoning_tokens() {
    let mut usage = crate::usage::TurnUsage::default();
    usage.observe(
        WIRE,
        &json!({"usage":{"input_tokens":80,"output_tokens":10,"total_tokens":90,
            "input_tokens_details":{"cached_tokens":20,"cache_write_tokens":5},
            "output_tokens_details":{"reasoning_tokens":4}}}),
    );
    assert_eq!(usage.input.tokens, Some(80));
    assert_eq!(usage.output.tokens, Some(10));
    assert_eq!(usage.cache_read.tokens, Some(20));
    assert_eq!(usage.cache_write.tokens, Some(5));
    assert_eq!(usage.reasoning.tokens, Some(4));
}

/// An organization not verified for summaries refuses `reasoning.summary`: the request goes again
/// with the effort and the encrypted reasoning; a model that takes no reasoning fields at all
/// refuses `include` next, and the request goes once more without them.
#[test]
fn a_refused_summary_keeps_the_effort_and_a_refused_include_drops_the_rest() {
    use crate::agent::State;
    use crate::agent::tests::{model_response, model_turn};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut req = request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        WIRE,
    );
    req.options = TurnOptions::with_reasoning(Reasoning {
        level: Some(ReasoningLevel::High),
        max_output_tokens: None,
    });
    let server = std::thread::spawn(move || {
        let summary = json!({"error":{"message":"Your organization must be verified to generate \
            reasoning summaries.","type":"invalid_request_error","param":"reasoning.summary",
            "code":"unsupported_value"}});
        let first = model_response(&listener, &summary, "400 Bad Request");
        assert_eq!(first["reasoning"]["summary"], "auto");
        let include = json!({"error":{"message":"Encrypted content is not supported with this \
            model.","type":"invalid_request_error","param":"include","code":null}});
        let second = model_response(&listener, &include, "400 Bad Request");
        assert_eq!(second["reasoning"], json!({"effort":"high"}));
        assert_eq!(second["include"], json!(["reasoning.encrypted_content"]));
        let third = model_turn(&listener, &reply(&[], "ok"));
        assert!(third.get("reasoning").is_none() && third.get("include").is_none());
    });
    let state = std::sync::Mutex::new(State::default());
    let mut body = WIRE.body(&req.model, &req.messages);
    let answer = crate::agent::transport::send_tool_step(&req, &mut body, &state).unwrap();
    assert_eq!(WIRE.decode(&answer).unwrap(), "ok");
    server.join().unwrap();
}

#[test]
fn https_hosts_get_the_cache_key_and_api_openai_com_also_the_retention() {
    use crate::agent::{CachePolicy, instructions};
    for (base, key, retention) in [
        ("https://api.openai.com/v1", true, true),
        ("https://gateway.example/v1", true, false),
        ("http://127.0.0.1/v1", false, false),
    ] {
        let mut req = request(base.into(), WIRE);
        req.options.routing_key = Some("opaque-workspace-key".into());
        req.options.cache_policy = CachePolicy::Long;
        let mut body = WIRE.body(&req.model, &req.messages);
        instructions::conversation_cache(&req, &mut body);
        assert_eq!(body.get("prompt_cache_key").is_some(), key, "{base}");
        assert_eq!(
            body.get("prompt_cache_retention").is_some(),
            retention,
            "{base}"
        );
    }
    let mut body = WIRE.body("gpt-test", &[Message::User("q".into())]);
    instructions::prepend_note(&mut body, WIRE, "workspace note");
    assert_eq!(body["input"][0]["role"], "developer");
    assert_eq!(body["input"][1]["content"], "workspace note");
}
