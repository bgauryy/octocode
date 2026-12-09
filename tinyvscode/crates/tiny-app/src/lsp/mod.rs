//! The language-server pop-ups of the editor: the hover box (the problems at a place, then
//! the server's Markdown), the definition preview while Cmd is held, the suggestion list
//! with the docs of its selected item, signature help, and the wavy lines under problems.
//!
//! Each editor keeps a [`State`] in its view cache. The app tells it about the file's server
//! ([`State::attach`], [`State::set_diagnostics`]). The editor queues a [`Request`] for each
//! question; at the end of its frame they go through the attached sink to the app, which
//! hands them to the server's worker thread, where [`serve`] asks the server without
//! waiting. The answer comes back as [`Event::Answer`] with the number of its request
//! (`seq`); an answer to a request that is no longer the latest of its kind, or that an edit
//! made stale, is dropped.
//!
//! Nothing here runs per frame that depends only on data: problems are mapped to characters
//! once per text and list of problems, their underlines once per layout, and the suggestion
//! list is ranked once per typed prefix.

mod completion;
mod definition;
mod editor;
pub(crate) mod error_lens;
mod frame;
mod hover;
pub(crate) mod inlay_hints;
pub(crate) mod path_complete;
mod place;
mod signature;
pub(crate) mod snippets;
pub(crate) mod text;
mod typing;
mod waves;

pub(crate) use tiny_core::lsp_offer as offer;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::sync::Arc;

use eframe::egui::Galley;
use eframe::egui::{Id, Pos2, Rect, Vec2};
use tiny_core::grammar::{Language, Registry};
use tiny_core::lsp::{Capabilities, Diagnostic, Severity, Signatures};

use crate::markdown::view::MdView;
pub(crate) use completion::{Accept, List, accept};
pub(crate) use editor::{accept_suggestion, command_click, typed_text, windowed_after};
pub use tiny_core::lsp_offer::message::{Answer, Ask, Event, IntoSharedStr, Request, Sink};
pub use tiny_core::lsp_offer::serve::{fenced, serve};
use waves::{Problem, Wave};

/// Looks up the language of a code fence's tag.
type LanguageOf<'a> = &'a dyn Fn(&str) -> Option<Arc<Language>>;
type ErrorLensCache = (u64, u64, usize, Vec<(usize, Severity, String)>);

/// What the app told the editor about its file's language server.
struct Attached {
    capabilities: Arc<Capabilities>,
    languages: Arc<Registry>,
    sink: Sink,
}

/// The hover box, or the definition preview while Cmd is held.
struct HoverBox {
    word: Range<usize>,
    preview: bool,
    problems: Vec<(Severity, String)>,
    markdown: Option<(u64, String)>,
    /// A scripted run's box, which stays without a pointer over it.
    pinned: bool,
}

struct SignatureBox {
    seq: u64,
    help: Signatures,
}

/// A suggestion request due at `due` (seconds of the input clock).
struct Suggest {
    due: f64,
    trigger: Option<String>,
}

/// The pointer resting on a word.
struct Rest {
    at: usize,
    word: Range<usize>,
    since: f64,
    asked: bool,
    command: bool,
}

/// A completion request in flight.
struct Asked {
    seq: u64,
    at: usize,
    start: usize,
    prefix: String,
}

/// The newest request of each kind; an answer to another is dropped.
#[derive(Default)]
struct Waiting {
    hover: Option<u64>,
    completion: Option<Asked>,
    /// The request and the item (an index into the list's items) it resolves.
    resolve: Option<(u64, usize)>,
    signature: Option<u64>,
}

/// One outline symbol reported by `textDocument/documentSymbol`.
#[derive(Debug, Clone)]
pub struct DocSymbol {
    pub name: String,
    pub kind: String,
    pub line: u32,
}

/// The editor's language-server pop-ups and problem underlines.
#[derive(Default)]
pub struct State {
    server: Option<Attached>,
    diagnostics: Arc<Vec<Diagnostic>>,
    doc_symbols: Vec<DocSymbol>,
    doc_symbols_hash: Option<u64>,
    path_dirs: path_complete::DirCache,
    /// When the text last changed without its symbols asked, so typing asks once it rests.
    doc_symbols_due: Option<(u64, f64)>,
    /// Counts the lists of problems received, so a new one is mapped again.
    generation: u64,
    /// The problems as characters, for the text hash and generation they were made for.
    problems: Option<(u64, u64, Vec<Problem>)>,
    /// The underlines, for the `(layout, generation, char_offset)` they were made for.
    waves: Option<(u64, u64, usize, Vec<Wave>)>,
    /// Cached inline Error Lens `(end_char, severity, summary)` entries for `(text_hash, generation, max_problems)`.
    error_lens: Option<ErrorLensCache>,
    /// Viewport-bounded LSP inlay hints state and rendered pill cache.
    pub(crate) inlays: inlay_hints::InlayState,
    outbox: Vec<Request>,
    /// The format request waiting for its answer, and the text revision it was asked at.
    pending_format: Option<(u64, u64)>,
    seq: u64,
    waiting: Waiting,
    pointer: Option<Rest>,
    hover: Option<HoverBox>,
    hover_view: MdView,
    list: Option<List>,
    docs_view: MdView,
    signature: Option<SignatureBox>,
    signature_view: MdView,
    suggest: Option<Suggest>,
    /// When the selected item's details are due to be asked for.
    resolve_due: Option<f64>,
    /// Where the pop-ups were drawn last frame, for presses outside them.
    rects: Vec<Rect>,
    /// Full horizontal band of the active caret line last frame.
    active_line: Option<Rect>,
    /// The last frame this editor was drawn on, the text hash and caret it had then, and
    /// its scroll position.
    frame: Option<u64>,
    text_hash: Option<u64>,
    caret: Option<usize>,
    offset: Option<Vec2>,
    /// The scripted run's last request handled, and the frame its answer first showed.
    probe: u64,
    probe_shown_at: Option<u64>,
    /// Requests built-in relative path completion on the next frame (`Trigger Suggest`).
    path_suggest_due: bool,
    /// Where the text was drawn last frame (for tests that point at a character).
    #[cfg(test)]
    pub origin: Option<Pos2>,
}

/// What the editor drew this frame, for [`State::after`].
pub struct Drawn<'a> {
    /// The editor's number, which keeps its pop-ups apart from other editors'.
    pub editor: u64,
    /// The text widget.
    pub widget: Id,
    pub text: &'a str,
    /// The editor's buffer: `O(groups)` UTF-16 position resolution, and the shared snapshot of
    /// `text` a request carries, made only when one is sent.
    pub buf: Option<&'a crate::editor::buffer::PieceBuffer>,
    /// Global character index where `galley` starts (`0` for whole-file widgets, `slice.start_char` for windowed).
    pub char_offset: usize,
    /// Number of characters covered by `galley` (`usize::MAX` for whole-file widgets).
    pub window_chars: usize,
    pub text_hash: u64,
    /// Counts the layouts made, so a new one is underlined again.
    pub layout: u64,
    pub galley: &'a Galley,
    /// Where the layout's origin is on screen.
    pub origin: Pos2,
    /// The part of the editor on screen.
    pub viewport: Rect,
    pub caret: Option<usize>,
    /// The user changed the text this frame, typing `typed` (empty for a deletion).
    pub changed: bool,
    pub typed: &'a str,
    /// The file's extension, the fence tag of code in docs.
    pub fence: &'a str,
    /// The file's path on disk, for built-in relative Path Intellisense.
    pub path: &'a std::path::Path,
}

impl Drawn<'_> {
    pub(crate) fn snapshot_arc(&self) -> Arc<str> {
        self.buf.map_or_else(
            || Arc::from(self.text),
            crate::editor::buffer::PieceBuffer::snapshot,
        )
    }
}

impl State {
    /// The file's server, what it can do, and the languages code in its docs is colored in.
    /// Returns whether the editor had no server before.
    pub fn attach(
        &mut self,
        capabilities: Arc<Capabilities>,
        languages: Arc<Registry>,
        sink: Sink,
    ) -> bool {
        let new = self.server.is_none();
        self.server = Some(Attached {
            capabilities,
            languages,
            sink,
        });
        new
    }

    /// The server stopped: its pop-ups and problems go.
    pub fn detach(&mut self) {
        self.server = None;
        self.inlays.clear();
        self.set_diagnostics(Arc::default());
        self.close_all();
    }

    /// All the problems the server now sees in the file.
    pub fn set_diagnostics(&mut self, diagnostics: Arc<Vec<Diagnostic>>) {
        self.diagnostics = diagnostics;
        self.generation += 1;
    }

    #[cfg(test)]
    pub(crate) fn shared_diagnostics(&self) -> &Arc<Vec<Diagnostic>> {
        &self.diagnostics
    }

    /// Opens the suggestion list at the caret on the next frame ("Trigger Suggest").
    pub fn trigger_suggest(&mut self) {
        if self.completion_options().is_some() {
            self.suggest = Some(Suggest {
                due: f64::NEG_INFINITY,
                trigger: None,
            });
        } else {
            self.path_suggest_due = true;
        }
    }

    /// Whether Cmd+click goes to a definition (the widget then keeps its selection).
    pub fn wants_command_click(&self) -> bool {
        self.server
            .as_ref()
            .is_some_and(|server| server.capabilities.definition)
    }

    pub(crate) fn completion_options(&self) -> Option<&tiny_core::lsp::CompletionOptions> {
        self.server.as_ref()?.capabilities.completion.as_ref()
    }

    pub(crate) fn close_hover(&mut self) {
        self.hover = None;
        self.waiting.hover = None;
    }

    pub(crate) fn close_list(&mut self) {
        self.list = None;
        self.waiting.completion = None;
        self.waiting.resolve = None;
        self.resolve_due = None;
        self.suggest = None;
    }

    pub(crate) fn close_all(&mut self) {
        self.close_hover();
        self.close_list();
        self.signature = None;
        self.waiting.signature = None;
        self.pointer = None;
    }

    /// Queues a request about `text` and returns its number.
    pub(crate) fn ask(&mut self, ask: Ask, text: impl IntoSharedStr) -> u64 {
        self.ask_resolved(ask, text, None)
    }

    pub(crate) fn ask_resolved(
        &mut self,
        ask: Ask,
        text: impl IntoSharedStr,
        buf: Option<&crate::editor::buffer::PieceBuffer>,
    ) -> u64 {
        self.seq += 1;
        let resolved = buf.and_then(|b| ask.resolve_positions(|at| b.char_to_position(at)));
        let text: Arc<str> = match ask {
            Ask::Resolve(_) => Arc::from(""),
            _ => text.into_shared_str(),
        };
        self.outbox.push(Request {
            seq: self.seq,
            text,
            resolved,
            ask,
        });
        self.seq
    }

    /// Follows the editor's scroll position: a scroll closes the hover box.
    pub fn scrolled(&mut self, offset: Vec2) {
        if self.offset.is_some_and(|was| was != offset)
            && !self.hover.as_ref().is_some_and(|open| open.pinned)
        {
            self.close_hover();
            self.pointer = None;
        }
        self.offset = Some(offset);
    }

    /// Cached outline symbols reported by the attached language server.
    pub fn document_symbols(&self) -> &[DocSymbol] {
        &self.doc_symbols
    }

    /// Asks for formatting edits of `text` (revision `revision`); `false` when the server
    /// cannot format (that range).
    pub fn send_format(&mut self, ask: Ask, text: &str, revision: u64) -> bool {
        if !self.send_now(ask, text) {
            return false;
        }
        self.pending_format = Some((self.seq, revision));
        true
    }

    /// Records a format request as [`Self::send_format`] does, without a server.
    #[cfg(test)]
    pub fn expect_format(&mut self, seq: u64, revision: u64) {
        self.pending_format = Some((seq, revision));
    }

    /// The revision a format answer numbered `seq` was asked at; `None` for one superseded.
    pub fn take_format(&mut self, seq: u64) -> Option<u64> {
        let (asked, revision) = self.pending_format?;
        (asked == seq).then(|| {
            self.pending_format = None;
            revision
        })
    }

    /// Sends an immediate LSP request (`References`, `Rename`, `CodeAction`) via the attached sink.
    pub fn send_now(&mut self, ask: Ask, text: &str) -> bool {
        let Some(server) = &self.server else {
            return false;
        };
        let supported = match &ask {
            Ask::References { .. } => server.capabilities.refactor.references,
            Ask::Navigate { target, .. } => server.capabilities.refactor.supports_nav(*target),
            Ask::InlayHints { .. } => server.capabilities.inlay_hint,
            Ask::Rename { .. } => server.capabilities.refactor.rename,
            Ask::CodeAction { .. } => server.capabilities.refactor.code_action,
            Ask::DocumentSymbols => server.capabilities.refactor.document_symbol,
            Ask::Format { range: None, .. } => server.capabilities.refactor.formatting,
            Ask::Format { range: Some(_), .. } => server.capabilities.refactor.range_formatting,
            _ => true,
        };
        if !supported {
            return false;
        }
        let sink = Arc::clone(&server.sink);
        let _ = self.ask(ask, text);
        for req in self.outbox.drain(..) {
            sink(req);
        }
        true
    }

    /// Screen rectangles of all popups drawn on the most recent frame, bottom-to-top.
    #[cfg(test)]
    pub fn popup_rects(&self) -> &[Rect] {
        &self.rects
    }

    /// Screen rectangle of the active caret line on the most recent frame.
    #[cfg(test)]
    pub fn active_line_rect(&self) -> Option<Rect> {
        self.active_line
    }
}
