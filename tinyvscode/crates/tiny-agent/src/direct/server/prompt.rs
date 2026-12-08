use super::{Event, Host, Message, Pending};
use crate::direct::{MAX_CONTEXT_BYTES, Request, compact, start_inner};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
impl Host {
    pub(super) fn prompt(&mut self, sid: &str, id: &Value, p: &Value) -> Result<()> {
        let scope = self
            .sessions
            .get(sid)
            .and_then(|session| self.scope(sid, session));
        let session = self.sessions.get_mut(sid).context("Unknown session")?;
        ensure!(session.pending.is_none(), "Session has an active turn");
        let mut text = String::new();
        for block in p["prompt"]
            .as_array()
            .context("Prompt must contain text blocks")?
        {
            ensure!(block["type"] == "text", "Only text prompts are supported");
            text.push_str(block["text"].as_str().context("Missing text")?);
        }
        ensure!(!text.trim().is_empty(), "Empty prompt");
        ensure!(
            self.secret.as_ref().is_none_or(|key| !text.contains(key)),
            "The prompt contains the provider credential"
        );
        let (write_lock, messages) =
            session.begin(&self.journal, sid, &self.harness.default_model, text)?;
        let events = self.events.clone();
        let key = sid.to_owned();
        let turn = start_inner(
            Request {
                wire: self.wire,
                base_url: self.base_url.clone(),
                model: session.model.clone(),
                secret: self.secret.clone(),
                messages,
            },
            scope,
            Some(self.binding.clone()),
            move |result| {
                let _ = events.send(Event::Done(key, result));
            },
        )?;
        session.pending = Some(Pending {
            id: id.clone(),
            turn,
            cancelled: false,
            _write_lock: write_lock,
            display: Vec::new(),
        });
        Ok(())
    }
}

impl super::Session {
    fn begin(
        &mut self,
        journal: &crate::direct::history::History,
        sid: &str,
        default_model: &str,
        text: String,
    ) -> Result<(std::fs::File, Vec<Message>)> {
        let write_lock = journal.lock(sid)?;
        let interrupted = journal.unchanged(
            sid,
            &self.cwd,
            self.history.len(),
            &self.model,
            default_model,
        )?;
        let previous = self.history.len();
        if interrupted && !self.history.is_empty() {
            self.history
                .push(Message::Assistant(compact::INTERRUPTED.to_owned()));
        }
        self.history.push(Message::User(text));
        let mut messages = compact::projection(&self.history);
        if interrupted
            && previous == 0
            && let Some(Message::User(text)) = messages.last_mut()
        {
            text.insert_str(0, &format!("{}\n\n", compact::INTERRUPTED));
        }
        if messages.iter().map(Message::context_bytes).sum::<usize>() > MAX_CONTEXT_BYTES {
            self.history.truncate(previous);
            anyhow::bail!("Conversation exceeds context byte limit");
        }
        if let Err(error) = journal.write(sid, &self.cwd, &self.history, true, &self.model) {
            self.history.truncate(previous);
            return Err(error);
        }
        Ok((write_lock, messages))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::history::History;
    #[test]
    fn interrupted_task_survives_restart_and_enters_explicit_continuation_once() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let journal = History(dir.path().to_owned());
        let mut session = super::super::Session {
            model: "model".into(),
            cwd: "workspace".into(),
            history: vec![],
            pending: None,
            external: vec![],
        };
        let key = "direct-recover";
        journal
            .write(key, &session.cwd, &[], false, &session.model)
            .unwrap();
        let (locked, first) = session
            .begin(&journal, key, "model", "Original task".into())
            .unwrap();
        assert_eq!(first.len(), 1);
        assert!(journal.lock(key).is_err());
        drop(locked);
        let (stored, pending, _) = journal.load(key, &session.cwd).unwrap();
        assert!(pending);
        assert!(matches!(stored.as_slice(),[Message::User(s)] if s=="Original task"));
        session.history = stored;
        let (_lock, next) = session
            .begin(&journal, key, "model", "Continue".into())
            .unwrap();
        assert!(
            matches!(next.as_slice(),[Message::User(first),Message::Assistant(warning),Message::User(last)] if first=="Original task" && warning==compact::INTERRUPTED && last=="Continue")
        );
    }
}
