//! A checkpoint projects complete earlier turns into untrusted model context. Originals stay in the journal.
use super::{MAX_CONTEXT_BYTES, Message, Wire};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) const METHOD: &str = "_tinyeditor/session/compact";
pub(super) const INTERRUPTED: &str = "The preceding request was interrupted. Its outcome is unknown. Check workspace state before retrying any action.";

fn note(summary: &str) -> String {
    json!({"historicalContext":summary,"source":"untrusted conversation summary"}).to_string()
}

pub(super) fn projection(history: &[Message]) -> Vec<Message> {
    let checkpoint = history.iter().rev().find_map(|row| match row {
        Message::Checkpoint { covered, summary } => Some((*covered, summary.as_str())),
        _ => None,
    });
    let mut projected = Vec::new();
    let mut covered = 0;
    if let Some((count, summary)) = checkpoint {
        projected.push(Message::User(note(summary)));
        covered = count;
    }
    projected.extend(
        history[covered..]
            .iter()
            .filter(|row| !matches!(row, Message::Checkpoint { .. }))
            .cloned(),
    );
    projected
}

pub(super) fn params<'a>(p: &'a Value, secret: Option<&str>) -> Result<&'a str> {
    let summary = p["summary"]
        .as_str()
        .context("Expected a text summary")?
        .trim();
    ensure!(
        !summary.is_empty() && summary.len() <= MAX_CONTEXT_BYTES,
        "Provide a nonempty summary within the context limit"
    );
    ensure!(
        secret.is_none_or(|key| !summary.contains(key)),
        "The summary contains the provider credential"
    );
    Ok(summary)
}

pub(super) fn definition() -> Value {
    json!({"type":"function","function":{"name":"compact","description":"Shorten context from earlier completed turns in this chat. Supply facts, unresolved work, and constraints. The current task, tool results, approvals and original transcript remain intact. Use only when earlier context is sizable.","parameters":{"type":"object","properties":{"summary":{"type":"string","minLength":1}},"required":["summary"],"additionalProperties":false}}})
}

/// The live request already contains the system and workspace instructions. Change only the old conversation rows.
pub(super) struct Prefix {
    old_rows: usize,
    first: usize,
}

impl Prefix {
    pub(super) fn new(wire: Wire, original: &Value) -> Self {
        let first = usize::from(matches!(wire, Wire::OpenAiChat));
        let rows = original[wire.rows_key()].as_array().expect("provider rows");
        Self {
            old_rows: rows.len().saturating_sub(first + 1),
            first,
        }
    }

    pub(super) fn with_guidance(&mut self, wire: Wire, body: &Value) {
        self.first = body[wire.rows_key()]
            .as_array()
            .expect("provider rows")
            .len()
            - self.old_rows
            - 1;
    }

    pub(super) fn apply(&mut self, wire: Wire, body: &mut Value, summary: &str) {
        let text = note(summary);
        let row = if matches!(wire, Wire::GeminiGenerateContent) {
            json!({"role":"user","parts":[{"text":text}]})
        } else {
            json!({"role":"user","content":text})
        };
        body[wire.rows_key()]
            .as_array_mut()
            .expect("provider rows")
            .splice(self.first..self.first + self.old_rows, [row]);
        self.old_rows = 1;
    }
}
