//! Commit checkpoints under the session writer lock and keep a failed commit out of memory.
use super::{Host, Message, RpcError, Session, emit, rpc};
use crate::direct::{Wire, compact, history::History};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

impl Host {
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
        if let Some(pending) = self
            .sessions
            .get_mut(sid)
            .and_then(|s| s.pending.as_mut())
            .filter(|turn| !turn.cancelled)
        {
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
            Some(plan_note) if !summary.contains("Active plan steps:") => {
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
    pub(super) fn fit_prompt(&mut self, wire: Wire, secret: Option<&str>) -> Option<(usize, usize)> {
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
mod tests {
    use super::*;
    use crate::direct::compact::Prefix;

    fn session() -> Session {
        Session {
            model: "test".to_owned(),
            cwd: "/workspace".to_owned(),
            history: vec![
                Message::User("old private transcript original ".repeat(80)),
                Message::Assistant("old reply".into()),
                Message::User("latest task".into()),
                Message::Assistant("latest answer".into()),
            ],
            pending: None,
            external: vec![],
            permissions: std::sync::Arc::default(),
            cache_policy: crate::direct::CachePolicy::Short,
        }
    }

    #[test]
    fn checkpoint_shrinks_each_wire_keeps_originals_and_refuses_stale_writers() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let journal = History(dir.path().to_owned());
        for wire in [
            Wire::OpenAiChat,
            Wire::AnthropicMessages {
                adaptive_thinking: true,
            },
            Wire::GeminiGenerateContent,
        ] {
            let mut s = session();
            let key = "direct-checkpoint";
            journal
                .write(key, &s.cwd, &s.history, false, &s.model)
                .unwrap();
            let previous = s.history.len();
            let summary = "historical facts only";
            let receipt = s.checkpoint(&journal, key, wire, summary, false).unwrap();
            assert_eq!(receipt["compacted"], true);
            assert!(receipt["afterBytes"].as_u64() < receipt["beforeBytes"].as_u64());
            assert_eq!(receipt["coveredMessages"], 2);
            assert!(
                journal
                    .unchanged(key, &s.cwd, previous, &s.model, &s.model)
                    .is_err()
            );
            assert_eq!(
                s.checkpoint(&journal, key, wire, summary, false).unwrap()["compacted"],
                false
            );
            let (rows, pending, _) = journal.load(key, &s.cwd).unwrap();
            assert!(!pending && rows[0].parts().1.contains("original"));
            assert!(
                matches!(rows.last(), Some(Message::Checkpoint {bytes:Some((before,after)), ..})
                if json!(before) == receipt["beforeBytes"] && json!(after) == receipt["afterBytes"])
            );
            let projected = compact::projection(&rows);
            assert_eq!(projected.len(), 3);
            let body = wire.body("test", &projected);
            let encoded = &body[wire.rows_key()];
            assert!(!encoded.to_string().contains("original"));
            let checkpoint = encoded
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row.to_string().contains(summary))
                .unwrap();
            assert_eq!(checkpoint["role"], "user");
            assert!(
                encoded.to_string().contains("latest task")
                    && encoded.to_string().contains("latest answer")
            );
        }
    }

    #[test]
    fn failed_checkpoint_and_large_summary_preserve_session_memory() {
        let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&d).unwrap();
        let scratch = tempfile::tempdir_in(d).unwrap();
        let journal = History(scratch.path().to_owned());
        let key = "direct-failed";
        let mut s = session();
        let before = s.history.len();
        let no_gain = s
            .checkpoint(
                &journal,
                key,
                Wire::OpenAiChat,
                &"large".repeat(1800),
                false,
            )
            .unwrap();
        assert_eq!(no_gain["compacted"], false);
        assert_eq!(before, s.history.len());
        // Persisting a file to a directory fails on every supported filesystem.
        std::fs::create_dir(scratch.path().join("direct-failed.json")).unwrap();
        assert!(
            s.checkpoint(&journal, key, Wire::OpenAiChat, "short", false)
                .is_err()
        );
        assert_eq!(before, s.history.len());
        assert!(compact::params(&json!({"summary":"my SECRET"}), Some("SECRET")).is_err());
    }

    #[test]
    fn in_turn_projection_preserves_exact_workspace_and_active_tool_rows() {
        for wire in [
            Wire::OpenAiChat,
            Wire::AnthropicMessages {
                adaptive_thinking: true,
            },
            Wire::GeminiGenerateContent,
        ] {
            let s = session();
            let mut messages = s.history;
            messages.push(Message::User("current user".into()));
            let mut body = wire.body("test", &messages);
            let mut prefix = Prefix::new(wire, &body);
            let offset = usize::from(matches!(wire, Wire::OpenAiChat));
            let guidance = json!({"role":"user","test":"trusted workspace"});
            body[wire.rows_key()]
                .as_array_mut()
                .unwrap()
                .insert(offset, guidance.clone());
            prefix.with_guidance(wire, &body);
            let rows = body[wire.rows_key()].as_array_mut().unwrap();
            let current = rows.last().unwrap().clone();
            let pair = [
                json!({"role":"assistant","test":"function_call"}),
                json!({"role":"tool","test":"function_result"}),
            ];
            rows.extend(pair.clone());
            prefix.apply(wire, &mut body, "notes");
            let compacted = body[wire.rows_key()].as_array().unwrap();
            assert_eq!(compacted[offset], guidance);
            assert_eq!(compacted[offset + 2], current);
            assert_eq!(&compacted[offset + 3..], &pair);
            assert!(!body.to_string().contains("old reply"));
        }
    }
}
