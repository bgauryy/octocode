//! Sparse line-offset and lexer-state checkpoints plus a reusable viewport window cache for [`super::Viewer`].

use std::ops::Range;

use crate::editor::highlight::{Language, State};

/// Lines per sparse checkpoint (`1` `u32` + optional `1` [`State`] per 256 lines).
pub const CHECKPOINT_STRIDE: usize = 256;

/// Sparse line and syntax-state index over an immutable `Viewer` buffer.
#[derive(Debug)]
pub(super) struct SparseLineIndex {
    line_count: usize,
    pub(super) longest: usize,
    /// Byte offset of line `k * CHECKPOINT_STRIDE` for `k in 0..checkpoints.len()`.
    checkpoints: Vec<u32>,
    /// Lexer state at the start of line `k * CHECKPOINT_STRIDE`.
    state_checkpoints: Option<Vec<State>>,
}

impl SparseLineIndex {
    pub(super) fn build(text: &str, language: Option<&Language>) -> Self {
        let bytes = text.as_bytes();
        let len = bytes.len();
        let mut checkpoints = vec![0u32];
        let mut state_checkpoints = language.map(|_| vec![State::Code]);
        let mut state = State::Code;

        let mut line_idx = 0usize;
        let mut line_start = 0usize;
        let mut longest = 0usize;
        let mut pos = 0usize;

        while let Some(rel_nl) = bytes[pos..].iter().position(|&b| b == b'\n') {
            let nl_at = pos + rel_nl;
            let next_start = nl_at + 1;
            longest = longest.max(next_start - line_start);
            if let (Some(lang), Some(_)) = (language, state_checkpoints.as_ref()) {
                let clean = trim_line_end(&text[line_start..next_start]);
                state = lang.line(clean, state).1;
            }
            pos = next_start;
            if next_start == len {
                // Trailing newline terminates the current line rather than starting an extra empty one.
                line_start = next_start;
                break;
            }
            line_idx += 1;
            line_start = next_start;
            if line_idx.is_multiple_of(CHECKPOINT_STRIDE) {
                checkpoints.push(u32::try_from(line_start).unwrap_or(u32::MAX));
                if let Some(states) = &mut state_checkpoints {
                    states.push(state);
                }
            }
        }

        if line_start < len || len == 0 {
            longest = longest.max(len - line_start);
        }
        let line_count = line_idx + 1;

        Self {
            line_count,
            longest,
            checkpoints,
            state_checkpoints,
        }
    }

    pub(super) fn build_state_checkpoints(text: &str, language: &Language) -> Vec<State> {
        let bytes = text.as_bytes();
        let len = bytes.len();
        let mut out = vec![State::Code];
        let mut state = State::Code;
        let mut line_idx = 0usize;
        let mut line_start = 0usize;
        let mut pos = 0usize;

        while let Some(rel_nl) = bytes[pos..].iter().position(|&b| b == b'\n') {
            let next_start = pos + rel_nl + 1;
            let clean = trim_line_end(&text[line_start..next_start]);
            state = language.line(clean, state).1;
            pos = next_start;
            if next_start == len {
                break;
            }
            line_idx += 1;
            line_start = next_start;
            if line_idx.is_multiple_of(CHECKPOINT_STRIDE) {
                out.push(state);
            }
        }
        out
    }

    pub(super) fn set_state_checkpoints(&mut self, states: Option<Vec<State>>) {
        self.state_checkpoints = states;
    }

    pub(super) fn has_states(&self) -> bool {
        self.state_checkpoints.is_some()
    }

    pub(super) fn line_count(&self) -> usize {
        self.line_count
    }

    #[cfg(test)]
    pub(super) fn heap_bytes(&self) -> usize {
        self.checkpoints.capacity() * size_of::<u32>()
            + self
                .state_checkpoints
                .as_ref()
                .map_or(0, |s| s.capacity() * size_of::<State>())
    }

    /// Byte start offset of `line_index`, clamped to `text.len()` if out of bounds.
    pub(super) fn line_byte_start(&self, text: &str, line_index: usize) -> usize {
        if line_index >= self.line_count {
            return text.len();
        }
        let chunk = line_index / CHECKPOINT_STRIDE;
        let steps = line_index % CHECKPOINT_STRIDE;
        let mut pos = self.checkpoints.get(chunk).copied().unwrap_or(0) as usize;
        let bytes = text.as_bytes();
        for _ in 0..steps {
            let Some(rel) = bytes
                .get(pos..)
                .and_then(|s| s.iter().position(|&b| b == b'\n'))
            else {
                return bytes.len();
            };
            pos += rel + 1;
        }
        pos.min(bytes.len())
    }

    /// Line `line_index` without trailing `\r` / `\n`.
    #[cfg(test)]
    pub(super) fn line<'a>(&self, text: &'a str, line_index: usize) -> &'a str {
        let start = self.line_byte_start(text, line_index);
        let rest = &text[start..];
        let raw_end = rest
            .as_bytes()
            .iter()
            .position(|&b| b == b'\n')
            .map_or(rest.len(), |at| at + 1);
        trim_line_end(&rest[..raw_end])
    }

    #[cfg(test)]
    pub(super) fn state_at(
        &self,
        text: &str,
        language: Option<&Language>,
        line_index: usize,
    ) -> State {
        let (Some(lang), Some(states)) = (language, self.state_checkpoints.as_ref()) else {
            return State::Code;
        };
        if line_index >= self.line_count {
            return State::Code;
        }
        let chunk = line_index / CHECKPOINT_STRIDE;
        let steps = line_index % CHECKPOINT_STRIDE;
        let mut pos = self.checkpoints.get(chunk).copied().unwrap_or(0) as usize;
        let mut state = states.get(chunk).copied().unwrap_or_default();
        let bytes = text.as_bytes();
        for _ in 0..steps {
            let Some(rel) = bytes
                .get(pos..)
                .and_then(|s| s.iter().position(|&b| b == b'\n'))
            else {
                break;
            };
            let next_start = pos + rel + 1;
            let clean = trim_line_end(&text[pos..next_start]);
            state = lang.line(clean, state).1;
            pos = next_start;
        }
        state
    }
}

/// Decoded line boundaries and lexer states for the currently visible checkpoint span.
#[derive(Debug, Default)]
pub(super) struct WindowCache {
    start_line: usize,
    end_line: usize,
    with_states: bool,
    /// `bounds[k]` is the byte start of `start_line + k`, with `bounds[count]` as the end byte.
    bounds: Vec<u32>,
    states: Vec<State>,
}

impl WindowCache {
    pub(super) fn invalidate(&mut self) {
        self.start_line = 0;
        self.end_line = 0;
        self.bounds.clear();
        self.states.clear();
    }

    pub(super) fn ensure(
        &mut self,
        index: &SparseLineIndex,
        text: &str,
        language: Option<&Language>,
        range: &Range<usize>,
    ) {
        if range.is_empty() || index.line_count() == 0 {
            return;
        }
        let clamped_end = range.end.min(index.line_count());
        if range.start >= clamped_end {
            return;
        }
        let want_states = language.is_some() && index.has_states();
        if self.start_line <= range.start
            && clamped_end <= self.end_line
            && self.with_states == want_states
            && !self.bounds.is_empty()
        {
            return;
        }

        let start_chunk = range.start / CHECKPOINT_STRIDE;
        let end_chunk = (clamped_end - 1) / CHECKPOINT_STRIDE;
        let win_start = start_chunk * CHECKPOINT_STRIDE;
        let win_end = ((end_chunk + 1) * CHECKPOINT_STRIDE).min(index.line_count());
        let count = win_end - win_start;

        self.bounds.clear();
        self.states.clear();
        self.bounds.reserve(count + 1);
        if want_states {
            self.states.reserve(count);
        }

        let mut pos = index.checkpoints[start_chunk] as usize;
        let mut state = index
            .state_checkpoints
            .as_ref()
            .and_then(|s| s.get(start_chunk).copied())
            .unwrap_or_default();
        let bytes = text.as_bytes();

        for _ in 0..count {
            self.bounds.push(u32::try_from(pos).unwrap_or(u32::MAX));
            if want_states {
                self.states.push(state);
            }
            let next_pos = bytes[pos..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(bytes.len(), |rel| pos + rel + 1);
            if let Some(lang) = language
                && want_states
            {
                let clean = trim_line_end(&text[pos..next_pos]);
                state = lang.line(clean, state).1;
            }
            pos = next_pos;
        }
        self.bounds.push(u32::try_from(pos).unwrap_or(u32::MAX));

        self.start_line = win_start;
        self.end_line = win_end;
        self.with_states = want_states;
    }

    pub(super) fn get<'a>(&self, text: &'a str, line_index: usize) -> (&'a str, State) {
        let local = line_index - self.start_line;
        let start = self.bounds[local] as usize;
        let end = self.bounds[local + 1] as usize;
        let state = self.states.get(local).copied().unwrap_or_default();
        (trim_line_end(&text[start..end]), state)
    }
}

pub(super) fn trim_line_end(raw: &str) -> &str {
    raw.trim_end_matches(['\n', '\r'])
}
