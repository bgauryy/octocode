//! Asynchronous ACP handlers for `_tinyeditor/session/warm`, `_tinyeditor/session/subagent`,
//! and KV-cache-preserving session forks (`_tinyeditor/session/fork`).

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::{Event, Host, Session};
use crate::direct::{Message, Request, State, Turn, TurnOptions, TurnRole, compact, warm_follow};

impl Host {
    pub(super) fn finish_aux(&mut self, sid: &str, id: &Value) {
        if let Some(list) = self.aux_turns.get_mut(sid) {
            list.retain(|(req_id, _)| req_id != id);
            if list.is_empty() {
                self.aux_turns.remove(sid);
            }
        }
    }

    pub(super) fn cancel_session(&mut self, sid: &str) {
        if let Some(turn) = self.sessions.get_mut(sid).and_then(|s| s.pending.as_mut()) {
            turn.cancelled = true;
            turn.turn.cancel();
        }
        if let Some(aux) = self.aux_turns.remove(sid) {
            for (_, turn) in aux {
                turn.cancel();
            }
        }
    }

    /// Forks a loaded idle session into a new durable `sessionId` sharing 100% of the parent's
    /// KV-cached prefix (`tools`, `system`, `workspace`, `mcp:catalog`, `mcp:hot_schemas`, `history`).
    pub(super) fn fork_session(&mut self, source_sid: &str) -> Result<Value> {
        self.binding.check()?;
        self.ensure_pinned_hot_mcp(source_sid);
        let source = self.sessions.get(source_sid).context("Unknown session")?;
        ensure!(
            source.pending.is_none(),
            "Finish or cancel the active turn before forking this session"
        );
        let _source_lock = self.journal.lock(source_sid)?;
        let interrupted = self.journal.unchanged(
            source_sid,
            &source.cwd,
            source.history.len(),
            &source.model,
            &self.harness.default_model,
        )?;
        let mut history = source.history.clone();
        if interrupted && !history.is_empty() {
            let needs_sep = history
                .iter()
                .rev()
                .find_map(|m| match m {
                    Message::User(_) | Message::UserMedia { .. } | Message::Checkpoint { .. } => {
                        Some(true)
                    }
                    Message::Assistant(_) => Some(false),
                    Message::ToolExchange { rows, .. } if !rows.is_empty() => Some(true),
                    Message::ToolExchange { .. } => None,
                })
                .unwrap_or(false);
            if needs_sep {
                history.push(Message::Assistant(compact::INTERRUPTED.to_owned()));
            }
        }
        let cwd = source.cwd.clone();
        let model = source.model.clone();
        let external = source.external.clone();
        let cache_policy = source.cache_policy;
        let cloned_perms = source
            .permissions
            .lock()
            .expect("session permissions mutex")
            .clone();

        let time = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let fork_id = format!(
            "direct-{}-{time}-{}",
            std::process::id(),
            self.sessions.len()
        );
        let _fork_lock = self.journal.lock(&fork_id)?;
        self.journal
            .write(&fork_id, &cwd, &history, false, &model)?;
        if let Some(hot) = self.pinned_hot_mcp.get(source_sid).cloned() {
            self.pinned_hot_mcp.insert(fork_id.clone(), hot);
        }
        self.sessions.insert(
            fork_id.clone(),
            Session {
                model: model.clone(),
                cwd,
                history,
                pending: None,
                last_request: None,
                external,
                permissions: Arc::new(Mutex::new(cloned_perms)),
                cache_policy,
            },
        );
        Ok(json!({
            "sessionId": fork_id,
            "forkedFrom": source_sid,
            "configOptions": self.harness.session_options(&model, cache_policy),
        }))
    }

    pub(super) fn warm_prefix(&mut self, sid: &str, id: &Value) -> Result<()> {
        let session = self.sessions.get(sid).context("Unknown session")?;
        ensure!(session.pending.is_none(), "Session has an active turn");
        let messages = compact::projection(&session.history);
        self.ensure_pinned_hot_mcp(sid);
        self.spawn_aux(sid, id, TurnRole::Prewarm, messages, None)
    }

    pub(super) fn warm_subagent(&mut self, sid: &str, id: &Value, params: &Value) -> Result<()> {
        let session = self.sessions.get(sid).context("Unknown session")?;
        let goals = params["goals"]
            .as_str()
            .or_else(|| params["task"].as_str())
            .or_else(|| params["prompt"].as_str())
            .context("Expected non-empty `goals` (or `task`) string")?;
        let plan = params["plan"].as_str();
        let role = params["role"].as_str();
        let attachment = params["context"].as_str();
        let str_vec = |key: &str| -> Vec<String> {
            params[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        };
        let kpis = str_vec("kpis");
        let references = str_vec("references");
        ensure!(
            self.secret.as_deref().is_none_or(|key| {
                let raw = params.to_string();
                !raw.contains(key.as_str())
            }),
            "Subagent task contains the provider credential"
        );
        let include_history = params["includeHistory"].as_bool().unwrap_or(true);
        let mut messages = if include_history {
            compact::projection(&session.history)
        } else {
            Vec::new()
        };
        messages.push(Message::User(warm_follow::format_subagent_brief(
            warm_follow::SUBAGENT_DIRECTIVE,
            &warm_follow::SubagentBrief {
                role,
                plan,
                goals,
                kpis: &kpis,
                references: &references,
                context: attachment,
            },
        )?));
        self.ensure_pinned_hot_mcp(sid);
        self.spawn_aux(
            sid,
            id,
            TurnRole::WarmSubagent,
            messages,
            Some(include_history),
        )
    }

    fn spawn_aux(
        &mut self,
        sid: &str,
        id: &Value,
        role: TurnRole,
        messages: Vec<Message>,
        include_history: Option<bool>,
    ) -> Result<()> {
        self.binding.check()?;
        let session = self.sessions.get(sid).context("Unknown session")?;
        let mut scope = self.scope(sid, session);
        let request = Request {
            options: TurnOptions {
                cache_policy: session.cache_policy,
                one_hour: self.harness.anthropic_cache_one_hour,
                role,
                routing_key: Some(self.binding.routing_key(&session.cwd, false)),
                reasoning: self.harness.reasoning,
                previous: None,
            },
            wire: self.wire,
            base_url: self.base_url.clone(),
            model: session.model.clone(),
            secret: self.secret.as_deref().cloned(),
            messages,
        };
        let state = Arc::new(Mutex::new(State {
            binding: Some(Arc::clone(&self.binding)),
            ..State::default()
        }));
        self.aux_turns
            .entry(sid.to_owned())
            .or_default()
            .push((id.clone(), Turn(Arc::clone(&state))));
        let events = self.events.clone();
        let req_id = id.clone();
        let sid_key = sid.to_owned();
        std::thread::Builder::new()
            .name("direct-aux".into())
            .spawn(move || {
                let outcome = match include_history {
                    None => warm_follow::run_prewarm(request, &mut scope, &state).map(|usage| {
                        let mut reply = json!({ "warmed": true });
                        usage.attach(&mut reply);
                        reply
                    }),
                    Some(hist) => {
                        warm_follow::run_warm_subagent(&request, &mut scope, &state).map(|text| {
                            let usage = state.lock().expect("turn state mutex").cache.clone();
                            let mut reply = json!({
                                "text": text,
                                "warmFollow": true,
                                "includeHistory": hist,
                            });
                            if usage.responses.is_some() {
                                usage.attach(&mut reply);
                            }
                            reply
                        })
                    }
                };
                let _ = events.send(Event::AuxDone(sid_key, req_id, outcome));
            })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::{
        CachePolicy, binding::Binding, history::History, permissions::SessionPermissions,
        server::HarnessConfig,
    };
    use std::collections::BTreeMap;

    #[test]
    fn fork_session_preserves_cached_prefix_permissions_and_isolates_parent_journal() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let (journal, binding) =
            Binding::prepare(&History(dir.path().to_owned(), None), None, || Ok(None)).unwrap();
        let parent_id = "direct-parent";
        let parent_rows = vec![
            Message::User("Design cache".into()),
            Message::Assistant("Tiered prefix ready.".into()),
        ];
        journal
            .write(parent_id, "/ws", &parent_rows, false, "m2")
            .unwrap();

        let mut perms = SessionPermissions::default();
        perms.deny_glob("src/gen/**").unwrap();

        let (tx, _rx) = std::sync::mpsc::sync_channel(1);
        let mut host = Host {
            harness: Arc::new(HarnessConfig {
                anthropic_cache_one_hour: false,
                http_servers: vec![],
                default_model: "m1".into(),
                models: vec!["m1".into(), "m2".into()],
                personal_home: dir.path().to_owned(),
                ..HarnessConfig::default()
            }),
            wire: crate::direct::Wire::OpenAiChat,
            base_url: "http://127.0.0.1".into(),
            secret: None,
            sessions: BTreeMap::new(),
            events: tx,
            initialized: true,
            journal,
            scanned_cold: false,
            binding,
            approved_mcp: vec![],
            workspace_connector: None,
            terminal_capability: false,
            next_request: 0,
            tool_requests: BTreeMap::new(),
            pinned_hot_mcp: BTreeMap::from([(
                parent_id.into(),
                BTreeMap::from([("hot-rev-1".into(), 5_000)]),
            )]),
            aux_turns: BTreeMap::new(),
        };
        host.sessions.insert(
            parent_id.into(),
            Session {
                model: "m2".into(),
                cwd: "/ws".into(),
                history: parent_rows,
                pending: None,
                last_request: None,
                external: vec![],
                permissions: Arc::new(Mutex::new(perms)),
                cache_policy: CachePolicy::Hybrid,
            },
        );

        let res = host.fork_session(parent_id).unwrap();
        let fork_id = res["sessionId"].as_str().unwrap().to_owned();
        assert_ne!(fork_id, parent_id);
        assert_eq!(res["forkedFrom"], parent_id);
        assert_eq!(
            host.pinned_hot_mcp.get(&fork_id),
            host.pinned_hot_mcp.get(parent_id)
        );

        // Mutating the fork's permissions or history never mutates the parent.
        assert_eq!(
            host.sessions[&fork_id]
                .permissions
                .lock()
                .unwrap()
                .snapshot()["denyGlobs"],
            json!(["src/gen/**"])
        );
        host.manage_permissions(&fork_id, &json!({"action": "deny_glob", "glob": "docs/**"}))
            .unwrap();
        assert_eq!(
            host.sessions[parent_id]
                .permissions
                .lock()
                .unwrap()
                .snapshot()["denyGlobs"],
            json!(["src/gen/**"])
        );
        let (fork_disk, fork_pending, fork_model) = host.journal.load(&fork_id, "/ws").unwrap();
        assert!(!fork_pending);
        assert_eq!(fork_model.as_deref(), Some("m2"));
        assert_eq!(fork_disk[0].parts().1, "Design cache");
        assert_eq!(host.journal.load(parent_id, "/ws").unwrap().0.len(), 2);
    }
}
