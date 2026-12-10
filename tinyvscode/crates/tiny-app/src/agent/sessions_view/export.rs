//! The open chat as a file: readable Markdown (tool calls summarized, thinking quoted) or
//! JSON with one record per transcript row. Written where the user picks, off the UI thread.
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use tiny_core::agent::acp::PlanStatus;
use tiny_core::agent::event::Outcome;

use crate::agent::acp::ChatEntry;
use crate::agent::acp::chat_text::Role;
use crate::app::App;

/// The two shapes a chat exports to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::agent) enum Format {
    Markdown,
    Json,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Json => "json",
        }
    }
}

/// An export the worker finished: where it went, or why it did not.
pub(super) type Saving = Arc<OnceLock<Result<PathBuf, String>>>;

fn outcome(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Running => "running",
        Outcome::Unconfirmed => "outcome unknown",
        Outcome::Ok(_) => "done",
        Outcome::Error(_) => "failed",
    }
}

fn quoted(text: &str) -> String {
    text.lines().fold(String::new(), |mut out, line| {
        let _ = writeln!(out, "> {line}");
        out
    })
}

/// The chat as Markdown: a heading per speaker, thinking as a quote, a line per tool call.
pub(in crate::agent) fn markdown(title: &str, entries: &[ChatEntry]) -> String {
    let mut out = format!("# {title}\n");
    for entry in entries {
        let _ = match entry {
            ChatEntry::User(text) => write!(out, "\n## You\n\n{text}\n"),
            ChatEntry::Agent { text, .. } => write!(out, "\n## Agent\n\n{text}\n"),
            ChatEntry::Continuation { role, text, .. } => match role {
                Role::Thought => write!(out, "\n> **Thinking**\n{}", quoted(text)),
                _ => write!(out, "\n{text}\n"),
            },
            ChatEntry::Thought { text, .. } => {
                write!(out, "\n> **Thinking**\n>\n{}", quoted(text))
            }
            ChatEntry::Tool(tool) => {
                write!(out, "\n- **{}** · {}\n", tool.title, outcome(&tool.outcome))
            }
            ChatEntry::Plan { entries, .. } => {
                let _ = write!(out, "\n**Plan**\n\n");
                for step in entries {
                    let mark = if step.status == PlanStatus::Completed {
                        "x"
                    } else {
                        " "
                    };
                    let _ = writeln!(out, "- [{mark}] {}", step.content);
                }
                Ok(())
            }
            ChatEntry::Image(_) => write!(out, "\n_[image]_\n"),
            ChatEntry::Note { text, .. } => write!(out, "\n_{text}_\n"),
        };
    }
    out
}

fn record(entry: &ChatEntry) -> Value {
    match entry {
        ChatEntry::User(text) => json!({"role": "user", "text": text}),
        ChatEntry::Agent { text, .. } => json!({"role": "agent", "text": text}),
        ChatEntry::Thought { text, .. } => json!({"role": "thought", "text": text}),
        ChatEntry::Continuation { role, text, .. } => {
            let role = match role {
                Role::Thought => "thought",
                Role::User => "user",
                Role::Agent => "agent",
            };
            json!({"role": role, "text": text, "continued": true})
        }
        ChatEntry::Tool(tool) => json!({
            "role": "tool",
            "id": tool.id,
            "title": tool.title,
            "outcome": outcome(&tool.outcome),
            "locations": tool.locations.iter().map(|(path, line)| json!({"path": path, "line": line})).collect::<Vec<_>>(),
        }),
        ChatEntry::Plan { entries, .. } => json!({"role": "plan", "entries": entries}),
        ChatEntry::Image(_) => json!({"role": "image"}),
        ChatEntry::Note { text, .. } => json!({"role": "note", "text": text}),
    }
}

/// The chat as JSON: its session, title and one record per transcript row.
pub(in crate::agent) fn json(session: Option<&str>, title: &str, entries: &[ChatEntry]) -> String {
    let rows: Vec<Value> = entries.iter().map(record).collect();
    let document = json!({"sessionId": session, "title": title, "entries": rows});
    serde_json::to_string_pretty(&document).unwrap_or_default()
}

/// A file name for `title`: letters, digits and dashes.
fn file_name(title: &str, format: Format) -> String {
    let stem: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() { "chat" } else { stem };
    format!(
        "{}.{}",
        stem.chars().take(60).collect::<String>(),
        format.extension()
    )
}

impl App {
    /// Asks where to save the open chat of slot `slot` as `format`, and writes it there.
    pub(in crate::agent) fn export_chat(&mut self, slot: usize, format: Format) -> Option<Saving> {
        let s = self.agent.acp.slot_mut(slot)?;
        let id = s.session_id.clone();
        let title = id
            .as_deref()
            .and_then(|id| s.sessions.iter().find(|row| row.id == id))
            .map_or_else(|| "Chat".to_owned(), |row| row.title.clone());
        let text = match format {
            Format::Markdown => markdown(&title, s.entries),
            Format::Json => json(id.as_deref(), &title, s.entries),
        };
        let name = file_name(&title, format);
        let start = self.root.clone();
        let saving: Saving = Arc::new(OnceLock::new());
        let out = Arc::clone(&saving);
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("chat-export".into())
            .spawn(move || {
                let purpose = crate::app::workspace::PathPurpose::SaveAs;
                let Some(path) =
                    crate::shell::dialog_os::run_platform_picker(purpose, &start, Some(&name))
                else {
                    return;
                };
                let written = std::fs::write(&path, text)
                    .map(|()| path)
                    .map_err(|error| format!("Could not save the chat. {error}"));
                let _ = out.set(written);
                ctx.request_repaint();
            });
        spawned.is_ok().then_some(saving)
    }
}

#[cfg(test)]
mod tests {
    use super::{Format, file_name, json, markdown};
    use crate::agent::acp::ChatEntry;

    fn entries() -> Vec<ChatEntry> {
        vec![
            ChatEntry::User("Fix the test".into()),
            ChatEntry::Thought {
                rev: 0,
                text: "Look at the failure\nthen the code".into(),
                view: crate::markdown::view::MdView::default(),
            },
            ChatEntry::Tool(tiny_core::agent::acp::ToolUpdate {
                metadata: tiny_core::agent::acp::ToolMetadata::default(),
                id: "t1".into(),
                title: "Run tests".into(),
                outcome: tiny_core::agent::event::Outcome::Ok("1 passed".into()),
                locations: Vec::new(),
                has_diff: false,
                request: None,
                output: None,
                diffs: Vec::new(),
                workers: None,
            }),
            ChatEntry::note(crate::agent::acp::NoteKind::Usage, "Tokens · 10 in"),
        ]
    }

    #[test]
    fn markdown_reads_as_a_conversation_with_thinking_quoted_and_tools_summarized() {
        let text = markdown("Flaky test", &entries());
        assert!(text.starts_with("# Flaky test\n\n## You\n\nFix the test\n"));
        assert!(text.contains("> **Thinking**\n>\n> Look at the failure\n> then the code\n"));
        assert!(text.contains("- **Run tests** · done\n"));
        assert!(text.contains("_Tokens · 10 in_"));
    }

    #[test]
    fn json_keeps_one_record_per_row_and_the_session() {
        let value: serde_json::Value =
            serde_json::from_str(&json(Some("s1"), "Flaky test", &entries())).unwrap();
        assert_eq!(value["sessionId"], "s1");
        let rows = value["entries"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[2]["role"], "tool");
        assert_eq!(rows[2]["outcome"], "done");
        assert_eq!(
            file_name("Fix: the/test?", Format::Json),
            "Fix--the-test.json"
        );
        assert_eq!(file_name("???", Format::Markdown), "chat.md");
    }
}
