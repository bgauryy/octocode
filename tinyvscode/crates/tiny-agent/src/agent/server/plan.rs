//! Keep the published plan in the existing journal while a turn is still running.
use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::{Host, Session, emit_update};
use crate::direct::{history::History, plan};

impl Host {
    pub(super) fn update_plan(&mut self, id: &str, args: &Value) -> Result<Value> {
        let session = self.sessions.get_mut(id).context("Unknown session")?;
        if args["action"] == "get" {
            let projected = plan::latest(&session.history)
                .map(|event| project(event, &self.harness.personal_home, &session.cwd));
            if let Some(event) = &projected {
                emit_update(id, event)?;
            }
            return Ok(json!({"sessionPlan":projected,"source":"session_journal"}));
        }
        let changed = record(session, &self.journal, id, args)?;
        if let Some(update) = &changed {
            emit_update(
                id,
                &project(update, &self.harness.personal_home, &session.cwd),
            )?;
        }
        Ok(json!({"updated":changed.is_some()}))
    }
}

/// Join on read; shared owners, dependencies and outcomes are never copied into plan storage.
pub(super) fn project(event: &Value, home: &std::path::Path, cwd: &str) -> Value {
    let mut event = event.clone();
    let Some(details) = event["_meta"]["tinyeditor/planDetails"].as_array_mut() else {
        return event;
    };
    if !details.iter().any(|detail| detail["taskRef"].is_object()) {
        return event;
    }
    let snapshot = (|| -> Result<Value> {
        let hub = crate::a2a::A2AHub::open(home, std::path::Path::new(cwd))?;
        let peer = crate::a2a::PeerContext {
            id: "plan-projection",
            role: "reader",
            model: None,
            secret: None,
        };
        hub.exec_tasks(&peer, &json!({"action":"status"}))
    })();
    for detail in details {
        let Some(id) = detail["taskRef"]["id"].as_str() else {
            continue;
        };
        let status = match &snapshot {
            Ok(board) => match board["tasks"]
                .as_array()
                .and_then(|tasks| tasks.iter().find(|task| task["id"] == id))
            {
                Some(task) => {
                    let blocked = board["blocked"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|value| value == id));
                    format!(
                        "Shared task {id}: {}{} · owner {}",
                        task["status"].as_str().unwrap_or("unknown"),
                        if blocked { " (blocked)" } else { "" },
                        task["owner"].as_str().unwrap_or("unclaimed")
                    )
                }
                None => format!("Shared task {id}: missing"),
            },
            Err(_) => format!("Shared task {id}: unavailable"),
        };
        detail["sharedStatus"] = json!(status);
    }
    event
}

fn record(
    session: &mut Session,
    journal: &History,
    id: &str,
    args: &Value,
) -> Result<Option<Value>> {
    let update = plan::event(args)?;
    if plan::latest(&session.history) == Some(&update) {
        return Ok(None);
    }
    session.history.push(plan::receipt(update.clone()));
    if let Err(error) = journal.write_turn(id, &session.cwd, &session.history, &session.model) {
        session.history.pop();
        return Err(error.context("Could not save the plan update"));
    }
    Ok(Some(update))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Message;
    use std::path::Path;

    #[test]
    fn one_plan_survives_reload_without_accumulating_duplicate_updates() {
        let scratch =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::tempdir_in(scratch).unwrap();
        let journal = History(root.path().into(), None);
        let id = "direct-plan";
        let mut session = Session {
            model: "fixture".into(),
            cwd: "/fixture".into(),
            history: vec![Message::User("Investigate the two release fixtures".into())],
            pending: None,
            last_request: None,
            external: vec![],
            permissions: std::sync::Arc::default(),
            cache_policy: crate::direct::CachePolicy::Short,
        };
        journal
            .write(id, &session.cwd, &session.history, true, &session.model)
            .unwrap();
        let mut args = json!({"entries":[{"id":"check","content":"Read both fixtures","priority":"high","status":"in_progress","taskRef":{"scope":"repository","id":"shared-check"},"description":"Keep evidence"}]});
        assert!(record(&mut session, &journal, id, &args).unwrap().is_some());
        let count = session.history.len();
        assert!(record(&mut session, &journal, id, &args).unwrap().is_none());
        assert_eq!(session.history.len(), count);
        args["entries"][0]["status"] = json!("completed");
        assert!(record(&mut session, &journal, id, &args).unwrap().is_some());

        let (saved, pending, _) = journal.load(id, &session.cwd).unwrap();
        assert!(pending);
        assert_eq!(
            plan::latest(&saved).unwrap()["_meta"]["tinyeditor/planDetails"][0]["taskRef"]["id"],
            "shared-check"
        );
        assert_eq!(
            journal.list("/fixture").unwrap()["sessions"][0]["_meta"]["tinyeditor/planProgress"],
            "Plan 1/1"
        );
        let recovered = plan::replay(&saved).unwrap();
        assert_eq!(recovered["_meta"]["tinyeditor/planOutcome"], "interrupted");
        assert_eq!(recovered["_meta"]["tinyeditor/planIds"], json!(["check"]));
        assert_eq!(recovered["entries"][0]["status"], "completed");
        for outcome in ["finished", "failed", "stopped"] {
            let mut completed = saved.clone();
            completed.push(plan::receipt(plan::ended(&saved, outcome).unwrap()));
            journal
                .write(
                    id,
                    &session.cwd,
                    &completed,
                    outcome != "finished",
                    &session.model,
                )
                .unwrap();
            let (reopened, ..) = journal.load(id, &session.cwd).unwrap();
            assert_eq!(
                plan::replay(&reopened).unwrap()["_meta"]["tinyeditor/planOutcome"],
                outcome
            );
            assert_eq!(
                reopened.iter().map(Message::context_bytes).sum::<usize>(),
                saved[0].context_bytes()
            );
        }
        let mut another_turn = saved;
        another_turn.push(Message::User("Short unrelated question".into()));
        assert!(plan::ended(&another_turn, "finished").is_none());
    }
}
