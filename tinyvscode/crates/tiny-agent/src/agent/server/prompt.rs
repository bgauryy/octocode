use super::{Event, Host, Message, Pending};
use crate::direct::{
    MAX_CONTEXT_BYTES, Request, compact, context::multimodal, start_inner_with_thoughts,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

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
        let blocks = p["prompt"]
            .as_array()
            .context("Prompt must contain content blocks")?;
        let user_msg =
            multimodal::parse_prompt_blocks(blocks, self.secret.as_deref().map(String::as_str))?;
        multimodal::check_provider_images(&self.base_url, &user_msg)?;
        let text = user_msg.parts().1.to_owned();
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
        let is_plain_user = matches!(user_msg, Message::User(_));
        let advisor = if is_plain_user {
            advisor_input(&text)?
        } else {
            None
        };
        let warm_subagent = if is_plain_user {
            crate::direct::warm_follow::parse_subagent_slash(&text)?
        } else {
            None
        };
        let extra_bytes = warm_subagent
            .as_ref()
            .map_or(0, |s| s.len().saturating_sub(text.len()));
        // Persist the user's raw `/subagent ...` message in the journal so subsequent normal
        // turns never inherit `SUBAGENT_DIRECTIVE` ("do NOT call any tools").
        let secret = self.secret.as_deref().map(String::as_str);
        let (write_lock, mut messages, compacted) = session.begin_msg(
            &self.journal,
            (sid, &self.harness.default_model),
            (self.wire, secret),
            user_msg,
            extra_bytes,
        )?;
        announce_checkpoint(sid, compacted)?;
        let advisory = advisor.is_some();
        let is_warm_subagent = warm_subagent.is_some();
        if let Some(task) = advisor {
            messages = task;
            scope = None;
        } else if let Some(sub_prompt) = warm_subagent {
            apply_ephemeral_subagent(&mut messages, &session.history, sub_prompt);
        }
        let events = self.events.clone();
        let key = sid.to_owned();
        let sinks = stream_sinks(&self.events, sid);
        let turn = start_inner_with_thoughts(
            Request {
                options: super::super::TurnOptions {
                    role: turn_role(advisory, is_warm_subagent),
                    one_hour: self.harness.anthropic_cache_one_hour,
                    cache_policy: session.cache_policy,
                    routing_key: Some(self.binding.routing_key(&session.cwd, advisory)),
                    reasoning: self.harness.reasoning,
                    // Only an agent turn rebuilds the session's request; others send their own.
                    previous: (!advisory && !is_warm_subagent)
                        .then(|| session.last_request.clone())
                        .flatten(),
                },
                wire: self.wire,
                base_url: self.base_url.clone(),
                model: session.model.clone(),
                secret: self.secret.as_deref().cloned(),
                messages,
            },
            scope,
            Some(self.binding.clone()),
            sinks,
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
            queued_compact: Vec::new(),
        });
        Ok(())
    }
}

const fn turn_role(advisory: bool, warm_subagent: bool) -> super::super::TurnRole {
    if advisory {
        super::super::TurnRole::Advisory
    } else if warm_subagent {
        super::super::TurnRole::WarmSubagent
    } else {
        super::super::TurnRole::Agent
    }
}

/// The journal lock, model messages and any automatic checkpoint `(before, after)` bytes.
type Begun = (std::fs::File, Vec<Message>, Option<(usize, usize)>);

/// A prompt that only fit after an automatic checkpoint tells the client what was compacted.
fn announce_checkpoint(sid: &str, compacted: Option<(usize, usize)>) -> Result<()> {
    let Some(bytes) = compacted else {
        return Ok(());
    };
    super::emit_update(
        sid,
        &compact::status(compact::Reason::Prompt, "completed", Some(bytes)),
    )?;
    super::chunk(
        sid,
        &Message::Checkpoint {
            covered: 0,
            summary: String::new(),
            bytes: Some(bytes),
        },
    )
}

fn stream_sinks(tx: &std::sync::mpsc::SyncSender<Event>, sid: &str) -> crate::agent::Sinks {
    let (live, live_id) = (tx.clone(), sid.to_owned());
    let (th, th_id) = (tx.clone(), sid.to_owned());
    let (note, note_id) = (tx.clone(), sid.to_owned());
    crate::agent::Sinks {
        public: Some(std::sync::Arc::new(move |delta| {
            live.send(Event::Delta(live_id.clone(), delta))
                .map_err(|_| anyhow::anyhow!("Chat closed during streaming"))
        })),
        thought: Some(std::sync::Arc::new(move |thought| {
            th.send(Event::Thought(th_id.clone(), thought))
                .map_err(|_| anyhow::anyhow!("Chat closed during streaming"))
        })),
        // Ephemeral status (retries) travels like a tool update and is never journaled.
        notice: Some(std::sync::Arc::new(move |update| {
            note.send(Event::ToolUpdate(note_id.clone(), update))
                .map_err(|_| anyhow::anyhow!("Chat closed during streaming"))
        })),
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
    #[cfg(test)]
    fn begin(
        &mut self,
        journal: &crate::direct::history::History,
        sid: &str,
        default_model: &str,
        text: String,
        extra_bytes: usize,
    ) -> Result<(std::fs::File, Vec<Message>)> {
        self.begin_msg(
            journal,
            (sid, default_model),
            (crate::direct::Wire::OpenAiChat, None),
            Message::User(text),
            extra_bytes,
        )
        .map(|(lock, messages, _)| (lock, messages))
    }

    /// Journals the prompt as a pending turn and returns the model messages, plus the
    /// `(before, after)` bytes of a checkpoint taken because the prompt did not fit otherwise.
    fn begin_msg(
        &mut self,
        journal: &crate::direct::history::History,
        (sid, default_model): (&str, &str),
        (wire, secret): (crate::direct::Wire, Option<&str>),
        user_msg: Message,
        extra_bytes: usize,
    ) -> Result<Begun> {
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
                    Message::User(_) | Message::UserMedia { .. } | Message::Checkpoint { .. } => {
                        Some(true)
                    }
                    Message::Assistant(_) => Some(false),
                    Message::ToolExchange { rows, .. } if !rows.is_empty() => Some(true),
                    Message::ToolExchange { .. } => None,
                })
                .unwrap_or(false);
        if needs_separator {
            self.history
                .push(Message::Assistant(compact::INTERRUPTED.to_owned()));
        }
        self.history.push(user_msg);
        let fits = |history: &[Message]| {
            compact::projection(history)
                .iter()
                .map(Message::context_bytes)
                .sum::<usize>()
                .saturating_add(extra_bytes)
                <= MAX_CONTEXT_BYTES
        };
        let mut compacted = None;
        if !fits(&self.history) {
            compacted = self.fit_prompt(wire, secret);
            if compacted.is_none() || !fits(&self.history) {
                self.history.truncate(previous);
                anyhow::bail!(
                    "This message does not fit the model context even after compacting earlier turns. Shorten it or start a new chat."
                );
            }
        }
        let mut messages = compact::projection(&self.history);
        if interrupted
            && previous == 0
            && let Some(Message::User(text) | Message::UserMedia { text, .. }) = messages.last_mut()
        {
            text.insert_str(0, &format!("{}\n\n", compact::INTERRUPTED));
        }
        if let Err(error) = journal.write(sid, &self.cwd, &self.history, true, &self.model) {
            self.history.truncate(previous);
            return Err(error);
        }
        Ok((write_lock, messages, compacted))
    }
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod tests;
