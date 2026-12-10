//! `@` at the start of a word: workspace files ranked by the Quick Open matcher, opened or
//! not, each with its kind's icon and the typed letters marked. Taking one writes `@path`
//! into the draft; sending resolves it as a file reference.
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use egui::{Context, Id, Response, Ui};

use super::picker::{self, Look, Row};

mod ranking;
use crate::editor::files::ranked_matches;
use crate::shell::overlay::marks;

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

/// The best files for one query: where each is in the file list, and its row.
#[derive(Debug, Default)]
struct Ranked {
    found: Vec<usize>,
    rows: Vec<Row>,
}

/// Builds the indices and their painted rows together against one immutable snapshot.
fn rank(files: &[String], query: &str) -> Ranked {
    let matches = ranked_matches(query, files.iter().map(String::as_str), RANKED);
    let rows = matches
        .iter()
        .map(|(_, path)| file_row(query, path))
        .collect();
    Ranked {
        found: matches.into_iter().map(|(index, _)| index).collect(),
        rows,
    }
}

/// A file's row: its name, its folder dimmed after it, the typed letters marked in each.
fn file_row(query: &str, path: &str) -> Row {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let name_at = path.len() - name.len();
    let mut row = Row {
        icon: Some(tiny_ui::file_icons::file_icon(Path::new(path))),
        title: name.to_owned(),
        detail: folder.to_owned(),
        ..Row::default()
    };
    for mark in marks(query, path) {
        let in_folder = mark.start..mark.end.min(folder.len());
        if !in_folder.is_empty() {
            row.detail_marks.push(in_folder);
        }
        let in_name: Range<usize> = mark.start.max(name_at)..mark.end;
        if !in_name.is_empty() {
            row.marks
                .push(in_name.start - name_at..in_name.end - name_at);
        }
    }
    row
}

fn list_id(input: Id) -> Id {
    input.with("file-list")
}

/// The open `@` list's token, when the caret is in one.
pub(super) fn active(ctx: &Context, input: Id, draft: &str) -> Option<(usize, String)> {
    token(draft, caret(ctx, input, draft))
}

/// Takes the highlighted file on Enter or Tab. Returns whether the list is open.
pub(super) fn keys(ctx: &Context, input: Id, draft: &mut String, files: &Arc<[String]>) -> bool {
    let at = caret(ctx, input, draft);
    let Some((start, query)) = token(draft, at) else {
        return false;
    };
    let id = list_id(input);
    if picker::dismissed(ctx, id, &query) {
        return false;
    }
    let Some(ranked) = ranking::lookup(ctx, files, &query) else {
        return picker::loading_keys(ctx, id, &query);
    };
    let found = &ranked.found;
    if let Some(label) = picker::keys(ctx, id, &query, found.len(), true)
        .and_then(|row| files.get(found[row]))
        .cloned()
    {
        let caret = insert(draft, start, at, &label);
        set_caret(ctx, input, caret);
    }
    !found.is_empty() && !picker::dismissed(ctx, id, &query)
}

/// Draws the `@` list. `files` is `None` until the workspace's file list has arrived.
pub(super) fn show(
    ui: &Ui,
    input: &Response,
    look: &Look,
    draft: &mut String,
    files: Option<&Arc<[String]>>,
) {
    let ctx = &input.ctx;
    let at = caret(ctx, input.id, draft);
    let Some((start, query)) = token(draft, at) else {
        return;
    };
    if !input.has_focus() {
        return;
    }
    if picker::dismissed(ctx, list_id(input.id), &query) {
        return;
    }
    let ranked = files.and_then(|files| ranking::lookup(ctx, files, &query));
    let list = picker::List {
        id: list_id(input.id),
        query: &query,
        rows: ranked.as_deref().map(|ranked| ranked.rows.as_slice()),
        empty: "No matching workspace files",
    };
    let picked = picker::show(ui, input, look, &list).and_then(|row| {
        let index = *ranked.as_deref()?.found.get(row)?;
        files?.get(index).cloned()
    });
    if let Some(label) = picked {
        let caret = insert(draft, start, at, &label);
        set_caret(ctx, input.id, caret);
    }
}

#[cfg(test)]
mod tests {
    use super::{file_row, insert, keys, reference, set_caret, token};
    use egui::{Context, Event, Id, Key, Modifiers};

    fn press(
        ctx: &Context,
        input: Id,
        draft: &mut String,
        files: &std::sync::Arc<[String]>,
        key: Key,
    ) -> bool {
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
            sent = super::super::keys::submit(
                ui.ctx(),
                input,
                draft,
                Some((&lists, files)),
                (true, false),
            ) == super::super::keys::Asked::Send;
        })
        .textures_delta
        .clear();
        sent
    }

    #[test]
    fn enter_in_an_open_at_list_takes_the_file_instead_of_sending() {
        let ctx = Context::default();
        let input = Id::unique("at-draft");
        let files = ["README.md".to_owned(), "src/main.rs".to_owned()].into();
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

    #[test]
    fn a_file_row_marks_the_typed_letters_in_its_name_and_its_folder() {
        let row = file_row("app", "src/app.rs");
        assert_eq!((row.title.as_str(), row.detail.as_str()), ("app.rs", "src"));
        assert_eq!(row.marks, [std::ops::Range { start: 0, end: 3 }]);
        assert!(row.detail_marks.is_empty(), "the name holds the match");
        assert_eq!(
            row.icon,
            Some(tiny_ui::file_icons::file_icon("a.rs".as_ref()))
        );
        // A match across the slash is split between the folder and the name.
        let row = file_row("c/ma", "src/main.rs");
        assert_eq!(row.detail_marks, [std::ops::Range { start: 2, end: 3 }]);
        assert_eq!(row.marks, [std::ops::Range { start: 0, end: 2 }]);
        let row = file_row("", "README.md");
        assert!(row.marks.is_empty() && row.detail.is_empty());
    }
}
