//! Sparse `256`-line lexer checkpoint table with incremental line-based invalidation.

use std::sync::Arc;

use crate::editor::buffer::PieceBuffer;
use crate::editor::highlight::{Language, State};

pub(crate) const CHECKPOINT_STRIDE: usize = 256;

/// Sparse `256`-line lexer checkpoint table for large editable buffers.
#[derive(Default)]
pub struct SparseCheckpoints {
    checkpoint_rev: u64,
    lang_ptr: usize,
    /// `states[k]` = lexer [`State`] at `0`-based line `k * CHECKPOINT_STRIDE`, computed lazily up
    /// to the highest viewed checkpoint so opening/typing at line `50k` skips lines `50k..100k`.
    states: Vec<State>,
    /// Cached `(target_line, entering_state)` for the last queried viewport top; remains valid
    /// across edits at `dirty_line >= target_line` (the common typing-in-viewport case).
    last_query: Option<(usize, State)>,
    #[cfg(test)]
    recomputed: u64,
}

impl SparseCheckpoints {
    /// Number of currently cached checkpoints (including checkpoint `0` at line `0`).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "checkpoint retention telemetry and unit tests")
    )]
    pub fn cached_checkpoints_len(&self) -> usize {
        self.states.len()
    }

    /// Total checkpoint entries computed since creation (monotonic, for unit tests).
    #[cfg(test)]
    pub fn recomputed_checkpoints(&self) -> u64 {
        self.recomputed
    }

    /// Incrementally invalidates checkpoints affected by an edit starting at `0`-based `line`
    /// that advanced the buffer to `new_revision`.
    ///
    /// Checkpoints `0..=(line / CHECKPOINT_STRIDE)` depend only on lines strictly before `line`,
    /// so they remain valid and are retained. If an untracked revision gap occurred prior to this
    /// edit, falls back to [`Self::invalidate_all`].
    pub fn invalidate_from_line(&mut self, line: usize, new_revision: u64) {
        if self.lang_ptr == 0 || self.states.is_empty() {
            return;
        }
        if self.checkpoint_rev != new_revision
            && self.checkpoint_rev.wrapping_add(1) != new_revision
        {
            self.invalidate_all();
            return;
        }
        let keep = (line / CHECKPOINT_STRIDE).saturating_add(1);
        self.states.truncate(keep);
        if let Some((cached_line, _)) = self.last_query
            && line < cached_line
        {
            self.last_query = None;
        }
        self.checkpoint_rev = new_revision;
    }

    /// Drops all cached syntax checkpoints after a wholesale buffer replacement (e.g. reload).
    pub fn invalidate_all(&mut self) {
        self.states.truncate(1);
        self.lang_ptr = 0;
        self.last_query = None;
    }

    pub fn state_at_line(
        &mut self,
        buf: &PieceBuffer,
        revision: u64,
        target_line: usize,
        language: Option<&Arc<Language>>,
    ) -> State {
        let Some(lang) = language else {
            return State::Code;
        };
        let ptr = Arc::as_ptr(lang) as usize;
        if self.checkpoint_rev != revision || self.lang_ptr != ptr || self.states.is_empty() {
            self.checkpoint_rev = revision;
            self.lang_ptr = ptr;
            self.states.truncate(1);
            if self.states.is_empty() {
                self.states.push(State::Code);
            }
            self.last_query = None;
        }
        let clamped_target = target_line.min(buf.len_lines());
        if let Some((cached_line, cached_state)) = self.last_query
            && cached_line == clamped_target
        {
            return cached_state;
        }
        let target_cp = clamped_target / CHECKPOINT_STRIDE;
        while self.states.len() <= target_cp {
            let prev_cp = self.states.len() - 1;
            let start_line = prev_cp * CHECKPOINT_STRIDE;
            let end_line = (prev_cp + 1) * CHECKPOINT_STRIDE;
            if end_line > buf.len_lines() {
                break;
            }
            let mut state = self.states[prev_cp];
            let slice = buf.slice_lines(start_line..end_line);
            for raw in slice.text.split('\n') {
                state = lang.line(raw, state).1;
            }
            self.states.push(state);
            #[cfg(test)]
            {
                self.recomputed = self.recomputed.wrapping_add(1);
            }
        }
        let cp = target_cp.min(self.states.len().saturating_sub(1));
        let mut state = self.states[cp];
        let cp_line = cp * CHECKPOINT_STRIDE;
        if cp_line < clamped_target {
            let rem = buf.slice_lines(cp_line..clamped_target);
            for raw in rem.text.split('\n') {
                state = lang.line(raw, state).1;
            }
        }
        self.last_query = Some((clamped_target, state));
        state
    }
}

#[cfg(test)]
#[path = "windowed_edit_tests.rs"]
mod tests;
