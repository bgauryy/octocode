//! A checkpoint projects complete earlier turns into untrusted model context. Originals stay in the journal.
use super::{MAX_CONTEXT_BYTES, Message, Wire};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(in crate::agent) const METHOD: &str = "_tinyeditor/session/compact";
pub(in crate::agent) const INTERRUPTED: &str = "The preceding request was interrupted. Its outcome is unknown. Check workspace state before retrying any action.";

fn note(summary: &str) -> String {
    super::envelope::wrap_untrusted_summary(summary)
}

pub(in crate::agent) fn projection(history: &[Message]) -> Vec<Message> {
    let checkpoint = history.iter().rev().find_map(|row| match row {
        Message::Checkpoint {
            covered, summary, ..
        } => Some((*covered, summary.as_str())),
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

pub(in crate::agent) fn params<'a>(p: &'a Value, secret: Option<&str>) -> Result<&'a str> {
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

pub(in crate::agent) fn definition() -> Value {
    json!({"type":"function","function":{"name":"compact","description":"Checkpoint earlier turns into `summary` (goal, constraints, path:line facts, decisions, open work; re-read before editing).","parameters":{"type":"object","properties":{"summary":{"type":"string","minLength":1}},"required":["summary"],"additionalProperties":false}}})
}

/// The live request already contains the system and workspace instructions. Change only the old conversation rows.
pub(in crate::agent) struct Prefix {
    old_rows: usize,
    first: usize,
}

impl Prefix {
    pub(in crate::agent) fn new(wire: Wire, original: &Value) -> Self {
        let first = usize::from(matches!(wire, Wire::OpenAiChat));
        let rows = original[wire.rows_key()].as_array().expect("provider rows");
        Self {
            old_rows: rows.len().saturating_sub(first + 1),
            first,
        }
    }

    pub(in crate::agent) fn with_guidance(&mut self, wire: Wire, body: &Value) {
        self.first = body[wire.rows_key()]
            .as_array()
            .expect("provider rows")
            .len()
            - self.old_rows
            - 1;
    }

    pub(in crate::agent) fn apply(&mut self, wire: Wire, body: &mut Value, summary: &str) {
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

/// `session/update` kind the client renders as a locked "Compacting…" state while a turn
/// checkpoints its context and then continues (`status`: `in_progress` → `completed`/`failed`).
pub(in crate::agent) const STATUS_UPDATE: &str = crate::acp::COMPACTION_UPDATE;

/// Why the agent compacted without being asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::agent) enum Reason {
    /// Occupancy crossed the automatic threshold between rounds.
    Threshold,
    /// The next request or tool result would not fit, or the provider rejected the context size.
    Overflow,
    /// A new prompt would not fit beside the earlier conversation.
    Prompt,
}

impl Reason {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Threshold => "threshold",
            Self::Overflow => "overflow",
            Self::Prompt => "prompt",
        }
    }
}

/// The ephemeral compaction status update (never journaled; the checkpoint itself is).
pub(in crate::agent) fn status(
    reason: Reason,
    outcome: &str,
    bytes: Option<(usize, usize)>,
) -> Value {
    let mut update =
        json!({"sessionUpdate": STATUS_UPDATE, "status": outcome, "reason": reason.as_str()});
    if let Some((before, after)) = bytes {
        update["beforeBytes"] = json!(before);
        update["afterBytes"] = json!(after);
    }
    update
}

/// Deterministic checkpoint summary used when the harness compacts without a model-written one:
/// the first goal, the current request, the latest findings and any unfinished plan steps.
pub(in crate::agent) fn auto_summary(messages: &[Message], secret: Option<&str>) -> String {
    let user_text = |m: &Message| match m {
        Message::User(t) | Message::UserMedia { text: t, .. } if !t.trim().is_empty() => {
            Some(snippet(t, 480))
        }
        _ => None,
    };
    let mut parts = Vec::new();
    if let Some(first) = messages.iter().find_map(user_text) {
        parts.push(format!("Initial goal: {first}"));
    }
    if let Some(latest) = messages.iter().rev().find_map(user_text)
        && parts.first().is_none_or(|p| !p.ends_with(&latest))
    {
        parts.push(format!("Current request: {latest}"));
    }
    let notes: Vec<String> = messages
        .iter()
        .rev()
        .filter_map(|m| match m {
            Message::Assistant(t) if !t.trim().is_empty() => Some(snippet(t, 360)),
            _ => None,
        })
        .take(2)
        .collect();
    if !notes.is_empty() {
        parts.push(format!("Recent findings: {}", notes.join(" | ")));
    }
    if let Some(plan_note) = crate::direct::plan::unfinished_summary(messages) {
        parts.push(plan_note);
    }
    if parts.is_empty() {
        parts.push("Auto-checkpoint of earlier conversation turns.".to_owned());
    }
    let summary = parts.join("\n");
    secret.map_or_else(|| summary.clone(), |key| summary.replace(key, "[redacted]"))
}

fn snippet(text: &str, max_bytes: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_owned();
    }
    let end = trimmed.floor_char_boundary(max_bytes);
    format!("{}...", &trimmed[..end])
}
