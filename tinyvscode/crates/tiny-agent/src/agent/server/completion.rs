//! Complete a single turn while holding its journal lock.
use super::{Host, Message, RpcError, Session, chunk, emit, rpc};
use crate::direct::history::History;
use anyhow::{Context, Result};
use serde_json::{Value, json};

impl Session {
    pub(super) fn record_round(
        &mut self,
        journal: &History,
        key: &str,
        rows: Vec<Value>,
        complete: bool,
    ) -> Result<()> {
        let pending = self.pending.as_mut().context("Missing tool turn")?;
        let index = pending.partial_round.unwrap_or(self.history.len());
        let mut display = match self.history.get(index) {
            Some(Message::ToolExchange { display, .. }) => display.to_vec(),
            _ => Vec::new(),
        };
        display.extend_from_slice(&pending.display);
        let round = Message::ToolExchange {
            rows,
            display: display.into(),
        };
        let previous = if let Some(entry) = self.history.get_mut(index) {
            Some(std::mem::replace(entry, round))
        } else {
            self.history.push(round);
            None
        };
        if let Err(error) = journal.write_turn(key, &self.cwd, &self.history, &self.model) {
            if let Some(old) = previous {
                self.history[index] = old;
            } else {
                self.history.pop();
            }
            return Err(
                error.context("Could not save tool results. Check the workspace before retrying.")
            );
        }
        pending.display.clear();
        pending.partial_round = (!complete).then_some(index);
        Ok(())
    }

    fn save_turn(
        &mut self,
        journal: &History,
        key: &str,
        exchange: Vec<Value>,
        display: Vec<Value>,
        text: String,
        usage: Option<&crate::usage::TurnUsage>,
    ) -> Result<Option<&Message>> {
        let previous = self.history.len();
        if !exchange.is_empty() || !display.is_empty() {
            self.history.push(Message::ToolExchange {
                rows: exchange,
                display: display.into(),
            });
        }
        // A model may end silently after its last tool result: keep no empty reply row, which
        // providers reject when the next turn replays it.
        let assistant = (!text.is_empty()).then(|| {
            self.history.push(Message::Assistant(text));
            self.history.len() - 1
        });
        if let Some(usage) = usage {
            self.history.push(receipt(usage));
        }
        if let Err(error) = journal.write(key, &self.cwd, &self.history, false, &self.model) {
            self.history.truncate(previous);
            return Err(error.context(
                "Could not save the completed turn. Check the workspace before retrying.",
            ));
        }
        Ok(assistant.map(|index| &self.history[index]))
    }

    /// Closes a failed turn in the journal (no longer pending) with a visible reply naming the
    /// failure, so a reloaded chat shows what happened and the next turn knows it.
    fn save_failure(&mut self, journal: &History, key: &str, error: &str) -> Result<()> {
        let previous = self.history.len();
        self.history.push(Message::Assistant(failure_note(error)));
        journal
            .write(key, &self.cwd, &self.history, false, &self.model)
            .inspect_err(|_| self.history.truncate(previous))
    }
}

fn failure_note(error: &str) -> String {
    format!(
        "The turn failed: {error}\n\nActions before the failure may have completed. Check the workspace before retrying."
    )
}

fn receipt(usage: &crate::usage::TurnUsage) -> Message {
    let mut event = json!({"sessionUpdate":crate::usage::HISTORY_UPDATE});
    usage.attach(&mut event);
    Message::ToolExchange {
        rows: vec![],
        display: vec![event].into(),
    }
}

impl Host {
    pub(super) fn round_writer(&self, sid: &str) -> crate::direct::RoundWriter {
        let events = self.events.clone();
        let sid = sid.to_owned();
        std::sync::Arc::new(move |rows, complete| {
            let (reply, committed) = std::sync::mpsc::sync_channel(1);
            events
                .send(super::Event::Round(sid.clone(), rows, complete, reply))
                .map_err(|_| anyhow::anyhow!("Chat closed before saving tool results"))?;
            committed
                .recv()
                .context("Chat closed before saving tool results")?
        })
    }

    pub(super) fn delta(&mut self, sid: &str, text: String) -> Result<()> {
        if let Some(p) = self.sessions.get_mut(sid).and_then(|s| s.pending.as_mut())
            && !p.cancelled
        {
            p.streamed = true;
            chunk(sid, &Message::Assistant(text))?;
        }
        Ok(())
    }

    pub(super) fn thought(&mut self, sid: &str, text: &str) -> Result<()> {
        if let Some(p) = self.sessions.get_mut(sid).and_then(|s| s.pending.as_mut())
            && !p.cancelled
            && !text.is_empty()
        {
            let ev = json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":text}});
            super::emit_update(sid, &ev)?;
            if let Some(last) = p.display.last_mut()
                && last["sessionUpdate"] == "agent_thought_chunk"
                && let Some(prev) = last["content"]["text"].as_str()
            {
                last["content"]["text"] = Value::String(format!("{prev}{text}"));
            } else {
                p.display.push(ev);
            }
        }
        Ok(())
    }

    pub(super) fn tool_update(&mut self, sid: &str, mut update: Value) -> Result<()> {
        if let Some(session) = self.sessions.get_mut(sid)
            && let Some(pending) = session.pending.as_mut()
            && !pending.cancelled
        {
            crate::direct::external::receipts::persist(
                &self.journal,
                sid,
                &session.cwd,
                &session.model,
                &mut session.history,
                &mut update,
            );
            let already_shown = update["sessionUpdate"] == "agent_message_chunk"
                && std::mem::take(&mut pending.streamed);
            if !already_shown {
                emit(
                    &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":update}}),
                )?;
            }
            if super::public_update(&update) && update["status"] != "in_progress" {
                pending.display.push(update);
            }
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, key: &str, result: Result<(String, Vec<Value>)>) -> Result<()> {
        self.tool_requests.retain(|_, request| request.sid != key);
        let session = self
            .sessions
            .get_mut(key)
            .context("Unknown completed session")?;
        let mut pending = session.pending.take().context("Missing completed turn")?;
        let mut usage = pending
            .turn
            .0
            .lock()
            .expect("turn state mutex")
            .cache
            .clone();
        usage.partial_turn = pending.cancelled || result.is_err();
        let usage = (usage.responses.is_some()).then_some(usage);
        let outcome = if pending.cancelled {
            "stopped"
        } else if result.is_err() {
            "failed"
        } else {
            "finished"
        };
        let plan = crate::direct::plan::ended(&session.history, outcome);
        let (text, exchange) = match result {
            Ok(done) if !pending.cancelled => done,
            unfinished => {
                let error = unfinished.err().map(|error| format!("{error:#}"));
                return session.end_unfinished(&self.journal, key, pending, error, plan, usage);
            }
        };
        pending.display.extend(plan);
        match session.save_turn(
            &self.journal,
            key,
            exchange,
            pending.display,
            text,
            usage.as_ref(),
        ) {
            Ok(message) => {
                if let Some(message) = message.filter(|_| !pending.streamed) {
                    chunk(key, message)?;
                }
                let mut result = json!({"stopReason":"end_turn"});
                if let Some(usage) = usage {
                    usage.attach(&mut result);
                }
                emit(&rpc::response(pending.id, result))
            }
            Err(error) => {
                if let Some(usage) = usage {
                    chunk(key, &receipt(&usage))?;
                }
                emit(&rpc::error_response(
                    pending.id,
                    &RpcError::new(rpc::INTERNAL_ERROR, format!("{error:#}")),
                ))
            }
        }
    }
}

impl Session {
    /// Ends a stopped (`error` is `None`) or failed turn. Its partial display, plan outcome and
    /// usage are journaled; a failure also closes the turn with a visible reply naming the error,
    /// so the chat never stays silently pending. The client still gets the error response.
    fn end_unfinished(
        &mut self,
        journal: &History,
        key: &str,
        mut pending: super::Pending,
        error: Option<String>,
        plan: Option<Value>,
        usage: Option<crate::usage::TurnUsage>,
    ) -> Result<()> {
        if (usage.is_some() || plan.is_some() || !pending.display.is_empty())
            && self
                .settle_partial(journal, key, &mut pending, plan, usage.as_ref())
                .is_err()
        {
            if let Some(usage) = &usage {
                chunk(key, &receipt(usage))?;
            }
            return emit(&rpc::error_response(
                pending.id,
                &RpcError::new(
                    rpc::INTERNAL_ERROR,
                    "The turn stopped and its final chat state could not be saved. Check the workspace before retrying.",
                ),
            ));
        }
        let Some(error) = error else {
            let mut result = json!({"stopReason":"cancelled"});
            if let Some(usage) = &usage {
                usage.attach(&mut result);
            }
            return emit(&rpc::response(pending.id, result));
        };
        if let Some(usage) = &usage {
            chunk(key, &receipt(usage))?;
        }
        // Best effort: an unwritable journal keeps the turn pending, reported as interrupted.
        let _ = self.save_failure(journal, key, &error);
        emit(&rpc::error_response(
            pending.id,
            &RpcError::new(rpc::INTERNAL_ERROR, error),
        ))
    }

    fn settle_partial(
        &mut self,
        journal: &History,
        key: &str,
        pending: &mut super::Pending,
        plan: Option<Value>,
        usage: Option<&crate::usage::TurnUsage>,
    ) -> Result<()> {
        let previous = self.history.len();
        if !pending.display.is_empty() {
            self.history.push(Message::ToolExchange {
                rows: vec![],
                display: std::mem::take(&mut pending.display).into(),
            });
        }
        self.history
            .extend(plan.map(crate::direct::plan::receipt));
        self.history.extend(usage.map(receipt));
        journal
            .write_turn(key, &self.cwd, &self.history, &self.model)
            .inspect_err(|_| self.history.truncate(previous))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_round_survives_restart_and_finishes_in_place_after_other_events() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let temp = tempfile::tempdir_in(scratch).unwrap();
        let journal = History(temp.path().into());
        let key = "direct-partial";
        let mut session = Session {
            model: "model".into(),
            cwd: "workspace".into(),
            external: vec![],
            permissions: std::sync::Arc::default(),
            cache_policy: crate::direct::CachePolicy::Short,
            history: vec![Message::User("Apply changes".into())],
            pending: Some(super::super::Pending {
                id: json!(1),
                turn: crate::direct::Turn(std::sync::Arc::default()),
                cancelled: false,
                streamed: false,
                _write_lock: journal.lock(key).unwrap(),
                display: vec![json!({"id":"first"})],
                partial_round: None,
                queued_compact: Vec::new(),
            }),
        };
        journal
            .write(key, &session.cwd, &session.history, true, &session.model)
            .unwrap();
        session
            .record_round(&journal, key, vec![json!("first"), json!("unknown")], false)
            .unwrap();
        let (recovered, pending, _) = journal.load(key, "workspace").unwrap();
        assert!(pending);
        assert!(
            matches!(&recovered[1], Message::ToolExchange {rows,display} if rows[1]=="unknown" && display.len()==1)
        );
        session.history.push(Message::ToolExchange {
            rows: vec![],
            display: vec![json!({"meta":"plan"})].into(),
        });
        session
            .pending
            .as_mut()
            .unwrap()
            .display
            .push(json!({"id":"second"}));
        session
            .record_round(&journal, key, vec![json!("first"), json!("second")], true)
            .unwrap();
        let (rows, _, _) = journal.load(key, "workspace").unwrap();
        assert_eq!(rows.len(), 3);
        assert!(
            matches!(&rows[1],Message::ToolExchange {rows,display} if rows[1]=="second" && display.as_ref()==[json!({"id":"first"}),json!({"id":"second"})])
        );
        assert!(session.pending.as_ref().unwrap().partial_round.is_none());
    }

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
            permissions: std::sync::Arc::default(),
            cache_policy: crate::direct::CachePolicy::Short,
        };
        assert!(
            session
                .save_turn(
                    &journal,
                    "direct-failed",
                    vec![json!({"tool":"read"})],
                    vec![],
                    "answer".into(),
                    None
                )
                .is_err()
        );
        assert_eq!(session.history.len(), 1);
        session
            .save_turn(
                &journal,
                "direct-other",
                vec![],
                vec![],
                "done".into(),
                None,
            )
            .unwrap();
        let (rows, pending, _) = journal.load("direct-other", &session.cwd).unwrap();
        assert!(!pending);
        assert_eq!(rows.len(), 2);
    }
}
