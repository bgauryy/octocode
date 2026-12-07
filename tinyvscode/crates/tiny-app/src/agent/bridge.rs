//! A connection's [`Window`]: the window's state through the UI thread, files and search on
//! the connection's own thread.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};

use anyhow::{Context as _, Result, anyhow, bail};
use eframe::egui;
use serde_json::Value;
use tiny_agent::event::{AgentEvent, Outcome};
use tiny_agent::window::{
    CallContext, Edit, Notice, ReadResult, SearchQuery, SearchResult, Window,
};

mod search;
#[cfg(test)]
pub(super) use search::last_search_metrics;

use super::{Call, REPLY_WAIT, Request, Ticket, UNNAMED_CLIENT};
use crate::app::Msg;

static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

/// The [`Window`] of one connection.
#[derive(Clone)]
pub(super) struct Bridge {
    pub(super) home: PathBuf,
    /// The root as the app holds it: tab paths are under it.
    pub(super) root: PathBuf,
    /// The same, canonical, to tell where a link points.
    pub(super) real_root: PathBuf,
    pub(super) tx: Sender<Msg>,
    pub(super) ctx: egui::Context,
}

use super::fs_access::read_disk;

pub(super) fn no_answer(what: &str) -> anyhow::Error {
    anyhow!(
        "the window did not answer within {} seconds; {what}. Try again",
        REPLY_WAIT.as_secs()
    )
}

pub(super) fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Bridge {
    /// Sends a call to the UI thread and waits for its answer; `None` when the window is gone or
    /// did not take the call in time, which then is never carried out.
    pub(super) fn ask<T>(&self, call: impl FnOnce(Sender<T>) -> Call) -> Option<T> {
        let (reply, answer) = channel();
        let ticket = Ticket::default();
        let request = Request {
            ticket: ticket.clone(),
            call: call(reply),
        };
        self.tx.send(Msg::Agent(request)).ok()?;
        self.ctx.request_repaint();
        match answer.recv_timeout(REPLY_WAIT) {
            Ok(value) => Some(value),
            // The UI thread took it just now and is answering.
            Err(RecvTimeoutError::Timeout) if !ticket.abandon() => answer.recv().ok(),
            Err(_) => None,
        }
    }

    /// Tells the UI thread something that needs no answer.
    fn tell(&self, call: Call) {
        let _ = self.tx.send(Msg::Agent(Request {
            ticket: Ticket::default(),
            call,
        }));
        self.ctx.request_repaint();
    }

    pub(super) fn record_step<T>(
        &self,
        client: &str,
        tool: &str,
        path: Option<&str>,
        line: Option<usize>,
        diff: bool,
        result: &Result<T>,
    ) {
        let id = format!("mcp.{}", NEXT_EVENT_ID.fetch_add(1, Ordering::Relaxed));
        let outcome = match result {
            Ok(_) => Outcome::Ok(String::new()),
            Err(err) => Outcome::Error(format!("{err:#}")),
        };
        let mut ev = AgentEvent::now(id, client, tool, outcome);
        if let Some(p) = path {
            let line32 = line.and_then(|l| u32::try_from(l).ok());
            ev = ev.with_target(p, line32, diff && result.is_ok());
        }
        self.tell(Call::Record(ev));
    }

    fn client_name(call: &CallContext) -> &str {
        call.client
            .as_ref()
            .map_or(UNNAMED_CLIENT, |c| c.name.as_str())
    }

    /// The relative and full path of a tool's path, confined to the root. `fileops` lets the
    /// last component be a link; a read or edit must not follow one out of the root.
    pub(super) fn resolve(&self, path: &str) -> Result<(PathBuf, PathBuf)> {
        let relative = PathBuf::from(path);
        let full = crate::editor::fileops::confined(&self.root, &relative)?;
        if let Ok(real) = full.canonicalize()
            && !real.starts_with(&self.real_root)
        {
            bail!("{path} is a link to outside the open folder");
        }
        Ok((relative, full))
    }

    /// Writes a file no editor holds, through `fileops`, and tells the window.
    pub(super) fn write_disk(&self, relative: &Path, full: &Path, content: &str) -> Result<String> {
        let created = full.symlink_metadata().is_err();
        crate::editor::fileops::write_file(&self.root, relative, content.as_bytes())?;
        self.tell(Call::Wrote { created });
        Ok(String::new())
    }
}

impl Window for Bridge {
    fn read(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        limit: Option<usize>,
    ) -> Result<ReadResult> {
        let res = (|| {
            let (relative, full) = self.resolve(path)?;
            let unsaved = match self.ask(|reply| Call::Text { relative, reply }) {
                Some(Some((text, unsaved))) => {
                    return Ok(ReadResult::from_text(&text, line, limit, Some(unsaved)));
                }
                // No editor holds it: the disk is the saved text.
                Some(None) => Some(false),
                // The window did not answer: whether a tab holds unsaved text is unknown.
                None => None,
            };
            let text = read_disk(&full, path)?;
            Ok(ReadResult::from_text(&text, line, limit, unsaved))
        })();
        self.record_step(
            Self::client_name(call),
            "read",
            Some(path),
            line,
            false,
            &res,
        );
        res
    }

    fn search(&mut self, call: &CallContext, query: &SearchQuery) -> Result<SearchResult> {
        let res = self.search_inner(call, query);
        self.record_step(
            Self::client_name(call),
            "search",
            query.path.as_deref(),
            None,
            false,
            &res,
        );
        res
    }

    fn edit(&mut self, call: &CallContext, path: &str, edit: &Edit) -> Result<String> {
        let res = (|| {
            let (relative, full) = self.resolve(path)?;
            let asked = self.ask(|reply| Call::Edit {
                relative: relative.clone(),
                edit: edit.clone(),
                reply,
            });
            match asked {
                Some(Some(result)) => result,
                Some(None) => {
                    let text = edit.apply(&read_disk(&full, path)?)?;
                    self.write_disk(&relative, &full, &text)
                }
                None => Err(no_answer("nothing was changed")),
            }
        })();
        self.record_step(
            Self::client_name(call),
            "edit",
            Some(path),
            None,
            true,
            &res,
        );
        res
    }

    fn write(&mut self, call: &CallContext, path: &str, content: &str) -> Result<String> {
        let res = (|| {
            let (relative, full) = self.resolve(path)?;
            let asked = self.ask(|reply| Call::Write {
                relative: relative.clone(),
                content: content.to_owned(),
                reply,
            });
            match asked {
                Some(Some(result)) => result,
                Some(None) => self.write_disk(&relative, &full, content),
                None => Err(no_answer("nothing was written")),
            }
        })();
        self.record_step(
            Self::client_name(call),
            "write",
            Some(path),
            None,
            true,
            &res,
        );
        res
    }

    fn context(&mut self, call: &CallContext) -> Result<Value> {
        let res = self
            .ask(|reply| Call::Context { reply })
            .ok_or_else(|| no_answer("no context was read"));
        self.record_step(Self::client_name(call), "context", None, None, false, &res);
        res
    }

    fn open(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        diff: bool,
    ) -> Result<String> {
        let res = (|| {
            let (relative, full) = self.resolve(path)?;
            if !diff && !full.is_file() {
                bail!("{path} is not a file of the open folder");
            }
            self.ask(|reply| Call::Open {
                relative,
                line,
                diff,
                reply,
            })
            .unwrap_or_else(|| Err(no_answer("nothing was opened")))
        })();
        self.record_step(
            Self::client_name(call),
            "open",
            Some(path),
            line,
            diff,
            &res,
        );
        res
    }

    fn notify(&mut self, call: &CallContext, notice: &Notice) -> Result<Option<String>> {
        let (answer, answers) = channel();
        let client = Self::client_name(call).to_owned();
        let res = (|| {
            self.ask(|posted| Call::Notify {
                notice: notice.clone(),
                client: client.clone(),
                posted,
                answer,
            })
            .ok_or_else(|| no_answer("the notification was not posted"))?;
            answers
                .recv()
                .map_err(|_| anyhow!("the window closed before the user answered"))
        })();
        self.record_step(&client, "notify", None, None, false, &res);
        res
    }

    fn plugin_tools(&self) -> Vec<tiny_agent::plugin_tools::DynamicToolSpec> {
        tiny_agent::plugin_tools::load_index(&self.home)
    }

    fn plugin_tool(
        &mut self,
        call: &CallContext,
        plugin_id: &str,
        tool_name: &str,
        arguments: &serde_json::Map<String, Value>,
    ) -> Result<Value> {
        let label = format!("{plugin_id}:{tool_name}");
        let res = (|| {
            // Busy, withdrawn-before-start, started-but-unknown and stopped each answer
            // differently (`ToolFailure`), so a retry of a state-changing tool is informed.
            let ticket = crate::host::worker::JobTicket::default();
            let (reply, answer) = channel();
            self.ask(|accepted| {
                Call::PluginTool(crate::host::worker::ToolCall {
                    plugin_id: plugin_id.to_owned(),
                    tool_name: tool_name.to_owned(),
                    arguments: Value::Object(arguments.clone()),
                    ticket: ticket.clone(),
                    reply,
                    accepted,
                })
            })
            .ok_or_else(|| no_answer("the plugin tool did not run"))??;
            let raw =
                crate::host::worker::await_tool(&answer, &ticket, crate::host::worker::TOOL_WAIT)
                    .with_context(|| format!("plugin `{plugin_id}` tool `{tool_name}`"))?;
            Ok(serde_json::from_str(&raw).unwrap_or(Value::String(raw)))
        })();
        self.record_step(Self::client_name(call), &label, None, None, false, &res);
        res
    }
}
