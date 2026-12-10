//! `@` at the start of a word: workspace files ranked by the Quick Open matcher, opened or
//! not. Taking one writes `@path` into the draft; sending resolves it as a file reference.
use egui::{Context, Id, Response};

use super::picker::{self, Row};
use crate::editor::files::best_matches;

/// How many ranked files the virtualized list holds.
const RANKED: usize = 200;

/// The `@word` before the caret: where it starts (in chars) and the query after `@`.
pub(super) fn token(draft: &str, caret: usize) -> Option<(usize, String)> {
    let before: Vec<char> = draft.chars().take(caret).collect();
    let start = before
        .iter()
        .rposition(|c| c.is_whitespace())
        .map_or(0, |space| space + 1);
    let word: String = before[start..].iter().collect();
    let query = word.strip_prefix('@')?;
    (!query.contains(['"', '@'])).then(|| (start, query.to_owned()))
}

/// How a workspace path is written in a draft: quoted when it holds a space.
pub(crate) fn reference(label: &str) -> String {
    if label.contains(char::is_whitespace) {
        format!("@{label:?}")
    } else {
        format!("@{label}")
    }
}

/// Replaces the `@word` that starts at `start` and ends at `caret` with a reference to
/// `label` and a space. Returns the caret after it.
pub(super) fn insert(draft: &mut String, start: usize, caret: usize, label: &str) -> usize {
    let chars: Vec<char> = draft.chars().collect();
    let inserted = format!("{} ", reference(label));
    let caret_after = start + inserted.chars().count();
    let rest: String = chars[caret.min(chars.len())..].iter().collect();
    let head: String = chars[..start].iter().collect();
    *draft = format!("{head}{inserted}{}", rest.trim_start_matches(' '));
    caret_after
}

/// The caret of the draft's text field, in chars.
pub(super) fn caret(ctx: &Context, input: Id, draft: &str) -> usize {
    egui::text_edit::TextEditState::load(ctx, input)
        .and_then(|state| state.cursor.char_range())
        .map_or_else(|| draft.chars().count(), |range| range.primary.index.into())
}

/// Moves the caret to `index` and keeps the field focused.
pub(super) fn set_caret(ctx: &Context, input: Id, index: usize) {
    let mut edit = egui::text_edit::TextEditState::load(ctx, input).unwrap_or_default();
    edit.cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(index),
        )));
    edit.store(ctx, input);
    ctx.memory_mut(|memory| memory.request_focus(input));
}

fn ranked<'a>(files: &'a [String], query: &str) -> Vec<&'a str> {
    best_matches(query, files.iter().map(String::as_str), RANKED)
}

fn list_id(input: Id) -> Id {
    input.with("file-list")
}

/// The open `@` list's token, when the caret is in one.
pub(super) fn active(ctx: &Context, input: Id, draft: &str) -> Option<(usize, String)> {
    token(draft, caret(ctx, input, draft))
}

/// Takes the highlighted file on Enter or Tab. Returns whether the list is open.
pub(super) fn keys(ctx: &Context, input: Id, draft: &mut String, files: &[String]) -> bool {
    let at = caret(ctx, input, draft);
    let Some((start, query)) = token(draft, at) else {
        return false;
    };
    let found = ranked(files, &query);
    let id = list_id(input);
    if let Some(row) = picker::keys(ctx, id, &query, found.len(), true) {
        let label = found[row].to_owned();
        let caret = insert(draft, start, at, &label);
        set_caret(ctx, input, caret);
    }
    !found.is_empty() && !picker::dismissed(ctx, id, &query)
}

/// Draws the `@` list. `files` is `None` until the workspace's file list has arrived.
pub(super) fn show(input: &Response, draft: &mut String, files: Option<&[String]>) {
    let ctx = &input.ctx;
    let at = caret(ctx, input.id, draft);
    let Some((start, query)) = token(draft, at) else {
        return;
    };
    if !input.has_focus() {
        return;
    }
    let found = files.map(|files| ranked(files, &query)).unwrap_or_default();
    let rows: Vec<Row> = found
        .iter()
        .map(|path| {
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
            Row {
                title: name.to_owned(),
                detail: dir.to_owned(),
            }
        })
        .collect();
    let shown = files.is_some().then_some(rows.as_slice());
    if let Some(row) = picker::show(
        input,
        list_id(input.id),
        &query,
        shown,
        "No matching workspace files",
    ) {
        let label = found[row].to_owned();
        let caret = insert(draft, start, at, &label);
        set_caret(ctx, input.id, caret);
    }
}

#[cfg(test)]
mod tests {
    use super::{insert, keys, reference, set_caret, token};
    use egui::{Context, Event, Id, Key, Modifiers};

    fn press(ctx: &Context, input: Id, draft: &mut String, files: &[String], key: Key) -> bool {
        let raw = egui::RawInput {
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let mut sent = false;
        ctx.run_ui(raw, |ui| {
            let lists = super::super::skill_picker::Slash {
                direct: false,
                sessions: false,
                workspace: std::path::Path::new("/fixture"),
                personal: std::path::Path::new("/fixture-home"),
            };
            sent = super::super::keys::submit(ui.ctx(), input, draft, Some((&lists, files)));
        })
        .textures_delta
        .clear();
        sent
    }

    #[test]
    fn enter_in_an_open_at_list_takes_the_file_instead_of_sending() {
        let ctx = Context::default();
        let input = Id::unique("at-draft");
        let files = ["README.md".to_owned(), "src/main.rs".to_owned()];
        let mut draft = "fix @mai".to_owned();
        set_caret(&ctx, input, 8);
        assert!(!press(&ctx, input, &mut draft, &files, Key::Enter));
        assert_eq!(draft, "fix @src/main.rs ");
        assert!(
            press(&ctx, input, &mut draft, &files, Key::Enter),
            "no list: Enter sends"
        );
        let mut draft = "fix @zzz".to_owned();
        set_caret(&ctx, input, 8);
        assert!(
            press(&ctx, input, &mut draft, &files, Key::Enter),
            "nothing matches"
        );
        let _ = keys;
    }

    #[test]
    fn an_at_word_before_the_caret_is_the_query_and_taking_a_file_replaces_it() {
        assert_eq!(token("see @src/ma", 11), Some((4, "src/ma".into())));
        assert_eq!(token("@", 1), Some((0, String::new())));
        assert_eq!(
            token("mail me@host", 12),
            None,
            "only at the start of a word"
        );
        assert_eq!(token("see @src now", 12), None, "the caret left the word");
        let mut draft = "see @ma and more".to_owned();
        let caret = insert(&mut draft, 4, 7, "src/main.rs");
        assert_eq!(draft, "see @src/main.rs and more");
        assert_eq!(caret, 17);
        assert_eq!(reference("design notes.md"), "@\"design notes.md\"");
    }
}
