//! One language server's background thread: the editor's jobs for it, in the order the
//! editor produced them ([`Jobs`] keeps only what the server still needs). The worker never
//! waits for an answer: questions, Go to Definition included, are answered through callbacks
//! from the server's reader thread, so a slow server cannot hold up saves and closes.

mod queue;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use anyhow::Result;
use eframe::egui::Context;
use serde_json::{Value, json};
use tiny_core::lsp::catalog::Catalog;

use super::msg::Msg;
pub(crate) use queue::Jobs;

/// Reply channel for a headless `MCP` `lsp` query (`definition` / `hover`).
pub(crate) struct HeadlessReply(pub Sender<Result<Value>>);

impl fmt::Debug for HeadlessReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HeadlessReply")
    }
}

impl PartialEq for HeadlessReply {
    fn eq(&self, _other: &Self) -> bool {
        false
    }
}

/// Work for one language server's background thread, run in the order the editor produced it.
#[derive(Debug, PartialEq)]
pub(crate) enum LspJob {
    Sync {
        path: PathBuf,
        text: String,
        saved: bool,
    },
    SyncDelta {
        path: PathBuf,
        deltas: Vec<tiny_core::lsp::EditDelta>,
        fallback_text: Option<Arc<str>>,
        saved: bool,
    },
    Close(PathBuf),
    /// An editor's hover, preview, suggestion, signature or definition question; answered
    /// through a callback, so the worker does not wait for it.
    Ask {
        path: PathBuf,
        request: crate::lsp::Request,
    },
    /// Headless `MCP` `lsp` query: never opens popups or steals focus.
    Headless {
        path: PathBuf,
        text: Option<String>,
        action: tiny_core::agent::window::LspAction,
        query: Option<String>,
        line: u32,
        column: u32,
        limit: usize,
        reply: HeadlessReply,
    },
}

impl LspJob {
    fn path(&self) -> &Path {
        match self {
            Self::Sync { path, .. }
            | Self::SyncDelta { path, .. }
            | Self::Close(path)
            | Self::Ask { path, .. }
            | Self::Headless { path, .. } => path,
        }
    }

    /// The bytes of document text the job holds.
    #[cfg(test)]
    fn text_len(&self) -> usize {
        match self {
            Self::Sync { text, .. } => text.len(),
            Self::SyncDelta {
                deltas,
                fallback_text,
                ..
            } => {
                deltas.iter().map(|d| d.replacement.len()).sum::<usize>()
                    + fallback_text.as_deref().map_or(0, str::len)
            }
            Self::Ask { request, .. } => request.text.len(),
            Self::Headless { text, .. } => text.as_ref().map_or(0, String::len),
            Self::Close(_) => 0,
        }
    }
}

/// Starts the thread that runs `server`'s jobs until `jobs` is closed (the app dropped the
/// server, or it exited); then the server is shut down. `catalog` names each document's
/// language.
pub(super) fn spawn_lsp_worker(
    server: tiny_core::lsp::Server,
    jobs: Jobs,
    catalog: Arc<Catalog>,
    tx: Sender<Msg>,
    ctx: Context,
) {
    std::thread::spawn(move || {
        let mut worker = Worker {
            server,
            catalog,
            tx,
            ctx,
        };
        // The one question of each kind still waiting; a newer one cancels it.
        let mut outstanding = HashMap::new();
        while let Some(job) = jobs.pop() {
            let result = match job {
                LspJob::Sync { path, text, saved } => worker.sync(&path, &text).and_then(|()| {
                    if saved {
                        worker.server.save(&path)
                    } else {
                        Ok(())
                    }
                }),
                LspJob::SyncDelta {
                    path,
                    deltas,
                    fallback_text,
                    saved,
                } => worker
                    .sync_delta(&path, &deltas, fallback_text.as_deref())
                    .and_then(|()| {
                        if saved {
                            worker.server.save(&path)
                        } else {
                            Ok(())
                        }
                    }),
                LspJob::Close(path) => {
                    if worker.server.is_open(&path) {
                        worker.server.close(&path)
                    } else {
                        Ok(())
                    }
                }
                LspJob::Ask { path, request } => worker
                    .reply_after_sync(&path, &request.text)
                    .and_then(|reply| {
                        crate::lsp::serve(
                            &mut worker.server,
                            &path,
                            request,
                            &mut outstanding,
                            reply,
                        )
                    }),
                LspJob::Headless {
                    path,
                    text,
                    action,
                    query,
                    line,
                    column,
                    limit,
                    reply,
                } => {
                    worker.serve_headless(
                        &path,
                        text.as_deref(),
                        action,
                        query.as_deref(),
                        line,
                        column,
                        limit,
                        &reply,
                    );
                    Ok(())
                }
            };
            worker.report(result);
        }
    });
}

/// What the worker thread holds.
struct Worker {
    server: tiny_core::lsp::Server,
    catalog: Arc<Catalog>,
    tx: Sender<Msg>,
    ctx: Context,
}

impl Worker {
    /// A failure to talk to the server goes to the window quietly; once the server has
    /// exited its exit says so instead.
    fn report(&mut self, result: Result<()>) {
        if let Err(err) = result
            && !self.server.has_exited()
        {
            let _ = self.tx.send(Msg::Quiet(Err(err)));
            self.ctx.request_repaint();
        }
    }

    /// Sends the file's text unless the server has it already (`Server::change` compares
    /// against its retained document and leaves the prior revision intact on send failure).
    fn sync(&mut self, path: &Path, text: &str) -> Result<()> {
        if self.server.is_open(path) {
            self.server.change(path, text)
        } else {
            self.server
                .open_zero_copy(path, &self.catalog.language_id(path), text)
        }
    }

    fn sync_delta(
        &mut self,
        path: &Path,
        deltas: &[tiny_core::lsp::EditDelta],
        fallback_text: Option<&str>,
    ) -> Result<()> {
        if self.server.is_open(path) {
            let result = self.server.change_delta(path, deltas, fallback_text);
            if result.is_err() && self.server.needs_full_text(path) {
                // The server missed an edit; the window has the whole text to send again.
                let _ = self.tx.send(Msg::LspResync(path.to_owned()));
                self.ctx.request_repaint();
            }
            result
        } else if let Some(text) = fallback_text {
            self.server
                .open_zero_copy(path, &self.catalog.language_id(path), text)
        } else {
            Ok(())
        }
    }

    /// Sends a question's text (none: the server has it), and returns where its answer
    /// goes: to the editor, or for Cmd+click and F12 to Go to Definition.
    fn reply_after_sync(
        &mut self,
        path: &Path,
        text: &str,
    ) -> Result<impl FnOnce(u64, crate::lsp::Answer) + Send + 'static + use<>> {
        if !text.is_empty()
            && (!self.server.is_open(path) || !self.server.has_zero_retained_text(path))
        {
            self.sync(path, text)?;
        }
        let (tx, ctx, path) = (self.tx.clone(), self.ctx.clone(), path.to_owned());
        Ok(move |seq, answer| {
            let msg = match answer {
                crate::lsp::Answer::GoTo(found) => Msg::Definition(found),
                answer => Msg::Lsp(path, crate::lsp::Event::Answer { seq, answer }),
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        })
    }

    fn serve_headless_symbols(&mut self, query: &str, limit: usize, reply: &HeadlessReply) {
        let tx = reply.0.clone();
        if let Err(err) = self.server.workspace_symbols(query, move |res| {
            let _ = tx.send(res.map(|items| {
                let arr: Vec<Value> = items
                    .into_iter()
                    .take(limit)
                    .map(|s| {
                        json!({
                            "name": s.name,
                            "kind": s.kind,
                            "containerName": s.container_name,
                            "path": s.path.to_string_lossy(),
                            "line": s.line,
                            "column": s.column,
                        })
                    })
                    .collect();
                json!(arr)
            }));
        }) {
            let _ = reply.0.send(Err(err));
        }
    }

    #[expect(clippy::too_many_arguments, reason = "unpacked Headless job fields")]
    fn serve_headless(
        &mut self,
        path: &Path,
        text: Option<&str>,
        action: tiny_core::agent::window::LspAction,
        query: Option<&str>,
        line: u32,
        column: u32,
        limit: usize,
        reply: &HeadlessReply,
    ) {
        use tiny_core::agent::window::LspAction;
        if action == LspAction::Symbols {
            self.serve_headless_symbols(query.unwrap_or(""), limit, reply);
            return;
        }
        let sync_res = if let Some(t) = text {
            self.sync(path, t)
        } else if !self.server.is_open(path) {
            match std::fs::read_to_string(path) {
                Ok(disk) => self.sync(path, &disk),
                Err(err) => Err(err.into()),
            }
        } else {
            Ok(())
        };
        if let Err(err) = sync_res {
            let _ = reply.0.send(Err(err));
            return;
        }
        let pos = tiny_core::lsp::Position {
            line: line.saturating_sub(1),
            character: column.saturating_sub(1),
        };
        let tx = reply.0.clone();
        let sent = match action {
            LspAction::Hover => self.server.hover(path, pos, move |res| {
                let _ = tx.send(res.map(|opt| match opt {
                    Some(h) => json!({ "contents": h.markdown }),
                    None => Value::Null,
                }));
            }),
            LspAction::Definition => self.server.definition_with(path, pos, move |res| {
                let _ = tx.send(res.map(|opt| match opt {
                    Some(loc) => json!({
                        "path": loc.path.to_string_lossy(),
                        "line": loc.line,
                        "column": loc.column,
                    }),
                    None => Value::Null,
                }));
            }),
            LspAction::References => self.server.references(path, pos, move |res| {
                let _ = tx.send(res.map(|locs| {
                    let arr: Vec<Value> = locs
                        .into_iter()
                        .take(limit)
                        .map(|loc| {
                            json!({
                                "path": loc.path.to_string_lossy(),
                                "line": loc.line,
                                "column": loc.column,
                            })
                        })
                        .collect();
                    json!(arr)
                }));
            }),
            LspAction::DocumentSymbols => self.server.document_symbols(path, move |res| {
                let _ = tx.send(res.map(|syms| {
                    let arr: Vec<Value> = syms
                        .into_iter()
                        .take(limit)
                        .map(|sym| {
                            json!({
                                "name": sym.name,
                                "kind": sym.kind,
                                "line": sym.line,
                            })
                        })
                        .collect();
                    json!(arr)
                }));
            }),
            LspAction::Symbols => unreachable!("handled above"),
        };
        if let Err(err) = sent {
            let _ = reply.0.send(Err(err));
        }
    }
}

#[cfg(test)]
mod tests;
