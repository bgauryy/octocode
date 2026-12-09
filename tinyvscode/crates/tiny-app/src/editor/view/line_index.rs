//! Where each line of the editor's text starts and which lexer state it starts in, kept up to
//! date across edits: only the lines an edit could change are lexed again.

use std::sync::Arc;

use super::{Cache, LanguageId};
use crate::editor::highlight::{Language, State};

impl Cache {
    /// The byte offset and the starting lexer state of every line of `text`.
    pub(super) fn ensure_line_index(
        &mut self,
        text: &str,
        text_hash: u64,
        language: Option<&Arc<Language>>,
    ) -> (&[usize], &[State]) {
        let lang_id = LanguageId(language.cloned());
        let known = self
            .line_index
            .as_deref()
            .is_some_and(|(hash, lang, _, _)| *hash == text_hash && *lang == lang_id);
        if !known {
            // The index of the text the galley holds: the text as it was before this edit.
            let before = self.galley.as_deref().and_then(|(key, galley)| {
                let index = self.line_index.as_deref()?;
                (self.galley_contains_source && index.0 == key.text && index.1 == lang_id)
                    .then(|| (galley.text(), &index.2, &index.3))
            });
            let (starts, states) = match before {
                Some((before, starts, states)) => {
                    update(before, text, starts, states, language.map(Arc::as_ref))
                }
                None => build(text, 0, State::Code, language.map(Arc::as_ref), |_, _| None),
            };
            self.line_index = Some(Box::new((text_hash, lang_id, starts, states)));
        }
        self.line_index
            .as_deref()
            .map_or((&[], &[]), |(_, _, st, ss)| (st.as_slice(), ss.as_slice()))
    }
}

/// Lexes `text` from `offset`, a line start in `state`. Before each line, `rest` may hand
/// back the starts and states of every line from there on, already known; lexing then ends.
fn build(
    text: &str,
    mut offset: usize,
    mut state: State,
    language: Option<&Language>,
    mut rest: impl FnMut(usize, State) -> Option<(Vec<usize>, Vec<State>)>,
) -> (Vec<usize>, Vec<State>) {
    let mut starts = Vec::with_capacity(text.len() / 36 + 1);
    let mut states = Vec::with_capacity(starts.capacity());
    // A text with no line at all still has one place to put the caret.
    let empty = text.is_empty();
    for raw in text[offset..].split_inclusive('\n') {
        if let Some((more_starts, more_states)) = rest(offset, state) {
            starts.extend(more_starts);
            states.extend(more_states);
            return (starts, states);
        }
        starts.push(offset);
        states.push(state);
        if let Some(lang) = language {
            let code = raw.strip_suffix('\n').unwrap_or(raw);
            state = lang.line(code, state).1;
        }
        offset += raw.len();
    }
    if empty {
        starts.push(0);
        states.push(State::Code);
    }
    (starts, states)
}

/// The index of `after`, from the index of `before`. Lines before the first changed byte
/// keep their entries. Lexing starts at the line that byte is in and ends at the first line
/// past the change that starts where an old line did, in the state that line started in:
/// from there on the old entries hold, moved by the change in length.
fn update(
    before: &str,
    after: &str,
    old_starts: &[usize],
    old_states: &[State],
    language: Option<&Language>,
) -> (Vec<usize>, Vec<State>) {
    let (old, new) = (before.as_bytes(), after.as_bytes());
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    // The first line the edit touches; every line before it is unchanged.
    let first = old_starts
        .partition_point(|start| *start <= prefix)
        .saturating_sub(1);
    let (Some(&offset), Some(&state)) = (old_starts.get(first), old_states.get(first)) else {
        return build(after, 0, State::Code, language, |_, _| None);
    };
    let tail = new.len() - suffix;
    let (mut starts, mut states) = (old_starts[..first].to_vec(), old_states[..first].to_vec());
    let (more_starts, more_states) = build(after, offset, state, language, |at, state| {
        // Past the change, this line start was `at - (new.len() - old.len())` before it.
        let was = (at >= tail).then(|| at + old.len() - new.len())?;
        let line = old_starts.binary_search(&was).ok()?;
        (old_states[line] == state).then(|| {
            let moved = old_starts[line..]
                .iter()
                .map(|start| start + new.len() - old.len());
            (moved.collect(), old_states[line..].to_vec())
        })
    });
    starts.extend(more_starts);
    states.extend(more_states);
    (starts, states)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "fn main() {\n    let a = 1; /* note */\n    let s = \"text\";\n}\n\n/* a\n   block */\nfn other() -> u32 {\n    // line\n    2\n}\n";

    #[test]
    fn an_updated_index_is_the_index_built_from_scratch() {
        let lang = crate::editor::highlight::builtin_shared(std::path::Path::new("a.rs"));
        let lang = lang.as_deref();
        let source = SOURCE.repeat(40);
        let edits: [(usize, usize, &str); 9] = [
            (0, 0, "// first\n"),
            (30, 0, "x"),
            (30, 1, ""),
            (12, 0, "/* opens a comment that runs on\n"),
            (source.find("/* a").unwrap(), 2, ""),
            (source.find("block */").unwrap() + 6, 2, ""),
            (source.len() / 2, 40, "\n\n\n"),
            (source.len(), 0, "fn last() {}"),
            (source.len() - 1, 1, ""),
        ];
        for (at, removed, added) in edits {
            let mut after = source.clone();
            after.replace_range(at..at + removed, added);
            let (starts, states) = build(&source, 0, State::Code, lang, |_, _| None);
            let wanted = build(&after, 0, State::Code, lang, |_, _| None);
            let updated = update(&source, &after, &starts, &states, lang);
            assert!(updated == wanted, "edit at {at}: -{removed} +{added:?}");
            // And back again, from the edited text's index.
            let back = build(&source, 0, State::Code, lang, |_, _| None);
            let undone = update(&after, &source, &wanted.0, &wanted.1, lang);
            assert!(
                undone == back,
                "undoing the edit at {at}: -{removed} +{added:?}"
            );
        }
    }

    #[test]
    fn a_keystroke_lexes_one_line_not_the_file() {
        let lang = crate::editor::highlight::builtin_shared(std::path::Path::new("a.rs"));
        let source = SOURCE.repeat(200);
        let (starts, states) = build(&source, 0, State::Code, lang.as_deref(), |_, _| None);
        let mut after = source.clone();
        let at = source.len() / 2;
        after.insert(at, 'x');
        // Count the lines lexed by counting how often `build` asks whether it may stop.
        let mut asked = 0;
        let first = starts.partition_point(|start| *start <= at) - 1;
        build(
            &after,
            starts[first],
            states[first],
            lang.as_deref(),
            |line, state| {
                asked += 1;
                let was = (line > at).then(|| line - 1)?;
                let old = starts.binary_search(&was).ok()?;
                (states[old] == state).then(|| (Vec::new(), Vec::new()))
            },
        );
        assert_eq!(asked, 2, "the edited line, then the first line after it");
    }
}
