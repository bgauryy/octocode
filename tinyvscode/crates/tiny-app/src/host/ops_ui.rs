//! Fail-closed UI-thread bridge for plugin host calls (`editor.active`, `editor.read`,
//! `editor.apply_edit`, and `editor.set_diagnostics` parsing).

use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::Context;

use crate::agent::Ticket;
use crate::app::{App, Msg, Tab};
use crate::editor::files::{MAX_EDITOR_BYTES, would_exceed_editor_cap};

const HOST_UI_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct ActiveEditorSnap {
    pub path: String,
    pub language: Option<String>,
    pub dirty: bool,
    pub revision: u64,
    pub cursor_char: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct EditorTextSnap {
    pub text: String,
    pub dirty: bool,
    pub revision: u64,
}

pub struct HostUiRequest {
    pub ticket: Ticket,
    pub call: HostUiCall,
}

pub enum HostUiCall {
    ActiveEditor {
        reply: Sender<Option<ActiveEditorSnap>>,
    },
    ReadEditor {
        relative: PathBuf,
        reply: Sender<Result<Option<EditorTextSnap>, (&'static str, String)>>,
    },
    ApplyEdit {
        relative: PathBuf,
        expected_revision: Option<u64>,
        start_char: Option<usize>,
        end_char: Option<usize>,
        replacement: String,
        reply: Sender<Result<u64, (&'static str, String)>>,
    },
}

/// Sends a request to the UI thread and waits up to [`HOST_UI_WAIT`]; abandons the ticket on timeout.
pub fn ask_ui<T>(
    tx: &Sender<Msg>,
    ctx: &Context,
    build: impl FnOnce(Sender<T>) -> HostUiCall,
) -> Option<T> {
    let (reply, rx) = channel();
    let ticket = Ticket::default();
    let req = HostUiRequest {
        ticket: ticket.clone(),
        call: build(reply),
    };
    tx.send(Msg::HostUi(req)).ok()?;
    ctx.request_repaint();
    match rx.recv_timeout(HOST_UI_WAIT) {
        Ok(val) => Some(val),
        Err(RecvTimeoutError::Timeout) if !ticket.abandon() => rx.recv_timeout(HOST_UI_WAIT).ok(),
        Err(_) => None,
    }
}

/// Executes a [`HostUiRequest`] on the UI thread (`App::receive`).
pub fn handle_host_ui(app: &mut App, req: HostUiRequest) {
    if !req.ticket.take() {
        return;
    }
    match req.call {
        HostUiCall::ActiveEditor { reply } => {
            let snap = match app.tabs.get(app.active_tab) {
                Some(Tab::Editor(ed)) => {
                    let rel = crate::editor::fileops::relative_to(&app.root, &ed.path).map_or_else(
                        || ed.path.to_string_lossy().into_owned(),
                        |p| p.to_string_lossy().into_owned(),
                    );
                    Some(ActiveEditorSnap {
                        path: rel,
                        language: ed
                            .path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(str::to_owned),
                        dirty: ed.dirty,
                        revision: ed.revision,
                        cursor_char: ed.cursor,
                    })
                }
                _ => None,
            };
            let _ = reply.send(snap);
        }
        HostUiCall::ReadEditor { relative, reply } => {
            const MAX_EDITOR_READ_BYTES: usize = tiny_core::plugin::MAX_OUTPUT_BYTES - 1024;
            let full = app.root.join(&relative);
            let snap = match crate::app::editor_ref(&app.tabs, &full) {
                Some(ed) if ed.text.len() > MAX_EDITOR_READ_BYTES => {
                    Err(("too_large", format!("{} exceeds 4 MiB", relative.display())))
                }
                Some(ed) => Ok(Some(EditorTextSnap {
                    text: ed.text.clone(),
                    dirty: ed.dirty,
                    revision: ed.revision,
                })),
                None => Ok(None),
            };
            let _ = reply.send(snap);
        }
        HostUiCall::ApplyEdit {
            relative,
            expected_revision,
            start_char,
            end_char,
            replacement,
            reply,
        } => {
            let res = apply_editor_edit(
                app,
                &relative,
                expected_revision,
                start_char,
                end_char,
                &replacement,
            );
            let _ = reply.send(res);
        }
    }
}

fn apply_editor_edit(
    app: &mut App,
    relative: &std::path::Path,
    expected_revision: Option<u64>,
    start_char: Option<usize>,
    end_char: Option<usize>,
    replacement: &str,
) -> Result<u64, (&'static str, String)> {
    let full = app.root.join(relative);
    let Some(editor) = crate::app::editor_mut(&mut app.tabs, &full) else {
        return Err((
            "not_open",
            format!("{} is not open in an editor tab", relative.display()),
        ));
    };
    if editor.disk_changed {
        return Err((
            "conflict",
            format!("{} has unresolved disk changes", relative.display()),
        ));
    }
    if let Some(exp) = expected_revision
        && exp != editor.revision
    {
        return Err((
            "conflict",
            format!(
                "stale revision: expected {exp}, editor is at {}",
                editor.revision
            ),
        ));
    }
    if start_char.is_some() != end_char.is_some() {
        return Err((
            "invalid_args",
            "`start_char` and `end_char` must be provided together".to_owned(),
        ));
    }
    if let (Some(start), Some(end)) = (start_char, end_char) {
        if start > end {
            return Err((
                "invalid_range",
                format!("start_char ({start}) > end_char ({end})"),
            ));
        }
        let char_count = editor.buf.len_chars();
        if end > char_count {
            return Err((
                "invalid_range",
                format!("end_char ({end}) exceeds file length ({char_count})"),
            ));
        }
        let start_byte = editor.buf.char_to_byte(start);
        let end_byte = editor.buf.char_to_byte(end);
        if would_exceed_editor_cap(editor.text.len(), end_byte - start_byte, replacement.len()) {
            return Err((
                "too_large",
                format!("edit exceeds {} MiB editor limit", MAX_EDITOR_BYTES >> 20),
            ));
        }
        editor.apply_byte_edit(start_byte..end_byte, replacement, Instant::now());
    } else {
        if would_exceed_editor_cap(editor.text.len(), editor.text.len(), replacement.len()) {
            return Err((
                "too_large",
                format!("edit exceeds {} MiB editor limit", MAX_EDITOR_BYTES >> 20),
            ));
        }
        editor.apply_byte_edit(0..editor.text.len(), replacement, Instant::now());
    }
    app.ctx.request_repaint();
    Ok(editor.revision)
}
