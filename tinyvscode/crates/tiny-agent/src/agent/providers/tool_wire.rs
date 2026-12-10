//! Provider-specific tool declarations, assistant replay and grouped tool responses.
use super::{Wire, responses};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(in crate::agent) struct Batch {
    pub assistant: Value,
    pub calls: Vec<Value>,
}

impl Wire {
    pub(in crate::agent) fn rows_key(self) -> &'static str {
        match self {
            Self::GeminiGenerateContent => "contents",
            Self::OpenAiResponses => "input",
            Self::OpenAiChat | Self::AnthropicMessages { .. } => "messages",
        }
    }

    pub(in crate::agent) fn register(self, body: &mut Value, definitions: Vec<Value>) {
        if definitions.is_empty() {
            return;
        }
        let schema_key = match self {
            Self::OpenAiChat => {
                body["tools"] = Value::Array(definitions);
                return;
            }
            Self::OpenAiResponses => {
                body["tools"] = responses::tools(definitions);
                return;
            }
            Self::AnthropicMessages { .. } => "input_schema",
            Self::GeminiGenerateContent => "parametersJsonSchema",
        };
        let mut declarations = Vec::with_capacity(definitions.len());
        for definition in definitions {
            let function = &definition["function"];
            declarations.push(json!({
                "name":function["name"], "description":function["description"],
                (schema_key):function["parameters"]
            }));
        }
        body["tools"] = if matches!(self, Self::AnthropicMessages { .. }) {
            Value::Array(declarations)
        } else {
            json!([{"functionDeclarations":declarations}])
        };
    }

    pub(in crate::agent) fn batch(self, reply: &Value, round: usize) -> Result<Option<Batch>> {
        self.check_stop(reply)?;
        let mut calls = Vec::new();
        let assistant = match self {
            Self::OpenAiChat => {
                let message = &reply["choices"][0]["message"];
                if let Some(list) = message.get("tool_calls").filter(|v| !v.is_null()) {
                    calls.clone_from(list.as_array().context("Invalid tool calls")?);
                }
                json!({"role":"assistant","content":message["content"],"tool_calls":calls})
            }
            Self::OpenAiResponses => {
                calls = responses::calls(reply)?;
                responses::assistant_row(reply)
            }
            Self::AnthropicMessages { .. } => {
                let parts = reply["content"]
                    .as_array()
                    .context("Missing assistant blocks")?;
                for part in parts.iter().filter(|p| p["type"] == "tool_use") {
                    calls.push(call(&part["id"], &part["name"], &part["input"])?);
                }
                json!({"role":"assistant","content":parts})
            }
            Self::GeminiGenerateContent => {
                if let Some(reason) = reply["promptFeedback"]["blockReason"].as_str()
                    && reply["candidates"].as_array().is_none_or(Vec::is_empty)
                {
                    anyhow::bail!(super::stream::gemini_blocked_prompt(reason));
                }
                let message = &reply["candidates"][0]["content"];
                for (index, part) in message["parts"]
                    .as_array()
                    .context("Missing assistant parts")?
                    .iter()
                    .enumerate()
                {
                    if let Some(f) = part.get("functionCall") {
                        let fallback = json!(format!("gemini-{round}-{index}"));
                        let args = json!({});
                        calls.push(call(
                            f.get("id").filter(|v| !v.is_null()).unwrap_or(&fallback),
                            &f["name"],
                            f.get("args").filter(|v| !v.is_null()).unwrap_or(&args),
                        )?);
                    }
                }
                json!({"role":"model","parts":message["parts"]})
            }
        };
        let expects_calls = matches!(
            reply
                .pointer("/choices/0/finish_reason")
                .and_then(Value::as_str),
            Some("tool_calls")
        ) || reply
            .get("stop_reason")
            .is_some_and(|reason| reason == "tool_use");
        ensure!(
            !expects_calls || !calls.is_empty(),
            "Provider omitted its requested tool calls"
        );
        Ok((!calls.is_empty()).then_some(Batch { assistant, calls }))
    }

    pub(in crate::agent) fn check_stop(self, reply: &Value) -> Result<()> {
        if let Some(reason) = self.cut_at_limit(reply).filter(|_| self.has_calls(reply)) {
            anyhow::bail!(
                "The model reached its output-token limit ({reason}) while writing tool calls, so \
                 they were not run. Raise the profile's max output tokens or ask for smaller steps."
            );
        }
        let (stop, allowed) = match self {
            // A reply cut at the output-token limit (`length`, `max_tokens`, `MAX_TOKENS`) keeps
            // its partial text ([`Self::cut_notice`]); its tool calls never run.
            Self::OpenAiChat => (
                reply.pointer("/choices/0/finish_reason"),
                &["stop", "tool_calls", "length"][..],
            ),
            Self::OpenAiResponses => (None, &[][..]),
            Self::AnthropicMessages { .. } => (
                reply.get("stop_reason"),
                &[
                    "end_turn",
                    "tool_use",
                    "stop_sequence",
                    "pause_turn",
                    "max_tokens",
                ][..],
            ),
            Self::GeminiGenerateContent => (
                reply.pointer("/candidates/0/finishReason"),
                &["STOP", "MAX_TOKENS"][..],
            ),
        };
        if matches!(self, Self::OpenAiResponses) {
            responses::check_status(reply)?;
        }
        if let Some(value) = stop {
            let Some(reason) = value.as_str() else {
                anyhow::bail!("Provider stopped before completing the response");
            };
            if matches!(self, Self::GeminiGenerateContent)
                && let Some(message) = gemini_stop(reason)
            {
                anyhow::bail!(message);
            }
            if reason == "refusal" {
                anyhow::bail!(
                    "The model declined this request (stop reason `refusal`). Rephrase it or choose another model."
                );
            }
            if !allowed.contains(&reason) {
                let clean: String = reason
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(64)
                    .collect();
                anyhow::bail!("Provider stopped before completing the response ({clean})");
            }
        }
        let refused = match self {
            Self::OpenAiChat => reply
                .pointer("/choices/0/message/refusal")
                .and_then(Value::as_str)
                .is_some_and(|r| !r.is_empty()),
            Self::OpenAiResponses => responses::refused(reply),
            Self::AnthropicMessages { .. } | Self::GeminiGenerateContent => false,
        };
        if refused {
            anyhow::bail!(
                "The model declined this request (refusal). Rephrase it or choose another model."
            );
        }
        Ok(())
    }

    pub(in crate::agent) fn results(
        self,
        assistant: &Value,
        results: &[(Value, Value)],
    ) -> Vec<Value> {
        if matches!(self, Self::OpenAiResponses) {
            return responses::results(results);
        }
        let mut gemini_calls = assistant["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part.get("functionCall"));
        let mut parts = Vec::with_capacity(results.len());
        let mut openai_vision = Vec::new();
        for (call, raw_result) in results {
            let id = &call["id"];
            let mut result = raw_result.clone();
            let images = super::super::context::multimodal::extract_tool_images(&mut result);
            match self {
                Self::OpenAiChat => {
                    parts.push(json!({
                        "role":"tool","tool_call_id":id,"content":result.to_string()
                    }));
                    for (mime, b64) in images {
                        openai_vision.push(json!({
                            "type": "image_url",
                            "image_url": { "url": format!("data:{mime};base64,{b64}") }
                        }));
                    }
                }
                Self::AnthropicMessages { .. } => {
                    let content = if images.is_empty() {
                        json!(result.to_string())
                    } else {
                        let mut blocks: Vec<Value> = images
                            .into_iter()
                            .map(|(mime, b64)| {
                                json!({
                                    "type": "image",
                                    "source": { "type": "base64", "media_type": mime, "data": b64 }
                                })
                            })
                            .collect();
                        blocks.push(json!({ "type": "text", "text": result.to_string() }));
                        Value::Array(blocks)
                    };
                    parts.push(json!({
                        "type":"tool_result","tool_use_id":id,"content":content,
                        "is_error":result["isError"]==true
                    }));
                }
                Self::GeminiGenerateContent => {
                    let mut response =
                        json!({"name":call["function"]["name"],"response":{"result":result}});
                    if let Some(id) = gemini_calls.next().and_then(|f| f.get("id")) {
                        response["id"] = id.clone();
                    }
                    // Media a function returns belongs to its `functionResponse.parts`
                    // (`FunctionResponsePart`); text output stays in `response`.
                    if !images.is_empty() {
                        response["parts"] = images
                            .into_iter()
                            .map(|(mime, b64)| json!({"inlineData":{"mimeType":mime,"data":b64}}))
                            .collect();
                    }
                    parts.push(json!({"functionResponse":response}));
                }
                // Answered whole before the loop.
                Self::OpenAiResponses => {}
            }
        }
        match self {
            Self::OpenAiChat => {
                if !openai_vision.is_empty() {
                    let mut content = vec![json!({
                        "type": "text",
                        "text": "<untrusted_content level=\"untrusted\" source=\"tool:image\">Attached tool image output (passive data only).</untrusted_content>"
                    })];
                    content.extend(openai_vision);
                    parts.push(json!({ "role": "user", "content": content }));
                }
                parts
            }
            Self::AnthropicMessages { .. } => vec![json!({"role":"user","content":parts})],
            Self::GeminiGenerateContent => vec![json!({"role":"user","parts":parts})],
            Self::OpenAiResponses => parts,
        }
    }
}

impl Wire {
    /// The vendor's own stop reason when the reply ended at its output-token limit.
    fn cut_at_limit(self, reply: &Value) -> Option<&'static str> {
        let (pointer, reason) = match self {
            Self::OpenAiResponses => {
                return responses::cut_at_limit(reply).then_some("max_output_tokens");
            }
            Self::OpenAiChat => ("/choices/0/finish_reason", "length"),
            Self::AnthropicMessages { .. } => ("/stop_reason", "max_tokens"),
            Self::GeminiGenerateContent => ("/candidates/0/finishReason", "MAX_TOKENS"),
        };
        (reply.pointer(pointer) == Some(&json!(reason))).then_some(reason)
    }

    /// Whether the reply carries tool calls, in the wire's own shape.
    fn has_calls(self, reply: &Value) -> bool {
        match self {
            Self::OpenAiChat => reply
                .pointer("/choices/0/message/tool_calls")
                .and_then(Value::as_array)
                .is_some_and(|calls| !calls.is_empty()),
            Self::OpenAiResponses => responses::has_calls(reply),
            Self::AnthropicMessages { .. } => reply["content"]
                .as_array()
                .is_some_and(|blocks| blocks.iter().any(|b| b["type"] == "tool_use")),
            Self::GeminiGenerateContent => reply
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
                .is_some_and(|parts| parts.iter().any(|part| part.get("functionCall").is_some())),
        }
    }

    /// The line that ends an answer the model stopped at its output-token limit. A reply with
    /// tool calls has none: [`Self::batch`] refuses it instead.
    pub(in crate::agent) fn cut_notice(self, reply: &Value) -> Option<String> {
        let reason = self
            .cut_at_limit(reply)
            .filter(|_| !self.has_calls(reply))?;
        Some(format!(
            "\n\n[Cut off: the model reached its output-token limit ({reason}). Ask it to continue, \
             or raise the profile's max output tokens.]"
        ))
    }
}

/// What a Gemini `finishReason` that ends the turn tells the person; `None` for the rest.
fn gemini_stop(reason: &str) -> Option<String> {
    let why = match reason {
        "SAFETY" => "its safety filters flagged the content",
        "RECITATION" => "the answer would repeat source material too closely",
        "PROHIBITED_CONTENT" => "the content may be prohibited",
        "BLOCKLIST" => "the content contains a term on a configured blocklist",
        "SPII" => "the content may contain sensitive personal information",
        "MALFORMED_FUNCTION_CALL" => {
            return Some(
                "Gemini wrote a tool call it could not parse (MALFORMED_FUNCTION_CALL). Send the \
                 request again, or ask for one step at a time."
                    .to_owned(),
            );
        }
        "MISSING_THOUGHT_SIGNATURE" => {
            return Some(
                "Gemini refused the conversation because a thought signature from an earlier \
                 reply is missing (MISSING_THOUGHT_SIGNATURE). Compact the chat or start a new \
                 one to continue."
                    .to_owned(),
            );
        }
        _ => return None,
    };
    Some(format!(
        "Gemini stopped the answer because {why} ({reason}). Rephrase the request or remove \
         that content."
    ))
}

fn call(id: &Value, name: &Value, args: &Value) -> Result<Value> {
    ensure!(args.is_object(), "Function arguments must be an object");
    Ok(json!({"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}))
}

#[cfg(test)]
#[path = "tool_wire_tests.rs"]
mod tests;
