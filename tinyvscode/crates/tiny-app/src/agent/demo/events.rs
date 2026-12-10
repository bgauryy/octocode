//! The events of the scripted conversation, as an agent sends them.
use tiny_core::agent::acp::{
    AcpEvent, PermissionOption, PlanEntry, PlanOutcome, PlanPriority, PlanStatus, PromptKind,
    ToolUpdate,
};
use tiny_core::agent::event::Outcome;

const SESSION: &str = "demo";

/// A long tool result (a 300-line file), so the pictures show a result cut to its preview.
pub(super) fn long_output() -> String {
    (0..300).fold(String::new(), |mut text, n| {
        use std::fmt::Write as _;
        let _ = writeln!(
            text,
            "pub fn f_{n}(x: u32) -> u32 {{ x.wrapping_mul({n}) }} // step {n}"
        );
        text
    })
}

pub(super) fn session() -> String {
    SESSION.to_owned()
}

pub(super) fn user(text: &str) -> AcpEvent {
    AcpEvent::UserChunk {
        session_id: session(),
        text: text.to_owned(),
    }
}

pub(super) fn thought(text: &str) -> AcpEvent {
    AcpEvent::ThoughtChunk {
        session_id: session(),
        text: text.to_owned(),
    }
}

pub(super) fn reply(text: &str) -> AcpEvent {
    AcpEvent::AgentChunk {
        session_id: session(),
        text: text.to_owned(),
    }
}

pub(super) fn plan(steps: &[(&str, PlanStatus)]) -> AcpEvent {
    AcpEvent::Plan {
        session_id: session(),
        entries: steps
            .iter()
            .enumerate()
            .map(|(at, (content, status))| PlanEntry {
                description: None,
                task_ref: None,
                shared_status: None,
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
pub(super) fn tool(
    id: &str,
    title: &str,
    outcome: Outcome,
    receipts: (Option<&str>, Option<&str>),
    place: Option<(&str, u32, bool)>,
) -> AcpEvent {
    AcpEvent::ToolCall {
        session_id: session(),
        update: ToolUpdate {
            metadata: tiny_core::agent::acp::ToolMetadata {
                name: Some(if title.starts_with("Run shell") {
                    "bash".into()
                } else {
                    id.into()
                }),
                kind: Some(if title.starts_with("Run shell") {
                    "execute".into()
                } else {
                    "read".into()
                }),
                status: None,
            },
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
            diffs: Vec::new(),
            workers: None,
        },
    }
}

pub(super) fn ask(request_id: u64, kind: PromptKind, title: &str, options: &[&str]) -> AcpEvent {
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

/// An edit that changed two lines and added one: the inline diff in its card.
pub(super) fn edit_with_diff() -> AcpEvent {
    let old = "pub fn status(changes: &[Change]) -> String {\n    table(changes)\n}\n";
    let new = "pub fn status(changes: &[Change], json: bool) -> String {\n    if json {\n        return status_json(changes);\n    }\n    table(changes)\n}\n";
    let mut event = tool(
        "edit",
        "Edit file · Add the serializer and the flag",
        Outcome::Ok(String::new()),
        (None, None),
        Some(("src/lib.rs", 3, true)),
    );
    if let AcpEvent::ToolCall { update, .. } = &mut event {
        update.diffs = vec![tiny_core::agent::acp::ToolDiff {
            path: "src/lib.rs".into(),
            old_text: Some(old.into()),
            new_text: new.into(),
        }];
    }
    event
}

/// A swarm of three subagents: at work (one done, one running, one waiting), or `settled`
/// with mixed results (one done, one failed, one stopped).
pub(super) fn swarm(settled: bool) -> AcpEvent {
    use tiny_core::agent::acp::{SwarmWorker, WorkerBrief, WorkerStep};
    let step = |tool: &str, summary: &str, status: &str, ms: u64| WorkerStep {
        tool: tool.into(),
        summary: summary.into(),
        status: status.into(),
        elapsed_ms: ms,
    };
    let worker = |(id, role, mode): (&str, &str, &str),
                  status: &str,
                  (ms, rounds, tokens): (u64, u64, u64),
                  action: &str| SwarmWorker {
        id: id.into(),
        role: role.into(),
        mode: mode.into(),
        status: status.into(),
        model: Some("haiku".into()),
        elapsed_ms: ms,
        rounds,
        tool_calls: rounds * 2,
        last_action: Some(action.into()),
        input_tokens: (tokens > 0).then_some(tokens),
        output_tokens: (tokens > 0).then_some(tokens / 8),
        trail: vec![
            step("search", "## Commands in README.md", "completed", 420),
            step("read", "README.md lines 1-120", "completed", 180),
        ],
        brief: Some(WorkerBrief {
            plan: "Read the README and follow every link".into(),
            goals: "Report each broken link with its line".into(),
            kpis: vec!["every link checked".into()],
            references: vec!["README.md".into()],
        }),
        ..SwarmWorker::default()
    };
    let (second, third) = if settled {
        ("failed", "stopped")
    } else {
        ("running", "queued")
    };
    let workers = vec![
        worker(
            ("a", "Link checker", "research"),
            "completed",
            (18_400, 4, 6_200),
            "Checked 14 links",
        ),
        worker(
            ("b", "Docs reader", "context"),
            second,
            (42_100, 7, 9_800),
            "Reading docs/FEATURES.md",
        ),
        worker(
            ("c", "Fixer", "worktree"),
            third,
            (0, 0, 0),
            "Waiting for findings",
        ),
    ];
    let outcome = if settled {
        Outcome::Ok("3 workers".into())
    } else {
        Outcome::Running
    };
    let mut event = tool(
        "swarm",
        "Run subagents · Check every link in the README",
        outcome,
        (Some("3 workers"), None),
        None,
    );
    if let AcpEvent::ToolCall { update, .. } = &mut event {
        update.workers = Some(workers.into());
    }
    event
}

/// The running turn's totals, as the agent reports them while it works.
pub(super) fn live_usage() -> AcpEvent {
    AcpEvent::TurnUsage {
        session_id: session(),
        usage: tiny_core::agent::acp::LiveUsage {
            elapsed_ms: 42_100,
            model_requests: 5,
            input_tokens: Some(16_000),
            output_tokens: Some(2_100),
            cache_read_tokens: Some(12_400),
            active_subagents: 2,
            // The gauge is the last request's prompt, not the turn's 16k sum.
            context_used: Some(9_800),
            context_size: Some(200_000),
            ..tiny_core::agent::acp::LiveUsage::default()
        },
    }
}
