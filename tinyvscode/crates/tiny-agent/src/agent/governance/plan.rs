//! A turn can update one public ACP checklist without creating a tool card.
use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Message;

pub(in crate::agent) const METHOD: &str = "_tinyeditor/session/plan";
const UPDATE: &str = "plan";
const IDS: &str = "tinyeditor/planIds";
const OUTCOME: &str = "tinyeditor/planOutcome";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Priority {
    High,
    Medium,
    Low,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Pending,
    InProgress,
    Completed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    content: String,
    priority: Priority,
    status: Status,
    #[serde(default)]
    description: Option<String>,
    #[serde(default, rename = "taskRef")]
    task_ref: Option<crate::acp::TaskRef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    entries: Vec<Entry>,
}

pub(in crate::agent) fn event(args: &Value) -> Result<Value> {
    let plan =
        Plan::deserialize(args).context("Provide entries with id, content, priority and status")?;
    let mut ids = Vec::with_capacity(plan.entries.len());
    let mut entries = Vec::with_capacity(plan.entries.len());
    let mut seen = BTreeSet::new();
    let mut details = Vec::new();
    for entry in plan.entries {
        ensure!(
            !entry.id.trim().is_empty(),
            "Plan entry IDs cannot be empty"
        );
        ensure!(
            seen.insert(entry.id.clone()),
            "Plan entry IDs must be unique"
        );
        ensure!(
            !entry.content.trim().is_empty(),
            "Plan entry content cannot be empty"
        );
        if let Some(reference) = &entry.task_ref {
            ensure!(
                reference.scope == "repository" && !reference.id.trim().is_empty(),
                "Task reference requires repository scope and task ID"
            );
        }
        details.push(json!({"description":entry.description,"taskRef":entry.task_ref}));
        ids.push(entry.id);
        entries
            .push(json!({"content":entry.content,"priority":entry.priority,"status":entry.status}));
    }
    Ok(
        json!({"sessionUpdate":UPDATE,"entries":entries,"_meta":{(IDS):ids,"tinyeditor/planDetails":details}}),
    )
}

pub(in crate::agent) fn is_update(event: &Value) -> bool {
    event["sessionUpdate"] == UPDATE
}

pub(in crate::agent) fn latest(history: &[Message]) -> Option<&Value> {
    history.iter().rev().find_map(in_message)
}

fn in_message(message: &Message) -> Option<&Value> {
    let Message::ToolExchange { display, .. } = message else {
        return None;
    };
    display.iter().rev().find(|event| is_update(event))
}

pub(in crate::agent) fn ended(history: &[Message], outcome: &str) -> Option<Value> {
    let mut event = history
        .iter()
        .rev()
        .take_while(|message| !message.is_user())
        .find_map(in_message)?
        .clone();
    event["_meta"][OUTCOME] = json!(outcome);
    Some(event)
}

pub(in crate::agent) fn replay(history: &[Message]) -> Option<Value> {
    let mut event = latest(history)?.clone();
    if event["_meta"].get(OUTCOME).is_none() {
        event["_meta"][OUTCOME] = json!("interrupted");
    }
    Some(event)
}

pub(in crate::agent) fn receipt(event: Value) -> Message {
    Message::ToolExchange {
        rows: vec![],
        display: vec![event].into(),
    }
}

pub(in crate::agent) fn progress(history: &[Message]) -> Option<String> {
    let entries = latest(history)?["entries"].as_array()?;
    if entries.is_empty() {
        return None;
    }
    let done = entries
        .iter()
        .filter(|entry| entry["status"] == "completed")
        .count();
    Some(format!("Plan {done}/{}", entries.len()))
}

/// Formats active (`pending` or `in_progress`) steps from the latest plan so compaction preserves them.
pub(in crate::agent) fn unfinished_summary(history: &[Message]) -> Option<String> {
    let event = latest(history)?;
    let open: Vec<String> = event["entries"]
        .as_array()?
        .iter()
        .filter_map(|e| {
            let status = e["status"].as_str()?;
            (status != "completed")
                .then(|| format!("[{status}] {}", e["content"].as_str().unwrap_or_default()))
        })
        .collect();
    (!open.is_empty()).then(|| format!("Active plan steps: {}", open.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_entries_follow_the_acp_schema_and_allow_parallel_steps() {
        let args = json!({"entries":[
            {"id":"discover sources","content":"Read the release manifest","priority":"high","status":"in_progress"},
            {"id":"validate-fixtures","content":"Check the fixture\nRecord its status","priority":"medium","status":"in_progress"}
        ]});
        let update = event(&args).unwrap();
        assert_eq!(update["sessionUpdate"], "plan");
        assert_eq!(
            update["_meta"][IDS],
            json!(["discover sources", "validate-fixtures"])
        );
        assert_eq!(update["entries"][1]["priority"], "medium");
        assert_eq!(update["entries"][1]["status"], "in_progress");
        assert!(update["entries"][1].get("id").is_none());
        assert_eq!(event(&json!({"entries":[]})).unwrap()["entries"], json!([]));

        let mut bad = args;
        bad["entries"][1]["id"] = json!("discover sources");
        assert!(event(&bad).unwrap_err().to_string().contains("unique"));
        bad["entries"][1]["id"] = json!(" ");
        assert!(event(&bad).unwrap_err().to_string().contains("empty"));
        bad["entries"][1]["id"] = json!("distinct");
        bad["entries"][1]["status"] = json!("unknown");
        assert!(event(&bad).is_err());
    }
}
