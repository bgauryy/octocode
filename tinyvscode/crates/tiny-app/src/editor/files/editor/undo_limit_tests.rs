//! Undo where the history cannot record: files over the limit, and editors that were parked
//! with a workspace. In neither case may Undo take back more than the user's last edit.

use std::time::Instant;

use super::*;

fn editor_with(text: &str) -> (tempfile::TempDir, Editor) {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("data.txt");
    std::fs::write(&path, text).unwrap();
    let editor = Editor::open(&path).unwrap();
    (dir, editor)
}

/// The file once lost every edit since it was opened to one Undo, because the history had
/// stopped recording and measured against the text as opened.
#[test]
fn undo_in_a_file_over_the_limit_changes_nothing() {
    let large = "0123456789abcdef\n".repeat((UNDO_MAX_TEXT / 17) + 64);
    assert!(large.len() > UNDO_MAX_TEXT);
    let (_dir, mut editor) = editor_with(&large);
    let now = Instant::now();
    for edit in ["first edit\n", "second edit\n", "third edit\n"] {
        editor.text.push_str(edit);
        editor.typed(now);
    }
    let edited = editor.text.clone();

    assert!(editor.undo_limited());
    assert_eq!(editor.undo(now), None);
    assert_eq!(editor.redo(now), None);
    assert_eq!(
        editor.text, edited,
        "Undo must not revert the edits it never recorded"
    );
}

/// The same file after its workspace was parked and brought back: Undo once emptied it,
/// because the parked history had let go of the text and saw all of it as newly typed.
#[test]
fn a_large_file_keeps_its_text_through_parking_and_undo() {
    let large = "0123456789abcdef\n".repeat((UNDO_MAX_TEXT / 17) + 64);
    let (_dir, mut editor) = editor_with(&large);
    let now = Instant::now();
    editor.text.push_str("an edit\n");
    editor.typed(now);
    let edited = editor.text.clone();

    editor.park_caches();
    editor.unpark_caches();
    assert_eq!(editor.undo(now), None);
    assert_eq!(editor.text, edited);

    // Back under the limit the history records again, from the text as it is then.
    editor.text.truncate(64);
    editor.changed(now);
    let small = editor.text.clone();
    editor.text.push_str("typed\n");
    editor.typed(now);
    assert!(editor.undo(now).is_some());
    assert_eq!(
        editor.text, small,
        "one Undo takes back the last edit, and only that"
    );
}

/// A small file whose text changed while its workspace was parked: the first edit after it
/// comes back is one step, not "the whole file typed".
#[test]
fn a_parked_editor_whose_text_changed_undoes_only_the_next_edit() {
    let (_dir, mut editor) = editor_with("one\ntwo\n");
    let now = Instant::now();
    editor.text.push_str("three\n");
    editor.typed(now);

    editor.park_caches();
    // What a reload from disk does while the workspace is in the background.
    editor.text = String::from("rewritten\nelsewhere\n");
    editor.unpark_caches();

    editor.text.push_str("typed after\n");
    editor.typed(now);
    assert!(editor.undo(now).is_some());
    assert_eq!(editor.text, "rewritten\nelsewhere\n");
    assert_eq!(editor.undo(now), None, "nothing older applies to this text");
    assert_eq!(editor.text, "rewritten\nelsewhere\n");
}
