//! Shrinks the payload of an old tool result to a receipt, per wire, keeping the row itself
//! (its ids, its order) so the conversation stays well formed.
use serde_json::{Value, json};

use super::{PRUNE_MIN_TEXT_BYTES, PRUNED_RECEIPT};
use crate::agent::Wire;

pub(super) fn scrub_row_tool_payload(wire: Wire, row: &mut Value) -> bool {
    let mut changed = false;
    match wire {
        Wire::OpenAiChat if row["role"] == "tool" => {
            if row["content"]
                .as_str()
                .is_some_and(|s| s.len() > PRUNE_MIN_TEXT_BYTES)
            {
                row["content"] = json!(PRUNED_RECEIPT);
                changed = true;
            }
        }
        Wire::OpenAiResponses if row["type"] == "function_call_output" => {
            // A string, or `input_text` and `input_image` parts: measured and pruned whole.
            let big = match &row["output"] {
                Value::String(text) => text.len() > PRUNE_MIN_TEXT_BYTES,
                other => other.to_string().len() > PRUNE_MIN_TEXT_BYTES,
            };
            if big {
                row["output"] = json!(PRUNED_RECEIPT);
                changed = true;
            }
        }
        Wire::AnthropicMessages { .. } if row["role"] == "user" => {
            if let Some(blocks) = row["content"].as_array_mut() {
                for b in blocks {
                    if b["type"] == "tool_result" {
                        let big = b["content"]
                            .as_str()
                            .is_some_and(|s| s.len() > PRUNE_MIN_TEXT_BYTES)
                            || (b["content"].is_array()
                                && b["content"].to_string().len() > PRUNE_MIN_TEXT_BYTES);
                        if big {
                            b["content"] = json!(PRUNED_RECEIPT);
                            changed = true;
                        }
                    }
                }
            }
        }
        Wire::GeminiGenerateContent if row["role"] == "user" => {
            if let Some(parts) = row["parts"].as_array_mut() {
                for p in parts {
                    // Measured with its images (`functionResponse.parts`), as Anthropic's
                    // tool results are, and pruned with them.
                    if p.get("functionResponse").is_some()
                        && p["functionResponse"].to_string().len() > PRUNE_MIN_TEXT_BYTES
                    {
                        p["functionResponse"]["response"] =
                            json!({ "content": [{ "type": "text", "text": PRUNED_RECEIPT }] });
                        if let Some(response) = p["functionResponse"].as_object_mut() {
                            response.remove("parts");
                        }
                        changed = true;
                    }
                }
            }
        }
        _ => {}
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Gemini result whose text is short but whose images are large is pruned, images and
    /// all; a small one is kept.
    #[test]
    fn a_gemini_result_is_measured_and_pruned_with_its_images() {
        let image = "A".repeat(PRUNE_MIN_TEXT_BYTES + 1);
        let mut row = json!({"role":"user","parts":[{"functionResponse":{"name":"shot",
            "response":{"result":"ok"},"parts":[{"inlineData":{"mimeType":"image/png","data":image}}]}}]});
        assert!(scrub_row_tool_payload(
            Wire::GeminiGenerateContent,
            &mut row
        ));
        let response = &row["parts"][0]["functionResponse"];
        assert!(response.get("parts").is_none());
        assert_eq!(response["response"]["content"][0]["text"], PRUNED_RECEIPT);
        let mut small = json!({"role":"user","parts":[{"functionResponse":{"name":"shot","response":{"result":"ok"}}}]});
        assert!(!scrub_row_tool_payload(
            Wire::GeminiGenerateContent,
            &mut small
        ));
    }

    /// A Responses tool output, text or parts with images, is pruned whole; its `call_id`
    /// stays, so the call keeps its answer.
    #[test]
    fn a_responses_output_is_pruned_whole_and_keeps_its_call_id() {
        let big = "A".repeat(PRUNE_MIN_TEXT_BYTES + 1);
        for output in [
            json!(big),
            json!([{"type":"input_text","text":"ok"},{"type":"input_image","image_url":big}]),
        ] {
            let mut row = json!({"type":"function_call_output","call_id":"c1","output":output});
            assert!(scrub_row_tool_payload(Wire::OpenAiResponses, &mut row));
            assert_eq!(
                row,
                json!({"type":"function_call_output","call_id":"c1","output":PRUNED_RECEIPT})
            );
        }
        let mut small = json!({"type":"function_call_output","call_id":"c1","output":"ok"});
        assert!(!scrub_row_tool_payload(Wire::OpenAiResponses, &mut small));
    }
}
