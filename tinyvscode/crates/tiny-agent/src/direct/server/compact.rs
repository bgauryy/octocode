//! Commit checkpoints under the session writer lock and keep a failed commit out of memory.
use super::{Host, Message, Session};
use crate::direct::{Wire, compact, history::History};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

impl Host {
    pub(super) fn compact(&mut self, sid: &str, p: &Value, active: bool) -> Result<Value> {
        self.binding.check()?;
        let summary = compact::params(p, self.secret.as_deref())?;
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
        session.checkpoint(&self.journal, sid, self.wire, summary, pending)
    }
}

impl Session {
    pub(super) fn checkpoint(
        &mut self,
        journal: &History,
        sid: &str,
        wire: Wire,
        summary: &str,
        pending: bool,
    ) -> Result<Value> {
        let covered = self
            .history
            .iter()
            .rposition(|m| matches!(m, Message::User(_)))
            .unwrap_or(0);
        let bytes = |history: &[Message]| {
            wire.body(&self.model, &compact::projection(history))[wire.rows_key()]
                .to_string()
                .len()
        };
        let before = bytes(&self.history);
        let mut after = before;
        let mut changed = false;
        if covered > 0 {
            self.history.push(Message::Checkpoint {
                covered,
                summary: summary.to_owned(),
            });
            let candidate = bytes(&self.history);
            if candidate < before {
                if let Err(error) =
                    journal.write(sid, &self.cwd, &self.history, pending, &self.model)
                {
                    self.history.pop();
                    return Err(error.context("Could not save context checkpoint"));
                }
                changed = true;
                after = candidate;
            } else {
                self.history.pop();
            }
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
        Ok(
            json!({"sessionId":sid,"compacted":changed,"beforeBytes":before,"afterBytes":after,"coveredMessages":self.history[..represented].iter().filter(|m| !matches!(m,Message::Checkpoint{..})).count()}),
        )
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
