//! A checkpoint projects complete earlier turns into untrusted model context. Originals stay in the journal.
use super::{MAX_CONTEXT_BYTES, Message, Wire};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(in crate::agent) const METHOD: &str = "_tinyeditor/session/compact";
pub(in crate::agent) const INTERRUPTED: &str = "The preceding request was interrupted. Its outcome is unknown. Check workspace state before retrying any action.";

fn note(summary: &str) -> String {
    super::envelope::wrap_untrusted_summary(summary)
}

/// The model's view of `history`: the latest checkpoint's summary, then every turn it left out.
/// Turns kept verbatim that were recorded before that checkpoint (a kept tail, or the earlier
/// rounds of the turn that compacted) lose their thinking blocks: each was produced with the full
/// history before it, which the summary replaced, so the API would refuse to replay it. The strip
/// is a function of the journal alone, so every later request sends the same bytes.
pub(in crate::agent) fn projection(history: &[Message]) -> Vec<Message> {
    let checkpoint = history
        .iter()
        .enumerate()
        .rev()
        .find_map(|(at, row)| match row {
            Message::Checkpoint {
                covered, summary, ..
            } => Some((at, *covered, summary.as_str())),
            _ => None,
        });
    let mut projected = Vec::new();
    let (mut covered, mut recorded) = (0, 0);
    if let Some((at, count, summary)) = checkpoint {
        projected.push(Message::User(note(summary)));
        if let Some(plan) = crate::direct::plan::latest(history) {
            projected.push(Message::User(super::envelope::wrap_untrusted_summary(
                &format!(
                    "Persisted session plan (retrieve current state with plan action=get): {plan}"
                ),
            )));
        }
        (covered, recorded) = (count, at);
    }
    for (at, row) in history.iter().enumerate().skip(covered) {
        match row {
            Message::Checkpoint { .. } => {}
            Message::ToolExchange { rows, display } if at < recorded => {
                let mut rows = rows.clone();
                super::thinking::drop_from(&mut rows, 0);
                projected.push(Message::ToolExchange {
                    rows,
                    display: display.clone(),
                });
            }
            row => projected.push(row.clone()),
        }
    }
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
///
/// Also the turn's ledger of edits to rows it already sent, which decides where replayed thinking
/// is still valid ([`super::thinking`]): live, a reply keeps its thinking unless the body was
/// edited after it was sent; journaled, a row keeps it until the journal stops reproducing the
/// live body (an edit, or rows the model saw that are recorded differently or not at all).
pub(in crate::agent) struct Prefix {
    old_rows: usize,
    first: usize,
    edits: u32,
    journal_diverged: bool,
}

impl Prefix {
    pub(in crate::agent) fn new(wire: Wire, original: &Value) -> Self {
        let first = wire.instruction_rows();
        let rows = original[wire.rows_key()].as_array().expect("provider rows");
        Self {
            old_rows: rows.len().saturating_sub(first + 1),
            first,
            edits: 0,
            journal_diverged: false,
        }
    }

    /// Rows from `from` on, already sent, were edited: the thinking replayed after them goes.
    pub(in crate::agent) fn edited(&mut self, wire: Wire, body: &mut Value, from: usize) {
        super::thinking::drop_after_edit(wire, body, from);
        self.edits += 1;
    }

    /// How many edits the live body has had, to tell whether a reply predates one.
    pub(in crate::agent) const fn edits(&self) -> u32 {
        self.edits
    }

    /// The model saw rows the journal does not reproduce on the next turn.
    pub(in crate::agent) const fn diverge_journal(&mut self) {
        self.journal_diverged = true;
    }

    /// A reply row for the live body; `sent` is [`Self::edits`] when its request went out.
    pub(in crate::agent) fn live_row(&self, wire: Wire, row: Value, sent: u32) -> Value {
        super::thinking::without_if(wire, row, self.edits != sent)
    }

    /// A row for the journal, which later turns replay instead of the live body.
    pub(in crate::agent) fn journal_row(&self, wire: Wire, row: Value) -> Value {
        super::thinking::without_if(wire, row, self.journal_stale())
    }

    /// Whether rows journaled from now on must leave their thinking out.
    pub(in crate::agent) const fn journal_stale(&self) -> bool {
        self.edits > 0 || self.journal_diverged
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
        self.edited(wire, body, self.first);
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
/// the first goal, every request between it and the latest one (a constraint stated mid-conversation
/// must survive compaction even if it was never promoted to a `plan` entry), the latest findings and
/// any unfinished plan steps.
pub(in crate::agent) fn auto_summary(messages: &[Message], secret: Option<&str>) -> String {
    let user_text = |m: &Message| match m {
        Message::User(t) | Message::UserMedia { text: t, .. } if !t.trim().is_empty() => {
            Some(snippet(t, 480))
        }
        _ => None,
    };
    let user_turns: Vec<String> = messages.iter().filter_map(user_text).collect();
    let mut parts = Vec::new();
    if let Some(first) = user_turns.first() {
        parts.push(format!("Initial goal: {first}"));
    }
    if let Some(latest) = user_turns.last()
        && user_turns.len() > 1
    {
        parts.push(format!("Current request: {latest}"));
    }
    if user_turns.len() > 2 {
        let middle = user_turns[1..user_turns.len() - 1].join(" | ");
        parts.push(format!("Other requests in this conversation: {middle}"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_summary_keeps_every_user_turn_not_only_the_first_and_latest() {
        let messages = vec![
            Message::User("Build the login flow".to_owned()),
            Message::Assistant("Working on it".to_owned()),
            Message::User("Constraint: never log the raw password".to_owned()),
            Message::Assistant("Noted".to_owned()),
            Message::User("Also add rate limiting".to_owned()),
        ];
        let summary = auto_summary(&messages, None);
        assert!(
            summary.contains("Build the login flow"),
            "keeps the initial goal: {summary}"
        );
        assert!(
            summary.contains("Also add rate limiting"),
            "keeps the latest request: {summary}"
        );
        assert!(
            summary.contains("never log the raw password"),
            "a mid-conversation constraint must survive automatic compaction: {summary}"
        );
    }

    #[test]
    fn auto_summary_does_not_duplicate_a_single_user_turn() {
        let messages = vec![Message::User("Only one ask".to_owned())];
        let summary = auto_summary(&messages, None);
        assert_eq!(
            summary.matches("Only one ask").count(),
            1,
            "a single turn must not repeat: {summary}"
        );
    }

    #[test]
    fn auto_summary_redacts_the_secret_from_a_middle_turn() {
        let messages = vec![
            Message::User("goal".to_owned()),
            Message::User("token sk-secret-value".to_owned()),
            Message::User("latest ask".to_owned()),
        ];
        let summary = auto_summary(&messages, Some("sk-secret-value"));
        assert!(
            !summary.contains("sk-secret-value"),
            "secret must be redacted from every turn, not only first/latest: {summary}"
        );
    }
}
