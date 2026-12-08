//! Complete a single turn while holding its journal lock.
use super::{Host, Message, RpcError, Session, chunk, emit, rpc};
use crate::direct::history::History;
use anyhow::{Context, Result};
use serde_json::{Value, json};

impl Session {
    fn save_turn(
        &mut self,
        journal: &History,
        key: &str,
        exchange: Vec<Value>,
        display: Vec<Value>,
        text: String,
    ) -> Result<&Message> {
        let previous = self.history.len();
        if !exchange.is_empty() || !display.is_empty() {
            self.history.push(Message::ToolExchange {
                rows: exchange,
                display: display.into(),
            });
        }
        self.history.push(Message::Assistant(text));
        if let Err(error) = journal.write(key, &self.cwd, &self.history, false, &self.model) {
            self.history.truncate(previous);
            return Err(error.context(
                "Could not save the completed turn. Check the workspace before retrying.",
            ));
        }
        Ok(self.history.last().expect("just appended assistant reply"))
    }
}

impl Host {
    pub(super) fn finish(&mut self, key: &str, result: Result<(String, Vec<Value>)>) -> Result<()> {
        self.tool_requests.retain(|_, request| request.sid != key);
        let session = self
            .sessions
            .get_mut(key)
            .context("Unknown completed session")?;
        let pending = session.pending.take().context("Missing completed turn")?;
        if pending.cancelled {
            return emit(&rpc::response(
                pending.id,
                json!({"stopReason":"cancelled"}),
            ));
        }
        match result.and_then(|(text, exchange)| {
            session.save_turn(&self.journal, key, exchange, pending.display, text)
        }) {
            Ok(message) => {
                chunk(key, message)?;
                let mut result = json!({"stopReason":"end_turn"});
                pending
                    .turn
                    .0
                    .lock()
                    .expect("turn state mutex")
                    .cache
                    .attach(&mut result);
                emit(&rpc::response(pending.id, result))
            }
            Err(error) => emit(&rpc::error_response(
                pending.id,
                &RpcError::new(rpc::INTERNAL_ERROR, error.to_string()),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_commit_preserves_history_and_other_chats_can_finish() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let journal = History(dir.path().to_owned());
        // A directory at the target forces atomic replacement to fail even for root.
        std::fs::create_dir(dir.path().join("direct-failed.json")).unwrap();
        let mut session = Session {
            model: "test".into(),
            cwd: "workspace".into(),
            history: vec![Message::User("earlier".into())],
            pending: None,
            external: vec![],
        };
        assert!(
            session
                .save_turn(
                    &journal,
                    "direct-failed",
                    vec![json!({"tool":"read"})],
                    vec![],
                    "answer".into()
                )
                .is_err()
        );
        assert_eq!(session.history.len(), 1);
        session
            .save_turn(&journal, "direct-other", vec![], vec![], "done".into())
            .unwrap();
        let (rows, pending, _) = journal.load("direct-other", &session.cwd).unwrap();
        assert!(!pending);
        assert_eq!(rows.len(), 2);
    }
}
