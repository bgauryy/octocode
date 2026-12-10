//! Local data for the previews. Turn state uses the same entries and reducer as ACP chat.

use tiny_core::agent::{
    acp::{
        PermissionOption, PlanEntry, PlanOutcome, PlanPriority, PlanStatus, PromptKind, ToolDiff,
        ToolMetadata, ToolStatus, ToolUpdate,
    },
    event::Outcome,
};

mod flow;

use super::super::{
    AcpPhase, AcpSession, ChatEntry,
    acp::{NoteKind, Permission, SlotMut, queue},
};

const PROMPT: &str =
    "Add a JSON flag to the status command and check that the existing output stays the default.";
const THOUGHT: &str = "I’ll trace how the command builds its rows, then add JSON serialization beside the table formatter.";
const REPLY: &str = "Added **`status --json`**. The default output is still a table.\n\n\
    Each JSON object includes its relative path and the file’s state.\n\n\
    ```rust\nfn status(changes: &[Change], json: bool) -> String {\n    if json { return status_json(changes); }\n    table(changes)\n}\n```\n\n\
    All 14 status tests passed.";

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Scene {
    Empty,
    Thinking,
    CompleteTool,
    RunningTool,
    Queued,
    FailedTool,
    Denied,
    Approval,
    Question,
    Streaming,
    Stopped,
    Error,
    Notices,
    Finished,
    History,
    Review,
    Picker,
    Terminal,
}

impl Scene {
    pub(super) const ALL: [Self; 18] = [
        Self::Empty,
        Self::Thinking,
        Self::CompleteTool,
        Self::RunningTool,
        Self::Queued,
        Self::FailedTool,
        Self::Denied,
        Self::Approval,
        Self::Question,
        Self::Streaming,
        Self::Stopped,
        Self::Error,
        Self::Notices,
        Self::Finished,
        Self::History,
        Self::Review,
        Self::Picker,
        Self::Terminal,
    ];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Empty => "Empty",
            Self::Thinking => "Thinking",
            Self::CompleteTool => "Tool completed",
            Self::RunningTool => "Tool running",
            Self::Queued => "Queued",
            Self::FailedTool => "Tool failed",
            Self::Denied => "Tool denied",
            Self::Approval => "Approval",
            Self::Question => "Question",
            Self::Streaming => "Streaming",
            Self::Stopped => "Stopped",
            Self::Error => "Agent error",
            Self::Notices => "System notices",
            Self::Finished => "Finished",
            Self::History => "History",
            Self::Review => "Diff review",
            Self::Picker => "Command picker",
            Self::Terminal => "Terminal",
        }
    }

    pub(super) fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scene| {
            scene.label().to_ascii_lowercase().replace(' ', "-") == value.to_ascii_lowercase()
        })
    }
}

pub(super) struct Specimen {
    pub(super) chat: AcpSession,
    pub(super) focus_draft: bool,
    pub(super) side: super::preview::Side,
    pub(super) selected_session: usize,
    pub(super) history_query: String,
    pub(super) archived: bool,
    pub(super) review_outcome: Option<&'static str>,
    flow: Option<flow::Step>,
}

impl Specimen {
    pub(super) fn new(scene: Scene) -> Self {
        use super::preview::Side;
        let mut chat = AcpSession::default();
        if let Some(mut slot) = chat.slot_mut(0) {
            populate(&mut slot, scene);
        }
        let side = match scene {
            Scene::History => Side::History,
            Scene::Review => Side::Review,
            Scene::Terminal => Side::Terminal,
            _ => Side::None,
        };
        Self {
            chat,
            focus_draft: scene == Scene::Picker,
            side,
            selected_session: 0,
            history_query: String::new(),
            archived: false,
            review_outcome: None,
            flow: flow::Step::from_scene(scene),
        }
    }
}

fn populate(slot: &mut SlotMut<'_>, scene: Scene) {
    use Scene::{
        Approval, CompleteTool, Denied, Empty, Error, FailedTool, Finished, History, Notices,
        Picker, Question, Queued, Review,
    };
    use Scene::{RunningTool, Stopped, Streaming, Terminal, Thinking};
    if scene == Empty {
        return;
    }
    slot.start_user(PROMPT);
    *slot.phase = AcpPhase::Busy;
    match scene {
        Thinking => slot.append_markdown(THOUGHT, true),
        CompleteTool | RunningTool | FailedTool | Terminal | Denied => test_run(slot, scene),
        Queued => {
            test_run(slot, RunningTool);
            let _ = slot.queue.push(queue::Queued::text(
                "Document the JSON output in the README.",
            ));
            let _ = slot
                .queue
                .push(queue::Queued::text("Give me a sample response."));
        }
        Approval => slot.request_permission(permission()),
        Question => slot.request_permission(question()),
        Streaming | Stopped => {
            slot.append_markdown("The `--json` option is wired into the parser. I’m checking whether each status row includes", false);
            if scene == Stopped {
                slot.finish_turn("cancelled", None);
            }
        }
        Error => {
            slot.push_entry(ChatEntry::note(
                NoteKind::Error,
                "The model endpoint is overloaded.\nHTTP 529 · provider unavailable.",
            ));
            *slot.phase = AcpPhase::Idle;
        }
        Notices => {
            slot.push_entry(ChatEntry::note(
                NoteKind::Interrupted,
                "The connection closed while a response was streaming.",
            ));
            slot.push_entry(ChatEntry::note(
                NoteKind::Info,
                "The provider connection has been restored.",
            ));
            *slot.phase = AcpPhase::Idle;
        }
        Finished | History | Review | Picker => {
            finished(slot, scene == Review);
            if scene == Picker {
                "/".clone_into(slot.draft);
            }
        }
        Empty => {}
    }
}

fn test_run(slot: &mut SlotMut<'_>, scene: Scene) {
    let tool = test_tool(scene);
    let running = tool.outcome == Outcome::Running;
    slot.push_entry(ChatEntry::Tool(tool));
    if !running {
        slot.finish_turn("end_turn", None);
    }
}

fn test_tool(scene: Scene) -> ToolUpdate {
    let (outcome, output) = match scene {
        Scene::CompleteTool => (
            Outcome::Ok("14 passed".into()),
            "running 14 tests\n\ntest result: ok. 14 passed; 0 failed",
        ),
        Scene::FailedTool => (
            Outcome::Error("1 failed".into()),
            "test status::json_has_every_field ... FAILED\n\nExpected property `path`\nprocess exited with code 101",
        ),
        Scene::Denied => (
            Outcome::Error("The user denied this tool call".into()),
            "The test command was not started.",
        ),
        _ => (
            Outcome::Running,
            "Compiling tiny-app\n   Running status tests\ntest status::table_remains_default ... ok",
        ),
    };
    let request = if scene == Scene::CompleteTool {
        r#"{"command":"cargo test status","goal":"Verify JSON and table output","reason":"Protect the existing status format"}"#
    } else {
        "cargo test status"
    };
    tool_update(
        "test",
        "Run shell command · Test the JSON and table output",
        outcome,
        Some(request),
        Some(output),
    )
}

fn finished(slot: &mut SlotMut<'_>, diff: bool) {
    slot.append_markdown(THOUGHT, true);
    let steps = [
        "Find the status formatter",
        "Add the JSON option",
        "Run the status tests",
    ];
    slot.update_plan(
        steps
            .iter()
            .map(|content| PlanEntry {
                description: None,
                task_ref: None,
                shared_status: None,
                id: None,
                content: (*content).to_owned(),
                priority: PlanPriority::Medium,
                status: PlanStatus::Completed,
            })
            .collect(),
        PlanOutcome::Finished,
    );
    slot.push_entry(call(
        "read",
        "Read file · Find status formatting",
        Outcome::Ok("82 lines".into()),
        Some("src/status.rs"),
        None,
    ));
    slot.push_entry(call(
        "search",
        "Search workspace · Locate status tests",
        Outcome::Ok("14 matches".into()),
        Some("status::"),
        None,
    ));
    if diff
        && let ChatEntry::Tool(mut tool) = call(
            "edit",
            "Edit file · Add the JSON flag",
            Outcome::Ok("1 file changed".into()),
            None,
            None,
        )
    {
        tool.has_diff = true;
        tool.diffs.push(ToolDiff {
            path: "src/status.rs".into(),
            old_text: Some("fn status(changes: &[Change]) -> String {\n    table(changes)\n}\n".into()),
            new_text: "fn status(changes: &[Change], json: bool) -> String {\n    if json { return status_json(changes); }\n    table(changes)\n}\n".into(),
        });
        slot.push_entry(ChatEntry::Tool(tool));
    }
    slot.append_markdown(REPLY, false);
    slot.finish_turn("end_turn", None);
}

fn permission() -> Permission {
    Permission {
        request_id: 1,
        kind: PromptKind::Permission,
        title:
            "Run shell command · cargo test status — agent's reason: Verify both output formats."
                .into(),
        options: [
            ("once", "Allow once", "allow_once"),
            ("always", "Always allow", "allow_always"),
            ("deny", "Deny", "reject_once"),
        ]
        .into_iter()
        .map(|(id, label, kind)| PermissionOption {
            option_id: id.into(),
            name: label.into(),
            kind: kind.into(),
        })
        .collect(),
        custom_draft: String::new(),
    }
}

fn question() -> Permission {
    Permission {
        request_id: 2,
        kind: PromptKind::Question,
        title: "Where should the JSON output be documented?".into(),
        options: ["README", "CLI reference"]
            .into_iter()
            .map(|name| PermissionOption {
                option_id: name.into(),
                name: name.into(),
                kind: "choice".into(),
            })
            .collect(),
        custom_draft: String::new(),
    }
}

fn call(
    id: &str,
    title: &str,
    outcome: Outcome,
    request: Option<&str>,
    output: Option<&str>,
) -> ChatEntry {
    ChatEntry::Tool(tool_update(id, title, outcome, request, output))
}

fn tool_update(
    id: &str,
    title: &str,
    outcome: Outcome,
    request: Option<&str>,
    output: Option<&str>,
) -> ToolUpdate {
    let status = match &outcome {
        Outcome::Running => ToolStatus::Running,
        Outcome::Ok(_) => ToolStatus::Completed,
        _ => ToolStatus::Failed,
    };
    ToolUpdate {
        id: id.into(),
        title: title.into(),
        metadata: ToolMetadata {
            name: Some(if id == "test" { "bash" } else { id }.into()),
            kind: Some(if id == "test" { "execute" } else { id }.into()),
            status: Some(status),
        },
        outcome,
        request: request.map(Into::into),
        output: output.map(Into::into),
        locations: Vec::new(),
        has_diff: false,
        diffs: Vec::new(),
        workers: None,
    }
}
