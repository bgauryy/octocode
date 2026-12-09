//! Accepting a suggestion: its edits in the text as one change, and the caret.

use tiny_core::lsp::{Completion, Insert, Position};

use crate::lsp::text::byte_at;

/// A suggestion being accepted, with where its word starts and where the caret was when the
/// list was asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Accept {
    pub item: Completion,
    pub start: usize,
    pub asked_at: usize,
}

/// The text after accepting a suggestion with the caret at `caret`, and where the caret goes.
///
/// The item's own range is replaced (else the typed word, from its start to the caret), then
/// its additional edits are applied, last first. Positions are the server's, counted in the
/// text it was asked about; characters typed since then (the caret's lead over `asked_at`)
/// move those at or after that place. A position the text no longer has drops its edit; a
/// main edit that does not fit falls back to replacing the word.
pub fn accept(text: &str, accept: &Accept, caret: usize) -> Option<(String, usize)> {
    let total = text.chars().count();
    if caret > total || accept.start > caret {
        return None;
    }
    let typed = caret.saturating_sub(accept.asked_at);
    // `moves`: whether a place exactly where the list was asked for moves with the typing.
    let place = |position: Position, moves: bool| -> Option<usize> {
        let at = tiny_core::lsp::char_index_of(text, position);
        if tiny_core::lsp::position_of(text, at) != position {
            return None;
        }
        let after = at > accept.asked_at || (moves && at == accept.asked_at);
        let at = if after { at + typed } else { at };
        (at <= total).then_some(at)
    };
    let word = |new_text: &str| (accept.start, caret, new_text.to_owned());
    let main = match &accept.item.insert {
        Insert::Text(new_text) => word(new_text),
        Insert::Edit(edit) => match (place(edit.range.start, false), place(edit.range.end, true)) {
            (Some(start), Some(end)) if start <= end && start <= caret => {
                (start, end, edit.new_text.clone())
            }
            _ => word(&edit.new_text),
        },
    };
    let mut edits = vec![main.clone()];
    for edit in &accept.item.additional_edits {
        let (Some(start), Some(end)) =
            (place(edit.range.start, false), place(edit.range.end, false))
        else {
            continue;
        };
        if start > end {
            continue;
        }
        // An edit that overlaps another is left out.
        let overlaps = edits.iter().any(|(from, to, _)| {
            (start < *to && *from < end) || (start == end && start == *from && *from < *to)
        });
        if !overlaps {
            edits.push((start, end, edit.new_text.clone()));
        }
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = text.to_owned();
    for (start, end, new_text) in &edits {
        let (from, to) = (byte_at(&out, *start), byte_at(&out, *end));
        out.replace_range(from..to, new_text);
    }
    // The caret: in the main edit's text, moved by the edits before it.
    let (start, _, new_text) = &main;
    let (mut added, mut removed) = (0usize, 0usize);
    for (from, to, new) in &edits {
        if *to <= *start && (from, to) != (&main.0, &main.1) {
            added += new.chars().count();
            removed += to - from;
        }
    }
    let inside = accept
        .item
        .caret
        .unwrap_or_else(|| new_text.chars().count())
        .min(new_text.chars().count());
    let caret = (start + added).checked_sub(removed)? + inside;
    Some((out, caret))
}
#[cfg(test)]
mod tests {
    use tiny_core::lsp::{Range as LspRange, TextEdit};

    use super::*;

    fn at(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    fn edit(start: Position, end: Position, text: &str) -> TextEdit {
        TextEdit {
            range: LspRange { start, end },
            new_text: text.to_owned(),
        }
    }

    #[test]
    fn accepting_replaces_the_edit_range_applies_additional_edits_and_one_undo_restores() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("main.rs");
        std::fs::write(&path, "fn main() {\n    let m = Ha\n}\n").unwrap();
        let mut editor = crate::editor::files::Editor::open(&path).unwrap();
        // The list was asked for after `Ha` (line 1, column 14); `sh` was typed since.
        editor.text = "fn main() {\n    let m = Hash\n}\n".to_owned();
        editor.typed(std::time::Instant::now());
        let before = editor.text.clone();
        let mut hash_map = Completion::new("HashMap");
        hash_map.insert = Insert::Edit(edit(at(1, 12), at(1, 14), "HashMap::new()"));
        hash_map.caret = Some(13);
        hash_map.additional_edits =
            vec![edit(at(0, 0), at(0, 0), "use std::collections::HashMap;\n")];
        let asked_at = "fn main() {\n    let m = Ha".chars().count();
        let caret = asked_at + 2;
        let chosen = Accept {
            item: hash_map,
            start: asked_at - 2,
            asked_at,
        };
        let (text, new_caret) = accept(&editor.text, &chosen, caret).unwrap();
        assert_eq!(
            text,
            "use std::collections::HashMap;\nfn main() {\n    let m = HashMap::new()\n}\n"
        );
        // The caret is at the snippet's stop, inside `new(…)`, after the import moved it.
        let expected: usize =
            "use std::collections::HashMap;\nfn main() {\n    let m = HashMap::new("
                .chars()
                .count();
        assert_eq!(new_caret, expected);
        editor.text = text;
        editor.changed(std::time::Instant::now());
        assert!(editor.dirty);
        editor.undo(std::time::Instant::now());
        assert_eq!(editor.text, before, "one undo step takes back both edits");
    }

    #[test]
    fn plain_items_replace_the_typed_word_and_bad_edits_fall_back_or_drop() {
        let text = "x.pu";
        let mut push = Completion::new("push");
        // A server range past the text: the typed word is replaced instead.
        push.insert = Insert::Edit(edit(at(0, 2), at(5, 9), "push"));
        push.additional_edits = vec![edit(at(9, 0), at(9, 0), "never")];
        let chosen = Accept {
            item: push,
            start: 2,
            asked_at: 2,
        };
        assert_eq!(accept(text, &chosen, 4), Some(("x.push".to_owned(), 6)));
        let mut plain = Completion::new("pull");
        plain.caret = None;
        let chosen = Accept {
            item: plain,
            start: 2,
            asked_at: 4,
        };
        assert_eq!(accept(text, &chosen, 4), Some(("x.pull".to_owned(), 6)));
        // An empty insert range at the place asked from covers what was typed since.
        let mut insert = Completion::new("pop");
        insert.insert = Insert::Edit(edit(at(0, 2), at(0, 2), "pop"));
        let chosen = Accept {
            item: insert,
            start: 2,
            asked_at: 2,
        };
        assert_eq!(accept(text, &chosen, 4), Some(("x.pop".to_owned(), 5)));
    }

    #[test]
    fn a_snippet_caret_lands_on_its_first_stop() {
        let (snippet, caret) = tiny_core::lsp::features::strip_snippet("push(${1:value})$0");
        let mut item = Completion::new("push");
        item.insert = Insert::Text(snippet);
        item.caret = caret;
        let chosen = Accept {
            item,
            start: 2,
            asked_at: 3,
        };
        let (text, caret) = accept("v.p;", &chosen, 3).unwrap();
        assert_eq!(text, "v.push(value);");
        assert_eq!(caret, "v.push(".chars().count());
    }
}
