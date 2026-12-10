//! `OpenAI` Responses SSE: one typed event per `data:` line. Text and reasoning-summary deltas
//! reach the person as they arrive and build the item they belong to; `response.output_item.done`
//! then gives each item whole, a reasoning item with its complete `encrypted_content` (the one in
//! `output_item.added` may be incomplete: `openai-python`
//! `types/responses/response_reasoning_item_param.py`). `response.completed` or
//! `response.incomplete` closes the response with its status and usage. Errors (`error`,
//! `response.failed`) go through the shared loop ([`error`]).
use super::{Result, Value, ensure};
use anyhow::Context;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Events {
    /// Output items by `output_index`, built from deltas until `output_item.done` replaces each.
    items: BTreeMap<usize, Value>,
    /// The response `response.completed` or `response.incomplete` closed.
    terminal: Option<Value>,
    /// The reasoning summary part (`output_index`, `summary_index`) the last delta extended.
    summary: Option<(usize, usize)>,
}

/// The error an event reports, in the shape the shared loop reads (`message`, `type`, `code`).
pub(super) fn error(event: &Value) -> Option<&Value> {
    match event["type"].as_str()? {
        "error" => Some(
            event
                .get("error")
                .filter(|e| e.is_object())
                .unwrap_or(event),
        ),
        "response.failed" => Some(&event["response"]["error"]),
        _ => None,
    }
}

fn index(event: &Value, key: &str) -> Result<usize> {
    usize::try_from(
        event[key]
            .as_u64()
            .context("Missing streamed output index")?,
    )
    .context("Invalid streamed output index")
}

fn delta(event: &Value) -> Result<&str> {
    event["delta"]
        .as_str()
        .context("Invalid provider stream field")
}

fn extend(value: &mut Value, delta: &str) {
    match value {
        Value::String(text) => text.push_str(delta),
        other => *other = Value::String(delta.to_owned()),
    }
}

impl Events {
    pub(super) fn push(&mut self, event: &Value) -> Result<(String, String)> {
        ensure!(
            self.terminal.is_none(),
            "Unexpected data after stream terminator"
        );
        let kind = event["type"]
            .as_str()
            .context("Invalid provider stream event")?;
        let (mut text, mut thought) = (String::new(), String::new());
        match kind {
            "response.output_item.added" | "response.output_item.done" => {
                let item = event
                    .get("item")
                    .filter(|item| item.is_object())
                    .context("Missing streamed output item")?;
                self.items
                    .insert(index(event, "output_index")?, item.clone());
            }
            "response.output_text.delta" => {
                delta(event)?.clone_into(&mut text);
                self.extend_part(event, ("content", "content_index"), ("output_text", "text"))?;
            }
            "response.refusal.delta" => {
                self.extend_part(event, ("content", "content_index"), ("refusal", "refusal"))?;
            }
            "response.reasoning_text.delta" => {
                delta(event)?.clone_into(&mut thought);
                let part = ("reasoning_text", "text");
                self.extend_part(event, ("content", "content_index"), part)?;
            }
            "response.reasoning_summary_text.delta" => {
                let at = (
                    index(event, "output_index")?,
                    index(event, "summary_index")?,
                );
                let gap = if self.summary.is_some_and(|last| last != at) {
                    "\n\n"
                } else {
                    ""
                };
                self.summary = Some(at);
                thought = format!("{gap}{}", delta(event)?);
                let part = ("summary_text", "text");
                self.extend_part(event, ("summary", "summary_index"), part)?;
            }
            "response.function_call_arguments.delta" => {
                let delta = delta(event)?;
                extend(&mut self.item(event)?["arguments"], delta);
            }
            "response.function_call_arguments.done" => {
                let arguments = event["arguments"]
                    .as_str()
                    .context("Invalid provider stream field")?;
                self.item(event)?["arguments"] = json!(arguments);
            }
            "response.completed" | "response.incomplete" => {
                let response = event
                    .get("response")
                    .filter(|response| response.is_object())
                    .context("Missing streamed response")?;
                self.terminal = Some(response.clone());
            }
            // `response.created`, `content_part.*`, the `*.done` text events, and new ones.
            _ => {}
        }
        Ok((text, thought))
    }

    fn item(&mut self, event: &Value) -> Result<&mut Value> {
        let at = index(event, "output_index")?;
        Ok(self.items.entry(at).or_insert_with(|| json!({})))
    }

    /// Appends the event's delta to `field` of part `index_key` of the item's `list`; a part
    /// starts when the stream names the next index (never one further).
    fn extend_part(
        &mut self,
        event: &Value,
        (list, index_key): (&str, &str),
        (kind, field): (&str, &str),
    ) -> Result<()> {
        let delta = delta(event)?;
        let at = index(event, index_key)?;
        let item = self.item(event)?;
        if !item[list].is_array() {
            item[list] = json!([]);
        }
        let parts = item[list].as_array_mut().context("Invalid streamed item")?;
        ensure!(at <= parts.len(), "Invalid streamed part index");
        if at == parts.len() {
            parts.push(json!({"type": kind, (field): ""}));
        }
        extend(&mut parts[at][field], delta);
        Ok(())
    }

    /// The closing response, its output the streamed items in order when the stream gave any.
    pub(super) fn finish(self) -> Result<Value> {
        let mut response = self.terminal.context("Incomplete provider stream")?;
        if !self.items.is_empty() {
            response["output"] = Value::Array(self.items.into_values().collect());
        }
        Ok(response)
    }
}
