//! Commit checkpoints under the session writer lock and keep a failed commit out of memory.
use super::{Host, Message, RpcError, Session, emit, rpc};
use crate::direct::{Wire, compact, context::thinking_cut, history::History};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

impl Host {
    /// From the running turn: journals the thinking blocks it dropped from its request (a change
    /// since the last request, or a refused replay), so later turns replay exactly what it sent.
    pub(super) fn cut_thinking(&mut self, sid: &str, p: &Value) -> Result<Value> {
        let cut: std::collections::BTreeSet<String> = p["blocks"]
            .as_array()
            .context("Expected `blocks`")?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let session = self.sessions.get_mut(sid).context("Unknown session")?;
        ensure!(
            session.pending.as_ref().is_some_and(|turn| !turn.cancelled),
            "Turn cancelled"
        );
        let mut previous = Vec::new();
        for (at, message) in session.history.iter_mut().enumerate() {
            if let Message::ToolExchange { rows, .. } = message {
                let mut kept = rows.clone();
                if thinking_cut::strip_ids(&mut kept, &cut) > 0 {
                    previous.push((at, std::mem::replace(rows, kept)));
                }
            }
        }
        if !previous.is_empty()
            && let Err(error) =
                self.journal
                    .write_turn(sid, &session.cwd, &session.history, &session.model)
        {
            for (at, rows) in previous {
                if let Message::ToolExchange { rows: cut_rows, .. } = &mut session.history[at] {
                    *cut_rows = rows;
                }
            }
            return Err(error.context("Could not save the thinking cut"));
        }
        Ok(json!({"sessionId": sid, "cutRows": previous.len()}))
    }

    pub(super) fn compact(&mut self, sid: &str, p: &Value, active: bool) -> Result<Value> {
        self.binding.check()?;
        let summary = compact::params(p, self.secret.as_deref().map(String::as_str))?;
        let session = self.sessions.get_mut(sid).context("Unknown session")?;
        let _lock = if active {
            ensure!(
                session.pending.as_ref().is_some_and(|turn| !turn.cancelled),
                "Turn cancelled"
            );
            None
        } else {
            ensure!(session.pending.is_none(), "Session has an active turn");
            Some(self.journal.lock(sid)?)
        };
        let pending = self.journal.unchanged(
            sid,
            &session.cwd,
            session.history.len(),
            &session.model,
            &self.harness.default_model,
        )?;
        let res = session.checkpoint(&self.journal, sid, self.wire, summary, pending)?;
        if res["compacted"] == true {
            self.pinned_hot_mcp.remove(sid);
            if active {
                // A turn compacted mid-loop: the client shows the checkpoint as it happens.
                let bytes = res["beforeBytes"]
                    .as_u64()
                    .zip(res["afterBytes"].as_u64())
                    .and_then(|(b, a)| Some((usize::try_from(b).ok()?, usize::try_from(a).ok()?)));
                super::chunk(
                    sid,
                    &Message::Checkpoint {
                        covered: 0,
                        summary: String::new(),
                        bytes,
                    },
                )?;
            }
        }
        Ok(res)
    }

    /// A manual `/compact` while a turn runs is kept and answered when the turn ends, so the
    /// user's request is never refused or lost; an idle session compacts immediately.
    pub(super) fn compact_or_queue(
        &mut self,
        sid: &str,
        id: &Value,
        p: &Value,
    ) -> Result<Option<Value>> {
        if let Some(pending) = self.sessions.get_mut(sid).and_then(|s| s.pending.as_mut()) {
            compact::params(p, self.secret.as_deref().map(String::as_str))?;
            pending.queued_compact.push((id.clone(), p.clone()));
            return Ok(None);
        }
        self.compact(sid, p, false).map(Some)
    }

    /// Finishes a turn, then runs the manual compactions queued during it.
    pub(super) fn end_turn(
        &mut self,
        key: &str,
        result: Result<(String, Vec<Value>)>,
    ) -> Result<()> {
        let queued = self
            .sessions
            .get_mut(key)
            .and_then(|s| s.pending.as_mut())
            .map(|turn| std::mem::take(&mut turn.queued_compact))
            .unwrap_or_default();
        self.finish(key, result)?;
        for (id, params) in queued {
            emit(&match self.compact(key, &params, false) {
                Ok(receipt) => rpc::response(id, receipt),
                Err(error) => rpc::error_response(id, &RpcError::invalid_params(error.to_string())),
            })?;
        }
        Ok(())
    }
}

/// A checkpoint that would shrink the model context, not yet saved.
struct Proposal {
    covered: usize,
    before: usize,
    shrunk: Option<(Message, usize)>,
}

impl Session {
    fn context_bytes(&self, wire: Wire, history: &[Message]) -> usize {
        wire.body(&self.model, &compact::projection(history))[wire.rows_key()]
            .to_string()
            .len()
    }

    /// Covers every turn before the latest user message with `summary` when that is smaller.
    fn propose(&mut self, wire: Wire, summary: &str) -> Proposal {
        let covered = self.history.iter().rposition(Message::is_user).unwrap_or(0);
        let before = self.context_bytes(wire, &self.history);
        if covered == 0 {
            return Proposal {
                covered,
                before,
                shrunk: None,
            };
        }
        let summary = match crate::direct::plan::unfinished_summary(&self.history) {
            Some(plan_note) => {
                format!("{summary}\n{plan_note}")
            }
            _ => summary.to_owned(),
        };
        self.history.push(Message::Checkpoint {
            covered,
            summary,
            bytes: None,
        });
        let candidate = self.context_bytes(wire, &self.history);
        if let Some(Message::Checkpoint { bytes, .. }) = self.history.last_mut() {
            *bytes = Some((before, candidate));
        }
        let row = self.history.pop().expect("pushed checkpoint");
        let shrunk = (candidate < before).then_some((row, candidate));
        Proposal {
            covered,
            before,
            shrunk,
        }
    }

    /// Before a prompt is journaled: when it would not fit beside the earlier conversation, cover
    /// the earlier turns with the deterministic summary so the prompt still runs. Returns the
    /// checkpoint's `(before, after)` bytes, or `None` when nothing could shrink.
    pub(super) fn fit_prompt(
        &mut self,
        wire: Wire,
        secret: Option<&str>,
    ) -> Option<(usize, usize)> {
        let latest = self.history.iter().rposition(Message::is_user)?;
        let summary = compact::auto_summary(&self.history[..latest], secret);
        let Proposal {
            before,
            shrunk: Some((row, after)),
            ..
        } = self.propose(wire, &summary)
        else {
            return None;
        };
        self.history.push(row);
        Some((before, after))
    }

    pub(super) fn checkpoint(
        &mut self,
        journal: &History,
        sid: &str,
        wire: Wire,
        summary: &str,
        pending: bool,
    ) -> Result<Value> {
        let Proposal {
            covered,
            before,
            shrunk,
        } = self.propose(wire, summary);
        let mut after = before;
        let changed = shrunk.is_some();
        if let Some((row, candidate)) = shrunk {
            self.history.push(row);
            let save = if pending {
                journal.write_turn(sid, &self.cwd, &self.history, &self.model)
            } else {
                journal.write(sid, &self.cwd, &self.history, false, &self.model)
            };
            if let Err(error) = save {
                self.history.pop();
                return Err(error.context("Could not save context checkpoint"));
            }
            after = candidate;
        }
        let represented = self
            .history
            .iter()
            .rev()
            .find_map(|m| match m {
                Message::Checkpoint { covered, .. } => Some(*covered),
                _ => None,
            })
            .unwrap_or(0);
        let mut out = json!({
            "sessionId": sid,
            "compacted": changed,
            "beforeBytes": before,
            "afterBytes": after,
            "coveredMessages": self.history[..represented].iter().filter(|m| !matches!(m, Message::Checkpoint { .. })).count()
        });
        if !changed {
            out["reason"] = json!(if covered == 0 {
                "no_earlier_turns"
            } else {
                "summary_not_smaller"
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "compact_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "compact_plan_tests.rs"]
mod plan_tests;
