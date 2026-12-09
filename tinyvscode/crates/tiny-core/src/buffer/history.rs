//! The undo history of one open file.
//!
//! The history lives in the file's [`crate::editor::files::Editor`], not in the text widget, so it
//! follows the file when tabs move or close around it, and every change counts: typing,
//! a conflict resolved with one click, a plugin's replacement, the file read again from
//! disk. Each step keeps only the text that changed (found by comparing the text before and
//! after), so a long history of a large file stays small; the history as a whole is capped
//! by bytes, dropping its oldest steps.
//!
//! Typing is grouped by word: the characters typed one after another join one step until a
//! word starts after a space or a line break, and so do the characters removed by holding
//! Backspace or Delete. A paste, a replaced selection and every change made by the app is a
//! step of its own.

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

/// The most bytes of changed text one file's history keeps, undo and redo together. The
/// newest step is kept even when it alone is larger.
pub const MAX_BYTES: usize = 4 << 20;

/// One change: at byte `at`, `removed` was replaced by `inserted`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    at: usize,
    removed: String,
    inserted: String,
}

impl Step {
    fn bytes(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }

    /// One character typed, with nothing removed.
    fn is_typed_char(&self) -> bool {
        self.removed.is_empty() && self.inserted.chars().count() == 1
    }

    /// Characters removed, with nothing typed in their place.
    fn is_removal(&self) -> bool {
        self.inserted.is_empty() && !self.removed.is_empty()
    }

    /// Joins `next` into this step when it continues it as typing does. Returns whether it
    /// did.
    fn absorb(&mut self, next: &Step) -> bool {
        if next.is_typed_char() && !self.inserted.is_empty() {
            let continues = next.at == self.at + self.inserted.len();
            // A new word after a space or a line break starts a new step.
            let new_word = self.inserted.ends_with(char::is_whitespace)
                && !next.inserted.starts_with(char::is_whitespace);
            if continues && !new_word {
                self.inserted.push_str(&next.inserted);
                return true;
            }
            return false;
        }
        if next.is_removal() && self.is_removal() {
            // Backspace: the removed text sits just before what this step removed.
            if next.at + next.removed.len() == self.at {
                self.at = next.at;
                self.removed.insert_str(0, &next.removed);
                return true;
            }
            // Delete: it sits where this step removed text.
            if next.at == self.at {
                self.removed.push_str(&next.removed);
                return true;
            }
        }
        false
    }
}

/// The difference between two texts as one step: the longest common start and end are left
/// out, on character boundaries. `None` when they are equal.
fn diff(old: &str, new: &str) -> Option<Step> {
    if old == new {
        return None;
    }
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let room = a.len().min(b.len()) - start;
    let mut end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(room)
        .take_while(|(x, y)| x == y)
        .count();
    while !old.is_char_boundary(a.len() - end) || !new.is_char_boundary(b.len() - end) {
        end -= 1;
    }
    Some(Step {
        at: start,
        removed: old[start..a.len() - end].to_owned(),
        inserted: new[start..b.len() - end].to_owned(),
    })
}

/// The undo and redo steps of one text.
#[derive(Debug, Default)]
pub struct History {
    /// The text as of the last change recorded (empty while parked in `closed_histories`).
    seen: String,
    parked_fingerprint: Option<(usize, u64)>,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    /// Bytes held by both lists.
    bytes: usize,
    /// The newest undo step may still take in more typing.
    open: bool,
}

fn text_fingerprint(text: &str) -> (usize, u64) {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    (text.len(), hasher.finish())
}

impl History {
    pub fn new(text: &str) -> Self {
        Self {
            seen: text.to_owned(),
            ..Self::default()
        }
    }

    /// Records the change from the text last seen to `text` as typing: it joins the newest
    /// step when it continues it.
    pub fn typed(&mut self, text: &str) {
        self.record(text, true);
    }

    /// Records the change from the text last seen to `text` as a step of its own.
    pub fn step(&mut self, text: &str) {
        self.record(text, false);
    }

    fn record(&mut self, text: &str, typing: bool) {
        let _ = self.record_range(text, typing);
    }

    /// Records like [`History::typed`] (`typing`) or [`History::step`], and returns the change as
    /// `(byte offset, bytes removed, bytes inserted)`, so the caller can apply the same change
    /// elsewhere without diffing the text again. `None` when nothing changed.
    pub fn record_range(&mut self, text: &str, typing: bool) -> Option<(usize, usize, usize)> {
        if self.parked_fingerprint.is_some() {
            // Parked: the text last seen was let go, so there is nothing to compare with.
            return None;
        }
        let step = diff(&self.seen, text)?;
        let range = (step.at, step.removed.len(), step.inserted.len());
        self.keep(step, typing);
        Some(range)
    }

    /// The length of the text as of the last change recorded; `None` while parked.
    pub fn seen_len(&self) -> Option<usize> {
        self.parked_fingerprint.is_none().then_some(self.seen.len())
    }

    fn keep(&mut self, step: Step, typing: bool) {
        self.seen.replace_range(
            step.at..step.at + step.removed.len(),
            step.inserted.as_str(),
        );
        self.bytes -= self.redo.drain(..).map(|step| step.bytes()).sum::<usize>();
        if typing
            && self.open
            && let Some(newest) = self.undo.back_mut()
        {
            let before = newest.bytes();
            if newest.absorb(&step) {
                self.bytes = self.bytes - before + newest.bytes();
                return self.trim();
            }
        }
        // A single typed character or removal can be continued; anything larger cannot.
        self.open = typing && (step.is_typed_char() || step.is_removal());
        self.bytes += step.bytes();
        self.undo.push_back(step);
        self.trim();
    }

    /// Drops the oldest steps past [`MAX_BYTES`], keeping the newest.
    fn trim(&mut self) {
        while self.bytes > MAX_BYTES && self.undo.len() > 1 {
            if let Some(oldest) = self.undo.pop_front() {
                self.bytes -= oldest.bytes();
            }
        }
    }

    /// Whether any undo or redo step is recorded.
    pub fn has_steps(&self) -> bool {
        !self.undo.is_empty() || !self.redo.is_empty()
    }

    /// Releases the full-file `seen` buffer when a tab closes, keeping only a compact
    /// fingerprint to verify file identity if reopened.
    pub fn park(&mut self) {
        if self.parked_fingerprint.is_none() {
            self.parked_fingerprint = Some(text_fingerprint(&self.seen));
            self.seen = String::new();
        }
        self.undo.shrink_to_fit();
        self.redo.shrink_to_fit();
    }

    /// Rehydrates a parked history against `current_text` if the file still matches what the
    /// closed tab last saved. Returns whether its steps still apply. When they do not (the
    /// text changed while it was parked) they are dropped and the history starts over from
    /// `current_text`: either way the text last seen is `current_text` afterwards, never an
    /// empty stand-in that the next change would be measured against.
    pub fn unpark(&mut self, current_text: &str) -> bool {
        let applies = match self.parked_fingerprint.take() {
            Some(expected) => expected == text_fingerprint(current_text),
            None => self.seen == current_text,
        };
        if applies {
            current_text.clone_into(&mut self.seen);
        } else {
            self.resync(current_text);
        }
        applies
    }

    /// Starts over from `text`: every step is dropped, since none of them describes how
    /// `text` came to be.
    pub fn resync(&mut self, text: &str) {
        self.parked_fingerprint = None;
        text.clone_into(&mut self.seen);
        self.undo.clear();
        self.redo.clear();
        self.bytes = 0;
        self.open = false;
    }

    pub fn retained_seen_capacity(&self) -> usize {
        self.seen.capacity()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Takes back the newest step. A change of `text` not yet recorded is recorded first, so
    /// it is what goes. Returns where to put the text cursor, in characters.
    pub fn undo(&mut self, text: &mut String) -> Option<usize> {
        if self.parked_fingerprint.is_some() {
            return None;
        }
        self.step(text);
        let step = self.undo.pop_back()?;
        self.open = false;
        let end = step.at + step.inserted.len();
        text.replace_range(step.at..end, &step.removed);
        self.seen.clone_from(text);
        let cursor = text[..step.at + step.removed.len()].chars().count();
        self.redo.push(step);
        Some(cursor)
    }

    /// Does again the step undone last. Returns where to put the text cursor, in characters.
    pub fn redo(&mut self, text: &mut String) -> Option<usize> {
        if self.parked_fingerprint.is_some() {
            return None;
        }
        if self.seen != *text {
            // The text changed since the undo: that change is the newest step now.
            self.step(text);
            return None;
        }
        let step = self.redo.pop()?;
        let end = step.at + step.removed.len();
        text.replace_range(step.at..end, &step.inserted);
        self.seen.clone_from(text);
        let cursor = text[..step.at + step.inserted.len()].chars().count();
        self.undo.push_back(step);
        self.open = false;
        Some(cursor)
    }

    /// The bytes of changed text the history holds.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
