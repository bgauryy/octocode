use super::{Event, Host, Message, Pending};
use crate::direct::{MAX_CONTEXT_BYTES, Request, compact, start_inner};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
fn extract_prompt_text(p: &Value) -> Result<String> {
    let mut text = String::new();
    for block in p["prompt"]
        .as_array()
        .context("Prompt must contain text blocks")?
    {
        ensure!(block["type"] == "text", "Only text prompts are supported");
        text.push_str(block["text"].as_str().context("Missing text")?);
    }
    ensure!(!text.trim().is_empty(), "Empty prompt");
    Ok(text)
}

impl Host {
    pub(super) fn prompt(&mut self, sid: &str, id: &Value, p: &Value) -> Result<()> {
        self.ensure_pinned_hot_mcp(sid);
        let mut scope = self
            .sessions
            .get(sid)
            .map(|session| self.scope(sid, session));
        let round_writer = self.round_writer(sid);
        let session = self.sessions.get_mut(sid).context("Unknown session")?;
        ensure!(session.pending.is_none(), "Session has an active turn");
        let text = extract_prompt_text(p)?;
        if let Some(skill) = crate::direct::workspace_tools::selected_id(
            std::path::Path::new(&session.cwd),
            &self.harness.personal_home,
            &text,
        ) {
            self.next_request += 1;
            scope
                .as_mut()
                .context("Open a trusted workspace to activate a skill")?
                .selected_skill = Some((
                format!("tiny-selected-skill-{}", self.next_request),
                skill.to_owned(),
            ));
        }
        ensure!(
            self.secret
                .as_deref()
                .is_none_or(|key| !text.contains(key.as_str())),
            "The prompt contains the provider credential"
        );
        let advisor = advisor_input(&text)?;
        let warm_subagent = crate::direct::warm_follow::parse_subagent_slash(&text)?;
        let extra_bytes = warm_subagent
            .as_ref()
            .map_or(0, |s| s.len().saturating_sub(text.len()));
        // Persist the user's raw `/subagent ...` message in the journal so subsequent normal
        // turns never inherit `SUBAGENT_DIRECTIVE` ("do NOT call any tools").
        let (write_lock, mut messages) = session.begin(
            &self.journal,
            sid,
            &self.harness.default_model,
            text,
            extra_bytes,
        )?;
        let advisory = advisor.is_some();
        let is_warm_subagent = warm_subagent.is_some();
        if let Some(task) = advisor {
            messages = task;
            scope = None;
        } else if let Some(sub_prompt) = warm_subagent {
            apply_ephemeral_subagent(&mut messages, &session.history, sub_prompt);
        }
        let cache_policy = session.cache_policy;
        let events = self.events.clone();
        let key = sid.to_owned();
        let live = self.events.clone();
        let live_id = sid.to_owned();
        let turn = start_inner(
            Request {
                options: super::super::TurnOptions {
                    role: if advisory {
                        super::super::TurnRole::Advisory
                    } else if is_warm_subagent {
                        super::super::TurnRole::WarmSubagent
                    } else {
                        super::super::TurnRole::Agent
                    },
                    one_hour: self.harness.anthropic_cache_one_hour,
                    cache_policy,
                    routing_key: Some(self.binding.routing_key(&session.cwd, advisory)),
                },
                wire: self.wire,
                base_url: self.base_url.clone(),
                model: session.model.clone(),
                secret: self.secret.as_deref().cloned(),
                messages,
            },
            scope,
            Some(self.binding.clone()),
            Some(std::sync::Arc::new(move |text| {
                live.send(Event::Delta(live_id.clone(), text))
                    .map_err(|_| anyhow::anyhow!("Chat closed during streaming"))
            })),
            Some(round_writer),
            move |result| {
                let _ = events.send(Event::Done(key, result));
            },
        )?;
        session.pending = Some(Pending {
            id: id.clone(),
            turn,
            cancelled: false,
            streamed: false,
            _write_lock: write_lock,
            display: Vec::new(),
            partial_round: None,
        });
        Ok(())
    }
}

/// Only material in the user's current submission crosses the advisory boundary.
fn advisor_input(text: &str) -> Result<Option<Vec<Message>>> {
    let mut words = text.trim_start().splitn(2, char::is_whitespace);
    if words.next() != Some("/delegate") {
        return Ok(None);
    }
    let content = words.next().unwrap_or_default().trim();
    let (task, attachment) = content
        .split_once("\n\nAttached editor context: ")
        .map_or((content, None), |(task, context)| (task, Some(context)));
    ensure!(
        !task.trim().is_empty(),
        "Give the advisor a task after /delegate"
    );
    let mut messages = Vec::new();
    if let Some(context) = attachment {
        messages.push(Message::User(super::super::envelope::wrap_workspace(
            "user:attached-editor-context",
            "Attached editor context:",
            context,
        )));
    }
    messages.push(Message::User(task.trim().to_owned()));
    Ok(Some(messages))
}

fn apply_ephemeral_subagent(messages: &mut [Message], history: &[Message], sub_prompt: String) {
    if let Some(Message::User(last)) = messages.last_mut() {
        if let Some(prefix_warn) = last.strip_suffix(history.last().map_or("", |m| m.parts().1)) {
            *last = format!("{prefix_warn}{sub_prompt}");
        } else {
            *last = sub_prompt;
        }
    }
}

impl super::Session {
    fn begin(
        &mut self,
        journal: &crate::direct::history::History,
        sid: &str,
        default_model: &str,
        text: String,
        extra_bytes: usize,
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
        let needs_separator = interrupted
            && self
                .history
                .iter()
                .rev()
                .find_map(|m| match m {
                    Message::User(_) | Message::Checkpoint { .. } => Some(true),
                    Message::Assistant(_) => Some(false),
                    Message::ToolExchange { rows, .. } if !rows.is_empty() => Some(true),
                    Message::ToolExchange { .. } => None,
                })
                .unwrap_or(false);
        if needs_separator {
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
        if messages
            .iter()
            .map(Message::context_bytes)
            .sum::<usize>()
            .saturating_add(extra_bytes)
            > MAX_CONTEXT_BYTES
        {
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
    fn advisor_receives_only_current_explicit_task_and_attachment_stays_first_across_followups() {
        let first = advisor_input("/delegate Review\n\nAttached editor context: a.rs\nrecord")
            .unwrap()
            .unwrap();
        let second = advisor_input("/delegate Reconsider\n\nAttached editor context: a.rs\nrecord")
            .unwrap()
            .unwrap();
        assert!(
            matches!((&first[..], &second[..]), ([Message::User(a), Message::User(t)], [Message::User(b), Message::User(u)]) if a == b && a.contains("record") && t == "Review" && u == "Reconsider")
        );
        assert!(advisor_input("/delegate").is_err());
        assert!(advisor_input("/delegate-skill args").unwrap().is_none());
    }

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
            permissions: std::sync::Arc::default(),
            cache_policy: crate::direct::CachePolicy::Short,
        };
        let key = "direct-recover";
        journal
            .write(key, &session.cwd, &[], false, &session.model)
            .unwrap();
        let (locked, first) = session
            .begin(&journal, key, "model", "Original task".into(), 0)
            .unwrap();
        assert_eq!(first.len(), 1);
        assert!(journal.lock(key).is_err());
        drop(locked);
        let (stored, pending, _) = journal.load(key, &session.cwd).unwrap();
        assert!(pending);
        assert!(matches!(stored.as_slice(),[Message::User(s)] if s=="Original task"));
        session.history = stored;
        let (_lock, next) = session
            .begin(&journal, key, "model", "Continue".into(), 0)
            .unwrap();
        assert!(
            matches!(next.as_slice(),[Message::User(first),Message::Assistant(warning),Message::User(last)] if first=="Original task" && warning==compact::INTERRUPTED && last=="Continue")
        );
    }

    #[test]
    fn subagent_slash_keeps_journal_clean_for_subsequent_agent_turns() {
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
            permissions: std::sync::Arc::default(),
            cache_policy: crate::direct::CachePolicy::Short,
        };
        let key = "direct-subagent";
        journal
            .write(key, &session.cwd, &[], false, &session.model)
            .unwrap();
        let raw = "/subagent Audit lock ordering";
        let wrapped = crate::direct::warm_follow::parse_subagent_slash(raw)
            .unwrap()
            .unwrap();
        let extra = wrapped.len().saturating_sub(raw.len());
        let (_lock, mut messages) = session
            .begin(&journal, key, "model", raw.into(), extra)
            .unwrap();
        apply_ephemeral_subagent(&mut messages, &session.history, wrapped);
        assert!(
            messages
                .last()
                .unwrap()
                .parts()
                .1
                .contains("do NOT call any tools")
        );
        assert_eq!(session.history.last().unwrap().parts().1, raw);
        let (reloaded, _, _) = journal.load(key, &session.cwd).unwrap();
        assert!(
            !reloaded
                .last()
                .unwrap()
                .parts()
                .1
                .contains("do NOT call any tools")
        );
    }
}
