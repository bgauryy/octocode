use super::{Context, Result, Value, ensure};
use serde_json::json;

#[derive(Default)]
pub(super) struct Candidates {
    parts: Vec<Value>,
    stop: Option<String>,
    usage: Value,
    /// Why Gemini refused the prompt itself (`promptFeedback.blockReason`): then no
    /// candidate comes at all.
    blocked: Option<String>,
}
impl Candidates {
    pub(super) fn push(&mut self, v: &Value) -> Result<(String, String)> {
        if !v["usageMetadata"].is_null() {
            self.usage = v["usageMetadata"].clone();
        }
        if let Some(reason) = v["promptFeedback"]["blockReason"].as_str() {
            self.blocked = Some(reason.to_owned());
        }
        let Some(c) = v["candidates"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["index"].as_u64().unwrap_or(0) == 0)
        else {
            return Ok((String::new(), String::new()));
        };
        let incoming = c["content"]["parts"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        ensure!(
            self.stop.is_none() || incoming.is_empty(),
            "Content after provider finish"
        );
        let mut text = String::new();
        let mut thought = String::new();
        for part in incoming {
            if let Some(call) = part.get("functionCall") {
                ensure!(
                    call.get("partialArgs").is_none() && call["willContinue"] != true,
                    "Partial Gemini function arguments are unsupported"
                );
            }
            if let Some(s) = part["text"].as_str() {
                if part["thought"] == true {
                    thought.push_str(s);
                } else {
                    text.push_str(s);
                }
            }
            self.parts.push(part.clone());
        }
        if let Some(reason) = c["finishReason"].as_str() {
            self.stop = Some(reason.to_owned());
        }
        Ok((text, thought))
    }
    pub(super) fn finish(self) -> Result<Value> {
        if let (Some(reason), None) = (&self.blocked, &self.stop) {
            anyhow::bail!(blocked_prompt(reason));
        }
        Ok(
            json!({"candidates":[{"content":{"role":"model","parts":self.parts},"finishReason":self.stop.context("Incomplete provider stream")?}],"usageMetadata":self.usage}),
        )
    }
}

/// What a prompt Gemini refused to answer tells the person (`promptFeedback.blockReason`).
pub(in crate::agent) fn blocked_prompt(reason: &str) -> String {
    format!(
        "Gemini blocked this prompt ({reason}) and gave no answer. Rephrase it, or remove the \
         content it objects to."
    )
}
