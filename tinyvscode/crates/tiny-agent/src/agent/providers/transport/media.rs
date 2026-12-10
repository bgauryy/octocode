//! Fits a request's media to what its model and host read, at send time, wherever the media
//! came from (an attachment or a tool's result):
//! - a Gemini function result's images: Gemini 3 and later read them inside
//!   `functionResponse.parts`; earlier models refuse that form (HTTP 400), so for them the
//!   images travel as plain `inlineData` parts right after their `functionResponse`;
//! - xAI reads JPEG, PNG and WebP: a GIF a tool returned is replaced by a note saying so,
//!   instead of failing the whole request.
use serde_json::Value;

use super::super::Wire;
use super::Request;

pub(super) fn fit(request: &Request, body: &mut Value) {
    gemini_function_media(request, body);
    xai_images(request, body);
}

fn gemini_function_media(request: &Request, body: &mut Value) {
    if !matches!(request.wire, Wire::GeminiGenerateContent)
        || super::reasoning::gemini_three_or_later(&request.model)
    {
        return;
    }
    let Some(contents) = body["contents"].as_array_mut() else {
        return;
    };
    for content in contents {
        let Some(parts) = content["parts"].as_array_mut() else {
            continue;
        };
        let mut flat = Vec::with_capacity(parts.len());
        for mut part in parts.drain(..) {
            // `get_mut`, not `[]`: indexing would add a null `functionResponse` to every part.
            let media = part
                .get_mut("functionResponse")
                .and_then(Value::as_object_mut)
                .and_then(|response| response.remove("parts"));
            flat.push(part);
            if let Some(Value::Array(media)) = media {
                flat.extend(media);
            }
        }
        *parts = flat;
    }
}

/// The note left where xAI would have refused an image.
const XAI_GIF_NOTE: &str =
    "[An image was left out: xAI reads JPEG, PNG and WebP, and this one is a GIF.]";

fn xai_images(request: &Request, body: &mut Value) {
    if !crate::agent::providers::discover::is_xai(&request.base_url) {
        return;
    }
    let Some(messages) = body["messages"].as_array_mut() else {
        return;
    };
    for part in messages
        .iter_mut()
        .filter_map(|message| message["content"].as_array_mut())
        .flatten()
    {
        let gif = part
            .pointer("/image_url/url")
            .and_then(Value::as_str)
            .is_some_and(|url| url.starts_with("data:image/gif"));
        if gif {
            *part = serde_json::json!({"type":"text","text":XAI_GIF_NOTE});
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body() -> Value {
        json!({"contents":[{"role":"user","parts":[
            {"functionResponse":{"name":"shot","response":{"result":"ok"},
                "parts":[{"inlineData":{"mimeType":"image/png","data":"AAA"}}]}},
            {"text":"next"}
        ]}]})
    }

    /// Gemini 3 keeps the images nested; Gemini 2.5 and unknown models get them beside the
    /// response; other wires are untouched.
    #[test]
    fn function_images_follow_what_each_gemini_model_reads() {
        let mut request = crate::agent::tests::request(
            "https://example.invalid".into(),
            Wire::GeminiGenerateContent,
        );
        for (model, nested) in [
            ("gemini-3-pro-preview", true),
            ("gemini-flash-latest", true),
            ("gemini-2.5-flash", false),
            ("gemini-2.0-flash", false),
            ("tuned-model", false),
        ] {
            request.model = model.into();
            let mut sent = body();
            fit(&request, &mut sent);
            let parts = &sent["contents"][0]["parts"];
            if nested {
                assert_eq!(sent, body(), "{model}");
            } else {
                assert!(
                    parts[0]["functionResponse"].get("parts").is_none(),
                    "{model}"
                );
                assert_eq!(parts[1]["inlineData"]["data"], "AAA", "{model}");
                assert_eq!(parts[2], json!({"text":"next"}), "{model}");
            }
        }
        request.wire = Wire::OpenAiChat;
        request.model = "gemini-2.5-flash".into();
        let mut sent = body();
        fit(&request, &mut sent);
        assert_eq!(sent, body());
    }

    /// A GIF a tool returned never reaches xAI, which would refuse the whole request; other
    /// images and other hosts are untouched.
    #[test]
    fn xai_gets_a_note_in_place_of_a_gif() {
        let base = tiny_config::ApiPreset::XAI.base_url;
        let mut request = crate::agent::tests::request(base.into(), Wire::OpenAiChat);
        let image = |mime: &str| json!({"type":"image_url","image_url":{"url":format!("data:{mime};base64,AAA")}});
        let body = || json!({"messages":[{"role":"user","content":[image("image/gif"), image("image/png")]}]});
        let mut sent = body();
        fit(&request, &mut sent);
        assert_eq!(sent["messages"][0]["content"][0]["text"], XAI_GIF_NOTE);
        assert_eq!(sent["messages"][0]["content"][1], image("image/png"));
        request.base_url = tiny_config::ApiPreset::OPENAI.base_url.into();
        let mut sent = body();
        fit(&request, &mut sent);
        assert_eq!(sent, body());
    }
}
