//! A scripted conversation for pictures of the chat: every kind of transcript row, the cards
//! that ask for an answer and each state a turn passes through. It arrives as the events an
//! agent sends, so the picture shows what a real session draws. No agent is started. A tool's
//! title says what it does and, after ` · `, the goal the model gave for the call.
//!
//! `chat-demo:<state>[:editor]` (see [`crate::shell::smoke`]): `done` (a finished turn),
//! `thinking`, `tool`, `streaming`, `ask` (a permission and a question), `connecting`,
//! `stopping`, `stopped` (a reply cut short), `auth` (a sign-in is asked for), `error` and
//! `empty`. `:editor` shows the chat as an editor tab instead of in
//! the right panel.

use tiny_core::agent::acp::{
    AcpCapabilities, AcpEvent, ModelOptions, PermissionOption, PlanEntry, PlanOutcome,
    PlanPriority, PlanStatus, PromptKind, ToolUpdate,
};
use tiny_core::agent::event::Outcome;
use tiny_core::agent::usage::{ContextWindow, TurnUsage};

use super::AcpPhase;
use crate::app::App;

const SESSION: &str = "demo";

const REPLY: &str = "## Status as JSON\n\n\
`status --json` now prints one object for each change:\n\n\
- **path**: the file, relative to the repository\n\
- **state**: `added`, `modified` or `removed`\n\n\
```rust\n\
pub fn status_json(changes: &[Change]) -> String {\n    \
serde_json::to_string(changes).unwrap_or_default()\n\
}\n\
```\n\n\
| Flag | Output |\n|---|---|\n| none | a table |\n| `--json` | one object on each line |\n\n\
1. Parse the flag\n2. Serialize *each* change, ~~not~~ the table\n\n\
> The table stays the default.\n\n\
```mermaid\nflowchart LR\n  A[status] --> B{json?}\n  B -->|yes| C[objects]\n  B -->|no| D[table]\n```\n\n\
The serializer is in [src/lib.rs](src/lib.rs). Two tests still fail: they expect the old \
column order.";

/// A small picture, as an agent sends one: a ramp of two colors.
fn picture() -> Option<std::sync::Arc<[u8]>> {
    let (width, height) = (96_u32, 48_u32);
    let shade = |at: u32, of: u32| u8::try_from(at * 255 / of).unwrap_or(u8::MAX);
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [shade(x, width), shade(y, height), 160]))
        .collect();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    Some(bytes.into())
}

fn session() -> String {
    SESSION.to_owned()
}

fn user(text: &str) -> AcpEvent {
    AcpEvent::UserChunk {
        session_id: session(),
        text: text.to_owned(),
    }
}

fn thought(text: &str) -> AcpEvent {
    AcpEvent::ThoughtChunk {
        session_id: session(),
        text: text.to_owned(),
    }
}

fn reply(text: &str) -> AcpEvent {
    AcpEvent::AgentChunk {
        session_id: session(),
        text: text.to_owned(),
    }
}

fn plan(steps: &[(&str, PlanStatus)]) -> AcpEvent {
    AcpEvent::Plan {
        session_id: session(),
        entries: steps
            .iter()
            .enumerate()
            .map(|(at, (content, status))| PlanEntry {
                content: (*content).to_owned(),
                priority: PlanPriority::Medium,
                status: status.clone(),
                id: Some(at.to_string()),
            })
            .collect(),
        outcome: PlanOutcome::Active,
    }
}

/// A tool call: its title and outcome, the public request and output, and the place it names.
fn tool(
    id: &str,
    title: &str,
    outcome: Outcome,
    receipts: (Option<&str>, Option<&str>),
    place: Option<(&str, u32, bool)>,
) -> AcpEvent {
    AcpEvent::ToolCall {
        session_id: session(),
        update: ToolUpdate {
            metadata: Default::default(),
            id: id.to_owned(),
            title: title.to_owned(),
            outcome,
            locations: place
                .iter()
                .map(|(path, line, _)| ((*path).to_owned(), Some(*line)))
                .collect(),
            has_diff: place.is_some_and(|(_, _, diff)| diff),
            request: receipts.0.map(Into::into),
            output: receipts.1.map(Into::into),
        },
    }
}

fn ask(request_id: u64, kind: PromptKind, title: &str, options: &[&str]) -> AcpEvent {
    AcpEvent::PermissionRequest {
        request_id,
        session_id: session(),
        kind,
        title: title.to_owned(),
        options: options
            .iter()
            .map(|name| PermissionOption {
                option_id: (*name).to_owned(),
                name: (*name).to_owned(),
                kind: "allow_once".to_owned(),
            })
            .collect(),
    }
}

/// A whole turn: a prompt, reasoning, a plan, tools that ended each way, and a reply with
/// every kind of Markdown block.
fn finished_turn() -> Vec<AcpEvent> {
    use PlanStatus::Completed;
    vec![
        user("Add a `--json` flag to the status command and cover it with a test."),
        thought(
            "The status command prints a table today. I will find where it formats rows, add \
             a serializer beside it and keep the table as the default.",
        ),
        plan(&[
            ("Read how status formats its rows", Completed),
            ("Add the serializer and the flag", Completed),
            ("Run the status tests", Completed),
        ]),
        tool(
            "read",
            "Read file · Find how status formats its rows",
            Outcome::Ok("240 lines".to_owned()),
            (
                Some("{\"path\": \"src/lib.rs\"}"),
                Some("pub fn f_0(x: u32) -> u32 {\n    let y = x * 2; // step 0\n    y + 0\n}"),
            ),
            Some(("src/lib.rs", 12, false)),
        ),
        tool(
            "edit",
            "Edit file · Add the serializer and the flag",
            Outcome::Ok(String::new()),
            (None, None),
            Some(("src/lib.rs", 3, true)),
        ),
        tool(
            "test",
            "Run shell command · Run the status tests",
            Outcome::Error("2 of 14 tests failed: status::json_has_every_field".to_owned()),
            (Some("cargo test status"), None),
            None,
        ),
        tool(
            "push",
            "Run shell command · Push the branch",
            Outcome::Error("The user denied this tool call".to_owned()),
            (None, None),
            None,
        ),
        reply(REPLY),
        AcpEvent::Image {
            session_id: session(),
            bytes: picture(),
        },
        AcpEvent::TurnFinished {
            session_id: session(),
            stop_reason: "end_turn".to_owned(),
            usage: Some(Box::new(TurnUsage {
                context: Some(ContextWindow {
                    used: 18_420,
                    size: 200_000,
                }),
                ..TurnUsage::default()
            })),
        },
    ]
}

/// The start of a second turn, left in the state named.
fn live_turn(state: &str) -> Vec<AcpEvent> {
    use PlanStatus::{Completed, InProgress, Pending};
    let prompt = user("Now document the flag in the README.");
    let steps = plan(&[
        ("Find the commands table", Completed),
        ("Add a row for --json", InProgress),
        ("Check the links", Pending),
    ]);
    let search = tool(
        "search",
        "Search workspace · Find the commands table in the README",
        Outcome::Running,
        (Some("{\"pattern\": \"## Commands\"}"), None),
        None,
    );
    match state {
        "thinking" => vec![
            prompt,
            thought("The README has a commands table. I am looking for its last row."),
        ],
        "tool" | "stopping" => vec![prompt, steps, search],
        "streaming" | "stopped" => vec![
            prompt,
            reply("The README has a **Commands** table. I am adding a row for `--json` under"),
        ],
        "auth" => vec![
            prompt,
            AcpEvent::AuthenticationRequired("Sign in to the agent to continue.".to_owned()),
        ],
        "ask" => vec![
            prompt,
            steps,
            tool(
                "publish",
                "Run shell command · Check that the package builds",
                Outcome::Running,
                (Some("cargo publish --dry-run"), None),
                None,
            ),
            ask(
                1,
                PromptKind::Permission,
                "Run shell command · cargo publish --dry-run — agent's reason: The release needs a package that builds",
                &["Allow once", "Always allow", "Deny"],
            ),
            ask(
                2,
                PromptKind::Question,
                "Which page should the release notes link to?",
                &["crates.io", "GitHub Releases"],
            ),
        ],
        "error" => vec![
            prompt,
            AcpEvent::Error("The model endpoint answered 529 (overloaded).".to_owned()),
        ],
        _ => Vec::new(),
    }
}

impl App {
    /// Shows the chat with the scripted conversation in `state` (see the module's notes).
    pub(crate) fn chat_demo(&mut self, argument: &str) {
        let (state, place) = argument.split_once(':').unwrap_or((argument, ""));
        if place == "editor" {
            // The conversation gets the room of the terminal: more of it is on show.
            self.place_chat_in_editor();
            self.show_terminal = false;
        } else {
            self.place_chat_in_panel();
        }
        self.agent.acp.capabilities = AcpCapabilities {
            agent_name: "demo".to_owned(),
            ..AcpCapabilities::default()
        };
        if state == "connecting" {
            self.agent.acp.phase = AcpPhase::Starting;
            return;
        }
        self.on_acp_event(AcpEvent::SessionReady {
            session_id: session(),
        });
        self.on_acp_event(AcpEvent::Models {
            session_id: session(),
            options: Some(ModelOptions {
                config_id: "model".to_owned(),
                current: "fable".to_owned(),
                choices: vec![
                    ("fable".to_owned(), "Claude Fable 5.2".to_owned()),
                    ("haiku".to_owned(), "Claude Haiku 5.5".to_owned()),
                ],
            }),
            ack: false,
        });
        if state == "empty" {
            return;
        }
        for event in finished_turn() {
            self.on_acp_event(event);
        }
        let live = live_turn(state);
        if !live.is_empty() {
            // A prompt was sent: the turn runs until the agent ends it.
            self.agent.acp.phase = AcpPhase::Busy;
        }
        for event in live {
            self.on_acp_event(event);
        }
        match state {
            "stopping" => self.agent.acp.phase = AcpPhase::Cancelling,
            "stopped" => self.on_acp_event(AcpEvent::TurnFinished {
                session_id: session(),
                stop_reason: "cancelled".to_owned(),
                usage: None,
            }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::acp::ChatEntry;
    use super::*;

    fn app() -> (tempfile::TempDir, tempfile::TempDir, App) {
        let (home, root) = (
            super::super::tests::tmp_dir(),
            super::super::tests::tmp_dir(),
        );
        let app = App::for_test(home.path().into(), root.path().into(), true);
        (home, root, app)
    }

    /// The demo is the chat's specimen page: a row kind the transcript can draw and the
    /// demo leaves out would go unchecked in every picture.
    #[test]
    fn the_finished_turn_shows_every_kind_of_row() {
        let (_home, _root, mut app) = app();
        app.chat_demo("done");
        let entries = &app.agent.acp.entries;
        let has = |kind: fn(&ChatEntry) -> bool| entries.iter().any(kind);
        assert!(has(|entry| matches!(entry, ChatEntry::User(_))));
        assert!(has(|entry| matches!(entry, ChatEntry::Thought { .. })));
        assert!(has(|entry| matches!(entry, ChatEntry::Plan { .. })));
        assert!(has(|entry| matches!(entry, ChatEntry::Agent { .. })));
        assert!(has(|entry| matches!(entry, ChatEntry::Note { .. })));
        assert!(has(|entry| matches!(entry, ChatEntry::Image(_))));
        let outcomes: Vec<_> = entries
            .iter()
            .filter_map(|entry| match entry {
                ChatEntry::Tool(tool) => Some(std::mem::discriminant(&tool.outcome)),
                _ => None,
            })
            .collect();
        assert!(outcomes.contains(&std::mem::discriminant(&Outcome::Ok(String::new()))));
        assert!(outcomes.contains(&std::mem::discriminant(&Outcome::Error(String::new()))));
        assert_eq!(app.agent.acp.phase, AcpPhase::Idle);
    }

    #[test]
    fn each_live_state_leaves_the_turn_as_named() {
        for (state, phase, pending) in [
            ("thinking", AcpPhase::Busy, 0),
            ("tool", AcpPhase::Busy, 0),
            ("streaming", AcpPhase::Busy, 0),
            ("ask", AcpPhase::Busy, 2),
            ("stopping", AcpPhase::Cancelling, 0),
            ("stopped", AcpPhase::Idle, 0),
            ("connecting", AcpPhase::Starting, 0),
            ("error", AcpPhase::Idle, 0),
            ("empty", AcpPhase::Idle, 0),
        ] {
            let (_home, _root, mut app) = app();
            app.chat_demo(state);
            assert_eq!(app.agent.acp.phase, phase, "{state}");
            assert_eq!(app.agent.acp.pending.len(), pending, "{state}");
            assert!(app.agent.acp.client.is_none(), "{state} started an agent");
        }
    }
}
