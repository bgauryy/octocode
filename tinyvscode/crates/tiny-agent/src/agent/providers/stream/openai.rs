use super::{Result, Value, ensure, index};
use anyhow::Context;
use serde_json::json;

#[derive(Default)]
pub(super) struct Chunks {
    text: String,
    refusal: String,
    calls: Vec<Call>,
    stop: Option<String>,
    usage: Value,
}
#[derive(Default)]
struct Call {
    id: String,
    name: String,
    arguments: String,
}

/// Gateway reasoning deltas: `reasoning_content` (`DeepSeek`, vLLM, `LiteLLM`), `reasoning`
/// (`OpenRouter`, Ollama) and `reasoning_details` text or summary parts (`OpenRouter`).
fn reasoning_text(delta: &Value) -> String {
    if let Some(text) = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    {
        return text.to_owned();
    }
    delta["reasoning_details"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["text"].as_str().or_else(|| part["summary"].as_str()))
        .collect()
}

impl Chunks {
    pub(super) fn push(&mut self, v: &Value) -> Result<(String, String)> {
        let has_usage = !v["usage"].is_null();
        if has_usage {
            self.usage = v["usage"].clone();
        }
        let choices = match v.get("choices") {
            Some(Value::Array(arr)) => arr.as_slice(),
            None | Some(Value::Null) if has_usage => return Ok((String::new(), String::new())),
            _ => anyhow::bail!("Missing streamed choices"),
        };
        let Some(c) = choices
            .iter()
            .find(|c| c["index"].as_u64().unwrap_or(0) == 0)
        else {
            return Ok((String::new(), String::new()));
        };
        let delta = &c["delta"];
        let text = crate::direct::openai_text(delta.get("content"));
        let thought = reasoning_text(delta);
        if let Some(ref_part) = delta["refusal"].as_str() {
            self.refusal.push_str(ref_part);
        }
        let calls = delta["tool_calls"].as_array();
        let has_payload = !text.is_empty()
            || !self.refusal.is_empty()
            || calls.is_some_and(|arr| !arr.is_empty());
        ensure!(
            self.stop.is_none() || !has_payload,
            "Unexpected content after finish"
        );
        self.text.push_str(&text);
        if let Some(calls) = calls {
            for fragment in calls {
                let i = index(fragment)?;
                ensure!(i <= self.calls.len(), "Invalid tool call index");
                if i == self.calls.len() {
                    self.calls.push(Call::default());
                }
                let call = &mut self.calls[i];
                if let Some(id) = fragment["id"].as_str() {
                    call.id.push_str(id);
                }
                if let Some(name) = fragment["function"]["name"].as_str() {
                    call.name.push_str(name);
                }
                if let Some(args) = fragment["function"]["arguments"].as_str() {
                    call.arguments.push_str(args);
                }
            }
        }
        if let Some(reason) = c["finish_reason"].as_str() {
            self.stop = Some(reason.to_owned());
        }
        Ok((text, thought))
    }

    pub(super) fn finish(self) -> Result<Value> {
        let content = if self.text.is_empty() && !self.calls.is_empty() {
            Value::Null
        } else {
            Value::String(self.text)
        };
        let mut message = json!({"role":"assistant","content":content});
        if !self.refusal.is_empty() {
            message["refusal"] = Value::String(self.refusal);
        }
        if !self.calls.is_empty() {
            message["tool_calls"] = Value::Array(
                self.calls
                    .into_iter()
                    .map(|call| {
                        json!({
                            "id":call.id,"type":"function","function":{"name":call.name,"arguments":call.arguments}
                        })
                    })
                    .collect(),
            );
        }
        Ok(
            json!({"choices":[{"message":message,"finish_reason":self.stop.context("Incomplete provider stream")?}],"usage":self.usage}),
        )
    }
}
