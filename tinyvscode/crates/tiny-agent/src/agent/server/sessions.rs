//! Chat-history requests across the workspace's journals: `_tinyeditor/session/search` and
//! `_tinyeditor/session/rename`.
use super::{Event, Host};
use crate::direct::history::{self, History};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) const SEARCH: &str = "_tinyeditor/session/search";
pub(super) const RENAME: &str = "_tinyeditor/session/rename";
const DEFAULT_LIMIT: u64 = 20;
const MAX_LIMIT: u64 = 200;

/// The request's workspace, or this connection's own when `cwd` is omitted.
fn workspace(p: &Value) -> Result<String> {
    if p.get("cwd").is_some() {
        return history::workspace(p);
    }
    Ok(std::env::current_dir()?
        .canonicalize()?
        .to_string_lossy()
        .into_owned())
}

impl Host {
    /// Searches on its own thread so streaming chats keep flowing; answered via `AuxDone`.
    pub(super) fn search_sessions(&mut self, id: &Value, p: &Value) -> Result<()> {
        let cwd = workspace(p)?;
        let query = p["query"].as_str().context("Expected `query`")?.to_owned();
        let limit = p["limit"]
            .as_u64()
            .unwrap_or(DEFAULT_LIMIT)
            .clamp(1, MAX_LIMIT);
        let journal = History(self.journal.0.clone(), self.journal.1);
        let (events, id) = (self.events.clone(), id.clone());
        std::thread::Builder::new()
            .name("direct-session-search".into())
            .spawn(move || {
                let limit = usize::try_from(limit).unwrap_or(usize::MAX);
                let result = journal.search(&cwd, &query, limit);
                let _ = events.send(Event::AuxDone(String::new(), id, result));
            })?;
        Ok(())
    }

    /// Stores the title in the chat's journal, so `session/list` shows it from then on.
    pub(super) fn rename_session(&mut self, sid: &str, p: &Value) -> Result<Value> {
        let title = history::clean_title(p["title"].as_str().context("Expected `title`")?);
        ensure!(!title.is_empty(), "Type a title");
        let cwd = workspace(p)?;
        ensure!(
            self.sessions.get(sid).is_none_or(|s| s.pending.is_none()),
            "Session has an active turn"
        );
        let _lock = self.journal.lock(sid)?;
        if let Some(session) = self.sessions.get_mut(sid) {
            let pending = self.journal.unchanged(
                sid,
                &session.cwd,
                session.history.len(),
                &session.model,
                &self.harness.default_model,
            )?;
            session.history.push(history::title_receipt(&title));
            if let Err(error) =
                self.journal
                    .write(sid, &session.cwd, &session.history, pending, &session.model)
            {
                session.history.pop();
                return Err(error.context("Could not save the chat title"));
            }
        } else {
            self.journal
                .adopt(sid, &cwd, self.wire, &self.harness.default_model)?;
            let (mut rows, pending, model) = self.journal.load(sid, &cwd)?;
            rows.push(history::title_receipt(&title));
            let model = model.unwrap_or_else(|| self.harness.default_model.clone());
            self.journal
                .write(sid, &cwd, &rows, pending, &model)
                .context("Could not save the chat title")?;
        }
        Ok(json!({"sessionId": sid, "title": title}))
    }
}
