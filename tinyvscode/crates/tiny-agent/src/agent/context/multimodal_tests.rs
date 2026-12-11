use std::path::Path;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;

use super::*;
use crate::direct::history::History;

const TINY_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

#[test]
fn parses_all_prompt_block_types_blocks_secrets_and_roundtrips_journal() {
    let pdf_b64 = STANDARD.encode(b"%PDF-1.4\n1 0 obj<<>>endobj\n%%EOF");
    let wav_b64 = STANDARD.encode(b"RIFF$\x00\x00\x00WAVEfmt ");

    let blocks = vec![
        json!({"type": "text", "text": "Inspect assets:"}),
        json!({"type": "image", "mimeType": "image/png", "data": TINY_PNG_B64}),
        json!({"type": "document", "mimeType": "application/pdf", "name": "spec.pdf", "data": pdf_b64}),
        json!({"type": "audio", "mimeType": "audio/wav", "data": wav_b64}),
        json!({"type": "resource", "resource": {"uri": "file:///notes.md", "text": "spec note"}}),
        json!({"type": "resource_link", "uri": "https://example.com/a", "name": "Doc A"}),
    ];

    let msg = parse_prompt_blocks(&blocks, Some("MY_SECRET")).unwrap();
    assert!(msg.is_user());
    let Message::UserMedia { text, parts } = &msg else {
        panic!("expected UserMedia");
    };
    assert!(
        text.contains("Inspect assets:") && text.contains("spec note") && text.contains("Doc A")
    );
    assert_eq!(parts.len(), 3);

    // Secret in text or document filename must fail:
    assert!(
        parse_prompt_blocks(
            &[json!({"type": "text", "text": "leak MY_SECRET"})],
            Some("MY_SECRET")
        )
        .is_err()
    );
    assert!(
        parse_prompt_blocks(
            &[json!({"type": "image", "mimeType": "image/png", "data": "not-valid-base64!!!"})],
            None
        )
        .is_err()
    );

    // Wire encoding across OpenAI, Anthropic, and Gemini:
    let oai = encode_user_media(Wire::OpenAiChat, text, parts);
    let oai_parts = oai["content"].as_array().unwrap();
    assert_eq!(oai_parts[0]["type"], "text");
    assert_eq!(oai_parts[1]["type"], "image_url");
    assert_eq!(oai_parts[2]["type"], "file");
    assert_eq!(oai_parts[3]["type"], "input_audio");

    let anth = encode_user_media(
        Wire::AnthropicMessages {
            adaptive_thinking: true,
        },
        text,
        parts,
    );
    let anth_parts = anth["content"].as_array().unwrap();
    assert_eq!(anth_parts[0]["type"], "image");
    assert_eq!(anth_parts[1]["type"], "document");
    assert_eq!(anth_parts[2]["type"], "text");
    assert!(
        anth_parts[2]["text"]
            .as_str()
            .unwrap()
            .contains("unsupported on Anthropic Messages wire")
    );

    let gem = encode_user_media(Wire::GeminiGenerateContent, text, parts);
    assert_eq!(gem["parts"].as_array().unwrap().len(), 4);

    // Journal roundtrip preserves UserMedia attachments!
    let parent =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&parent).unwrap();
    let dir = tempfile::tempdir_in(parent).unwrap();
    let journal = History(dir.path().to_owned(), None);
    journal
        .write(
            "direct-mm-test",
            "/ws",
            std::slice::from_ref(&msg),
            false,
            "m1",
        )
        .unwrap();
    let (loaded, pending, _) = journal.load("direct-mm-test", "/ws").unwrap();
    assert!(!pending);
    let Message::UserMedia {
        text: lt,
        parts: lp,
    } = &loaded[0]
    else {
        panic!("expected restored UserMedia");
    };
    assert_eq!(lt, text);
    assert_eq!(lp.as_ref(), parts.as_ref());
}

#[test]
fn tool_image_results_encode_natively_on_anthropic_openai_and_gemini() {
    let call = json!({"id": "call-img", "type": "function", "function": {"name": "mcp", "arguments": "{}"}});
    let tool_out = json!({
        "content": [
            {"type": "text", "text": "Captured screenshot"},
            {"type": "image", "mimeType": "image/png", "data": TINY_PNG_B64}
        ]
    });

    // Anthropic: native `image` inside `tool_result.content[]`, zero raw base64 inside text block!
    let anth = Wire::AnthropicMessages {
        adaptive_thinking: false,
    }
    .results(&json!({}), &[(call.clone(), tool_out.clone())]);
    let anth_tr = &anth[0]["content"][0];
    assert_eq!(anth_tr["type"], "tool_result");
    assert_eq!(anth_tr["content"][0]["type"], "image");
    assert!(
        !anth_tr["content"][1]["text"]
            .as_str()
            .unwrap()
            .contains(TINY_PNG_B64)
    );

    // OpenAI: compact `role: "tool"` + companion `image_url` user vision message!
    let oai = Wire::OpenAiChat.results(&json!({}), &[(call.clone(), tool_out.clone())]);
    assert_eq!(oai.len(), 2);
    assert_eq!(oai[0]["role"], "tool");
    assert!(!oai[0]["content"].as_str().unwrap().contains(TINY_PNG_B64));
    assert_eq!(oai[1]["role"], "user");
    assert_eq!(oai[1]["content"][1]["type"], "image_url");

    // Gemini: the image travels in its `functionResponse.parts`.
    let gem = Wire::GeminiGenerateContent.results(
        &json!({"parts": [{"functionCall": {"id": "call-img", "name": "mcp"}}]}),
        &[(call, tool_out)],
    );
    assert_eq!(gem[0]["parts"].as_array().unwrap().len(), 1);
    assert_eq!(
        gem[0]["parts"][0]["functionResponse"]["parts"][0]["inlineData"]["mimeType"],
        "image/png"
    );
}

#[test]
fn xai_refuses_an_image_format_it_cannot_read_and_names_the_ones_it_can() {
    let gif = STANDARD.encode(b"GIF89a\x01\x00\x01\x00");
    let attach = |mime: &str, data: &str| {
        parse_prompt_blocks(
            &[json!({"type": "image", "mimeType": mime, "data": data})],
            None,
        )
        .unwrap()
    };
    let animated = attach("image/gif", &gif);
    let error = check_provider_images(tiny_config::ApiPreset::XAI.base_url, &animated)
        .unwrap_err()
        .to_string();
    for named in ["image/gif", "JPEG", "PNG", "WebP"] {
        assert!(error.contains(named), "{error}");
    }
    check_provider_images(
        tiny_config::ApiPreset::XAI.base_url,
        &attach("image/png", TINY_PNG_B64),
    )
    .unwrap();
    // Other hosts keep every format the prompt parser accepts.
    check_provider_images(tiny_config::ApiPreset::OPENAI.base_url, &animated).unwrap();
    check_provider_images(
        tiny_config::ApiPreset::XAI.base_url,
        &Message::User("hi".into()),
    )
    .unwrap();
}
