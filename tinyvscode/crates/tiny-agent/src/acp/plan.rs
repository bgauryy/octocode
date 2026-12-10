//! Standard ACP execution-plan snapshots, optionally carrying provider step identities.
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::AcpEvent;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanPriority {
    High,
    Medium,
    Low,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRef {
    pub scope: String,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct PlanEntry {
    pub content: String,
    pub priority: PlanPriority,
    pub status: PlanStatus,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_ref: Option<TaskRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_status: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanOutcome {
    #[default]
    Active,
    Finished,
    Stopped,
    Failed,
    Interrupted,
}

pub(super) fn parse(session_id: String, update: &Value) -> Option<AcpEvent> {
    let mut entries: Vec<PlanEntry> = Deserialize::deserialize(update.get("entries")?).ok()?;
    if let Some(ids) = update["_meta"]["tinyeditor/planIds"].as_array()
        && ids.len() == entries.len()
    {
        for (entry, id) in entries.iter_mut().zip(ids) {
            entry.id = id.as_str().map(str::to_owned);
        }
    }
    if let Some(details) = update["_meta"]["tinyeditor/planDetails"].as_array() {
        for (entry, detail) in entries.iter_mut().zip(details) {
            entry.description = detail["description"].as_str().map(str::to_owned);
            entry.task_ref = serde_json::from_value(detail["taskRef"].clone()).ok();
            entry.shared_status = detail["sharedStatus"].as_str().map(str::to_owned);
        }
    }
    let outcome =
        PlanOutcome::deserialize(&update["_meta"]["tinyeditor/planOutcome"]).unwrap_or_default();
    Some(AcpEvent::Plan {
        session_id,
        entries,
        outcome,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restored_plan_carries_stable_ids_and_outcome_and_invalid_snapshot_is_ignored() {
        let mut update = json!({"entries":[{"content":"inspect", "priority":"low","status":"completed"}], "_meta":{"tinyeditor/planIds":["inspect"],"tinyeditor/planOutcome":"stopped"}});
        let Some(AcpEvent::Plan {
            entries, outcome, ..
        }) = parse("s".into(), &update)
        else {
            panic!("plan")
        };
        assert_eq!(entries[0].id.as_deref(), Some("inspect"));
        assert_eq!(outcome, PlanOutcome::Stopped);
        update["entries"][0]["status"] = json!("unknown");
        assert!(parse("s".into(), &update).is_none());
    }
}
