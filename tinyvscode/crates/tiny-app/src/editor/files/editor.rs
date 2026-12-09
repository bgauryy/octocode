//! An open text file: its edits, undo, and saving that never writes over a change on disk.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use super::MAX_EDITOR_BYTES;
use super::save::{Stamp, gone, stamp, write_file};
use crate::editor::buffer::PieceBuffer;
use crate::editor::highlight::Language;
use crate::editor::history::History;

const MAX_PENDING_DELTAS: usize = 64;
/// The largest text whose edits the undo history records. Recording compares the whole text
/// with a copy of it on every edit; above this, typing would pay for that on each key.
const UNDO_MAX_TEXT: usize = 1 << 20;

/// An open text file.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent facts about the file on disk; the views read each by name"
)]
pub struct Editor {
    pub path: PathBuf,
    pub text: String,
    /// Chunked piece buffer for `O(groups)` line/char/UTF-16 indexing and viewport windowing.
    pub buf: PieceBuffer,
    /// Incremental UTF-16 `EditDelta`s accumulated since the last LSP sync.
    pub pending_deltas: Vec<tiny_core::lsp::EditDelta>,
    /// The text holds edits not yet on disk: a save is pending, or failed.
    pub dirty: bool,
    /// The file on disk as seen at the last open, reload or save.
    stamp: Option<Stamp>,
    /// An explicit save was refused because the file changed on disk; the next one
    /// overwrites it.
    overwrite: bool,
    /// The file changed on disk under unsaved edits: they are not saved until the user
    /// chooses between them and the file on disk.
    pub disk_changed: bool,
    /// The file is gone from disk since it was read. Its text stays and its tab says so;
    /// saving after a pause waits, and only a save the user asks for writes it again.
    pub deleted: bool,
    /// Why the last save failed, until one succeeds.
    pub save_error: Option<String>,
    /// When the newest unsaved edit was made; saving after a pause counts from it. `None`
    /// when nothing waits for that save (no edits, or the last try failed).
    edited_at: Option<Instant>,
    /// Undo and redo of the text, kept as long as the tab.
    pub history: History,
    /// Tells this editor's text widget and scroll position apart from every other tab's,
    /// however tabs move.
    pub id: u64,
    /// A line (1-based) to bring to the top of the view on the next frame.
    pub scroll_to_line: Option<u32>,
    /// What the editor view keeps between frames (the laid-out, colored text).
    pub view: crate::editor::view::Cache,
    /// Where the text cursor is, as a count of characters from the start; `None` until the
    /// editor has had the keyboard.
    pub cursor: Option<usize>,
    /// Monotonic edit counter incremented on every user edit, plugin edit, undo/redo, or disk reload.
    pub revision: u64,
    /// The language the text is colored in: chosen when the file opens and again when the
    /// plugins load (`App::languages`).
    pub language: Option<Arc<Language>>,
    /// A save after a pause is writing on a worker.
    saving: bool,
    /// The undo history's copy of the text is the text as of the last edit, so an edit can be
    /// found by one diff ([`Editor::record_edit`]).
    history_current: bool,
    /// The newest revision written to disk, shared with background saves so an older write
    /// never lands after a newer one.
    save_gate: Arc<std::sync::Mutex<Option<u64>>>,
}

/// A new number for each editor, so that its widget state is its own.
fn next_editor_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Reads a text file for editing: up to [`MAX_EDITOR_BYTES`], UTF-8.
fn read_text(path: &Path) -> Result<String> {
    let size = std::fs::metadata(path)
        .with_context(|| format!("could not read {}", path.display()))?
        .len();
    if size > MAX_EDITOR_BYTES {
        bail!(
            "{} is {} KiB; files over {} KiB open read-only",
            path.display(),
            size / 1024,
            MAX_EDITOR_BYTES / 1024
        );
    }
    let bytes =
        std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("{} is not UTF-8 text", path.display()))
}

impl Editor {
    pub fn open(path: &Path) -> Result<Self> {
        let stamp = stamp(path);
        let text = read_text(path)?;
        let buf = PieceBuffer::from_text(&text);
        Ok(Self {
            path: path.to_owned(),
            history: History::new(&text),
            text,
            buf,
            pending_deltas: Vec::new(),
            dirty: false,
            stamp,
            overwrite: false,
            disk_changed: false,
            deleted: false,
            save_error: None,
            edited_at: None,
            id: next_editor_id(),
            scroll_to_line: None,
            view: crate::editor::view::Cache::default(),
            cursor: None,
            revision: 0,
            language: crate::editor::highlight::builtin_shared(path),
            saving: false,
            history_current: true,
            save_gate: Arc::default(),
        })
    }

    /// Applies a direct `[range.start .. range.end)` byte replacement in `O(touched_chunks)` on
    /// `self.buf` and records its [`tiny_core::lsp::EditDelta`] without scanning the whole buffer.
    pub fn apply_byte_edit(
        &mut self,
        range: std::ops::Range<usize>,
        replacement: &str,
        now: Instant,
    ) -> tiny_core::lsp::EditDelta {
        let delta = self.buf.replace_bytes(range.clone(), replacement);
        self.text.replace_range(range, replacement);
        self.push_delta(delta.clone());
        // Skip whole-file `History` snapshots above the limit so multi-megabyte typing stays
        // `< 1 ms`.
        self.history_current = self.text.len() <= UNDO_MAX_TEXT;
        if self.history_current {
            self.history.typed(&self.text);
        }
        self.edited_at_line(now, Some(delta.range.start.line as usize));
        delta
    }

    /// Drains accumulated incremental [`tiny_core::lsp::EditDelta`]s for `LspJob::SyncDelta`.
    pub fn take_lsp_deltas(&mut self) -> Vec<tiny_core::lsp::EditDelta> {
        std::mem::take(&mut self.pending_deltas)
    }

    fn push_delta(&mut self, delta: tiny_core::lsp::EditDelta) {
        if self.pending_deltas.len() < MAX_PENDING_DELTAS {
            self.pending_deltas.push(delta);
        } else {
            self.pending_deltas.clear();
        }
    }

    fn sync_piece_buffer(&mut self) -> Option<usize> {
        let delta = self.buf.sync_from_text(&self.text)?;
        let dirty_line = delta.range.start.line as usize;
        self.push_delta(delta);
        Some(dirty_line)
    }

    /// The text was typed into: recorded for undo (joined by word) and saved after a pause.
    pub fn typed(&mut self, now: Instant) {
        let dirty_line = self.record_edit(true);
        self.edited_at_line(now, dirty_line);
    }

    /// The app changed the text (a conflict resolved, a plugin's result): one undo step.
    pub fn changed(&mut self, now: Instant) {
        let dirty_line = self.record_edit(false);
        self.edited_at_line(now, dirty_line);
    }

    /// Brings the undo history and the line index up to the text after an edit, with one diff:
    /// the history's copy of the previous text finds the change, and the line index takes that
    /// range. When the history is not current (skipped above `1 MiB`, parked) the line index
    /// diffs on its own. The changed line, for the language server's delta.
    fn record_edit(&mut self, typing: bool) -> Option<usize> {
        let small = self.text.len() <= UNDO_MAX_TEXT;
        if small && self.history_current && self.history.seen_len() == Some(self.buf.len_bytes()) {
            let (at, removed, inserted) = self.history.record_range(&self.text, typing)?;
            let delta = self
                .buf
                .replace_bytes(at..at + removed, &self.text[at..at + inserted]);
            let line = delta.range.start.line as usize;
            self.push_delta(delta);
            return Some(line);
        }
        let dirty_line = self.sync_piece_buffer();
        if small {
            let _ = self.history.record_range(&self.text, typing);
        }
        self.history_current = small;
        dirty_line
    }

    fn edited_at_line(&mut self, now: Instant, dirty_line: Option<usize>) {
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
        self.edited_at = Some(now);
        let line = dirty_line.unwrap_or_else(|| self.buf.len_lines());
        self.view
            .sparse_checkpoints
            .invalidate_from_line(line, self.revision);
    }

    /// Releases transient view/undo caches when parking a workspace in RAM.
    pub fn park_caches(&mut self) {
        self.history.park();
        self.history_current = false;
        self.view.park();
    }

    /// Rehydrates undo `seen` state when a parked workspace returns to the foreground. A file
    /// of any size: a history left parked has no text to measure the next change against.
    pub fn unpark_caches(&mut self) {
        let applies = self.history.unpark(&self.text);
        self.history_current = applies && self.text.len() <= UNDO_MAX_TEXT;
    }

    /// Whether the file is too large for its edits to be recorded: Undo and Redo then do
    /// nothing, since the only step the history could make is "everything since it last
    /// looked", and taking that back would throw away far more than the last edit.
    pub fn undo_limited(&self) -> bool {
        self.text.len() > UNDO_MAX_TEXT
    }

    /// Takes back the newest change; returns where the text cursor goes, in characters.
    pub fn undo(&mut self, now: Instant) -> Option<usize> {
        if self.undo_limited() {
            return None;
        }
        let cursor = self.history.undo(&mut self.text)?;
        let dirty_line = self.sync_piece_buffer();
        self.edited_at_line(now, dirty_line);
        Some(cursor)
    }

    /// Does the change undone last again; returns where the text cursor goes.
    pub fn redo(&mut self, now: Instant) -> Option<usize> {
        if self.undo_limited() {
            return None;
        }
        let cursor = self.history.redo(&mut self.text)?;
        let dirty_line = self.sync_piece_buffer();
        self.edited_at_line(now, dirty_line);
        Some(cursor)
    }

    /// How long until the edits are due to be saved after `delay` without typing: zero when
    /// due now, `None` when no save waits (nothing unsaved, the last try failed, or the file
    /// changed on disk and the user has to choose).
    pub fn save_due_in(&self, now: Instant, delay: Duration) -> Option<Duration> {
        if !self.dirty || self.disk_changed || self.deleted {
            return None;
        }
        let edited = self.edited_at?;
        Some(delay.saturating_sub(now.saturating_duration_since(edited)))
    }

    /// Writes the text. A file that changed on disk since it was read is not overwritten:
    /// that is an error, and the edits stay. With `explicit` (the user asked to save) the
    /// first such save says so and the next one overwrites.
    pub fn save(&mut self, explicit: bool) -> Result<()> {
        // A deleted file is written again only when the user asks: a save after a pause,
        // on leaving the tab or on closing would bring back what was deleted on purpose.
        self.deleted = gone(&self.path);
        if self.deleted && !explicit {
            return Err(self.failed(anyhow::anyhow!(
                "{} was deleted on disk; save it to write it again",
                self.path.display()
            )));
        }
        if !self.deleted && self.changed_on_disk() {
            let overwrite = explicit && std::mem::replace(&mut self.overwrite, true);
            if !overwrite {
                self.disk_changed = true;
                return Err(self.failed(anyhow::anyhow!(
                    "{} changed on disk since it was read; your edits are kept and not saved",
                    self.path.display()
                )));
            }
        }
        let gate = Arc::clone(&self.save_gate);
        let mut written = gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(err) = write_file(&self.path, self.text.as_bytes()) {
            return Err(self.failed(err));
        }
        *written = Some(self.revision);
        drop(written);
        self.dirty = false;
        self.overwrite = false;
        self.disk_changed = false;
        self.deleted = false;
        self.save_error = None;
        self.edited_at = None;
        self.stamp = stamp(&self.path);
        Ok(())
    }

    /// Notes a failed save: it is not tried again after a pause until the next edit.
    fn failed(&mut self, err: anyhow::Error) -> anyhow::Error {
        self.save_error = Some(format!("{err:#}"));
        self.edited_at = None;
        err
    }

    /// Saves over a file that changed on disk: the user chose their edits.
    pub fn keep_mine(&mut self) -> Result<()> {
        self.overwrite = true;
        self.save(true)
    }

    /// Adopts `dest` after `write_file(dest, ...)` succeeded (`Save As…`), refreshing its disk
    /// stamp, syntax language, and clean state without comparing against the previous path's stamp.
    pub fn adopt_saved_path(&mut self, dest: PathBuf) {
        self.language = crate::editor::highlight::builtin_shared(&dest);
        self.stamp = stamp(&dest);
        self.path = dest;
        self.dirty = false;
        self.overwrite = false;
        self.disk_changed = false;
        self.deleted = false;
        self.save_error = None;
        self.edited_at = None;
    }

    /// Takes the file as it is on disk in place of the edits, as one undo step.
    pub fn reload(&mut self) -> Result<()> {
        let stamp = stamp(&self.path);
        let text = read_text(&self.path)?;
        self.take_disk_text(text, stamp);
        Ok(())
    }

    /// Takes `text`, read from disk with `stamp`, in place of the edits, as one undo step.
    fn take_disk_text(&mut self, text: String, stamp: Option<Stamp>) {
        self.buf = PieceBuffer::from_text(&text);
        self.pending_deltas.clear();
        self.text = text;
        self.history_current = self.text.len() <= UNDO_MAX_TEXT;
        if self.history_current {
            self.history.step(&self.text);
        }
        self.revision = self.revision.wrapping_add(1);
        self.view.sparse_checkpoints.invalidate_all();
        self.stamp = stamp;
        self.dirty = false;
        self.overwrite = false;
        self.disk_changed = false;
        self.save_error = None;
        self.edited_at = None;
    }

    fn changed_on_disk(&self) -> bool {
        stamp(&self.path) != self.stamp
    }

    /// Follows the file on disk: a clean editor takes its new content (one undo step, so
    /// it can be taken back); one with unsaved edits keeps them and notes the change, so
    /// they are not saved over it.
    pub fn reload_if_changed(&mut self) {
        // A deleted file keeps its text; once it is back, it is compared as any other.
        self.deleted = gone(&self.path);
        if self.deleted || !self.changed_on_disk() {
            return;
        }
        if self.dirty {
            self.disk_changed = true;
            return;
        }
        // A file that grew past the editing limit or stopped being text stays as it was; the
        // next save asks before writing it.
        let _ = self.reload();
    }
}

mod background_save;
mod disk;
mod draft;
pub use disk::{DiskCheck, DiskSeen};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod undo_limit_tests;
