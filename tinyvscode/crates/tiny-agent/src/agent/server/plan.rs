//! Keep the published plan in the existing journal while a turn is still running.
use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::{Host, Session, emit_update};
use crate::direct::{history::History, plan};

impl Host {
    pub(super) fn update_plan(&mut self, id: &str, args: &Value) -> Result<Value> {
        let session = self.sessions.get_mut(id).context("Unknown session")?;
        let changed = record(session, &self.journal, id, args)?;
        if let Some(update) = &changed {
            emit_update(id, update)?;
        }
        Ok(json!({"updated":changed.is_some()}))
    }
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
        let journal = History(root.path().into());
        let id = "direct-plan";
        let mut session = Session {
            model: "fixture".into(),
            cwd: "/fixture".into(),
            history: vec![Message::User("Investigate the two release fixtures".into())],
            pending: None,
            external: vec![],
            permissions: std::sync::Arc::default(),
            cache_policy: crate::direct::CachePolicy::Short,
        };
        journal
            .write(id, &session.cwd, &session.history, true, &session.model)
            .unwrap();
        let mut args = json!({"entries":[{"id":"check","content":"Read both fixtures","priority":"high","status":"in_progress"}]});
        assert!(record(&mut session, &journal, id, &args).unwrap().is_some());
        let count = session.history.len();
        assert!(record(&mut session, &journal, id, &args).unwrap().is_none());
        assert_eq!(session.history.len(), count);
        args["entries"][0]["status"] = json!("completed");
        assert!(record(&mut session, &journal, id, &args).unwrap().is_some());

        let (saved, pending, _) = journal.load(id, &session.cwd).unwrap();
        assert!(pending);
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
