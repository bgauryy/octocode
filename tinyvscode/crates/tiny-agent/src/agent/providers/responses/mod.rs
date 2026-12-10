//! `OpenAI` Responses (`POST {base}/responses`), stateless: `store: false` and no
//! `previous_response_id`, so every request carries the whole conversation as `input` items.
//!
//! A round's output items (reasoning with its `encrypted_content`, messages, function calls) stay
//! together as one assistant row, `{"role":"assistant","output":[items]}`, so everything that
//! handles a reply as one row (history, steer, compaction) keeps them as a unit; the request lists
//! them flat ([`input::Sent`]). They go back unchanged, so a reasoning model keeps its reasoning
//! across tool rounds. Sources: developers.openai.com `api/docs/guides/reasoning` ("Preserve
//! reasoning without stored responses"), `api/docs/guides/function-calling`, and `openai-node`
//! `src/lib/responses/ResponseInputItems.ts` (an output item replays as an input item).
pub(in crate::agent) mod input;
#[cfg(test)]
pub(in crate::agent) mod tests;

use std::fmt::Write as _;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::agent::context::multimodal::{MediaPart, extract_tool_images};

/// The instructions as the conversation's first, `developer`, message. Not the top-level
/// `instructions` field: GPT-6.2 and later append that after `input` and bill it uncached even
/// on a cache hit (`api/docs/guides/prompt-caching`).
pub(in crate::agent) fn instructions_row(instructions: &str) -> Value {
    json!({"role":"developer","content":instructions})
}

pub(in crate::agent) fn body(model: &str, rows: Vec<Value>) -> Value {
    let mut body = json!({"model":model,"store":false});
    body["input"] = Value::Array(rows);
    body
}

/// A reply's output items as one assistant row. `created_by` is output-only provenance that
/// `toResponseInputItems` removes before an item goes back.
pub(in crate::agent) fn assistant_row(reply: &Value) -> Value {
    let items: Vec<Value> = reply["output"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let mut item = item.clone();
            if let Some(fields) = item.as_object_mut() {
                fields.remove("created_by");
            }
            item
        })
        .collect();
    json!({"role":"assistant","output":items})
}

/// The output items of an assistant row ([`assistant_row`]); `None` for any other row.
pub(in crate::agent) fn output_items(row: &Value) -> Option<&Vec<Value>> {
    (row["role"] == "assistant")
        .then(|| row["output"].as_array())
        .flatten()
}

fn function_calls(reply: &Value) -> impl Iterator<Item = &Value> {
    reply["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "function_call")
}

/// The reply's function calls in the harness's one call shape; a call's id is its `call_id`,
/// which its `function_call_output` names.
pub(in crate::agent) fn calls(reply: &Value) -> Result<Vec<Value>> {
    reply["output"]
        .as_array()
        .context("Missing response output")?;
    function_calls(reply)
        .map(|item| {
            let id = item["call_id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .context("A function call has no call_id")?;
            let name = item["name"]
                .as_str()
                .context("A function call has no name")?;
            let arguments = item["arguments"]
                .as_str()
                .context("A function call has no arguments")?;
            Ok(json!({"id":id,"type":"function","function":{"name":name,"arguments":arguments}}))
        })
        .collect()
}

pub(in crate::agent) fn has_calls(reply: &Value) -> bool {
    function_calls(reply).next().is_some()
}

/// Whether the response stopped at its output-token limit (`status: "incomplete"`,
/// `incomplete_details.reason: "max_output_tokens"`).
pub(in crate::agent) fn cut_at_limit(reply: &Value) -> bool {
    reply["status"] == "incomplete" && reply["incomplete_details"]["reason"] == "max_output_tokens"
}

fn message_parts<'a>(reply: &'a Value, kind: &'a str) -> impl Iterator<Item = &'a Value> {
    reply["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "message")
        .filter_map(|item| item["content"].as_array())
        .flatten()
        .filter(move |part| part["type"] == kind)
}

pub(in crate::agent) fn public_text(reply: &Value) -> String {
    message_parts(reply, "output_text")
        .filter_map(|part| part["text"].as_str())
        .collect()
}

/// Whether a message of the reply is a refusal (`type: "refusal"` content).
pub(in crate::agent) fn refused(reply: &Value) -> bool {
    message_parts(reply, "refusal").next().is_some()
}

fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

/// Ends the turn unless the response completed, or stopped at its output-token limit (which
/// keeps its partial answer). A reply without a status passes, as one without a Chat
/// `finish_reason` does.
pub(in crate::agent) fn check_status(reply: &Value) -> Result<()> {
    let Some(status) = reply.get("status") else {
        return Ok(());
    };
    let status = status.as_str().unwrap_or_default();
    match status {
        "completed" => Ok(()),
        "incomplete" => match reply["incomplete_details"]["reason"].as_str() {
            Some("max_output_tokens") => Ok(()),
            Some("content_filter") => bail!(
                "The provider's content filter stopped the answer (content_filter). Rephrase the \
                 request or remove that content."
            ),
            other => bail!(
                "Provider stopped before completing the response ({})",
                clean(other.unwrap_or(status))
            ),
        },
        // The message stays with the provider: only its fixed error code is shown.
        "failed" => bail!(
            "Provider failed the response ({})",
            clean(reply["error"]["code"].as_str().unwrap_or(status))
        ),
        "" => bail!("Provider stopped before completing the response"),
        other => bail!(
            "Provider stopped before completing the response ({})",
            clean(other)
        ),
    }
}

/// Function tools. `strict: false` keeps the best-effort calling Chat Completions has: left
/// out, Responses tries to make each schema strict (`api/docs/guides/function-calling`).
pub(in crate::agent) fn tools(definitions: Vec<Value>) -> Value {
    definitions
        .into_iter()
        .map(|definition| {
            let function = &definition["function"];
            json!({
                "type":"function","name":function["name"],"description":function["description"],
                "parameters":function["parameters"],"strict":false
            })
        })
        .collect()
}

/// One `function_call_output` item per result, naming its call's `call_id`. A result's images
/// travel in its own output, which takes `input_text` and `input_image` parts
/// (`openai-python` `types/responses/response_input_item_param.py`, `FunctionCallOutput`).
pub(in crate::agent) fn results(results: &[(Value, Value)]) -> Vec<Value> {
    results
        .iter()
        .map(|(call, raw)| {
            let mut result = raw.clone();
            let images = extract_tool_images(&mut result);
            let text = result.to_string();
            let output = if images.is_empty() {
                json!(text)
            } else {
                let mut parts = vec![json!({"type":"input_text","text":text})];
                parts.extend(images.into_iter().map(|(mime, data)| {
                    json!({"type":"input_image","image_url":format!("data:{mime};base64,{data}")})
                }));
                Value::Array(parts)
            };
            json!({"type":"function_call_output","call_id":call["id"],"output":output})
        })
        .collect()
}

/// An attachment message: `input_text`, `input_image` and `input_file` parts, the content a
/// Responses message takes (`types/responses/response_input_content_param.py`); audio is not one.
pub(in crate::agent) fn user_media(text: &str, parts: &[MediaPart]) -> Value {
    let mut content = Vec::with_capacity(parts.len() + 1);
    let mut notes = String::new();
    for part in parts {
        match part {
            MediaPart::Image { mime_type, data } => content.push(json!({
                "type":"input_image","image_url":format!("data:{mime_type};base64,{data}")
            })),
            MediaPart::Document {
                mime_type,
                name,
                data,
            } => content.push(json!({
                "type":"input_file","filename":name.as_deref().unwrap_or("document.pdf"),
                "file_data":format!("data:{mime_type};base64,{data}")
            })),
            MediaPart::Audio { mime_type, .. } => {
                let _ = write!(
                    notes,
                    "\n[Attached audio ({mime_type}) omitted: unsupported on the OpenAI Responses wire]"
                );
            }
        }
    }
    content.insert(
        0,
        json!({"type":"input_text","text":format!("{text}{notes}")}),
    );
    json!({"role":"user","content":content})
}
