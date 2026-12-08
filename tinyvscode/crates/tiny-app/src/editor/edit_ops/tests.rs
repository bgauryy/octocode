use std::fmt::Write as _;

use eframe::egui::{self, Context};

use super::{Block, Env, Op, Sel, apply};
use crate::editor::files::Editor;
use crate::editor::indent::Indent;
use crate::editor::view::{select, show};

fn env(indent: Indent) -> Env<'static> {
    Env {
        indent,
        line_comment: Some("//"),
        block_comment: Some(("/*", "*/")),
        colon_opens: false,
        quotes: &['"', '\''],
        lone_single_quote: false,
    }
}

/// `op` on the whole `text` (no text after it) with `sel`; the new text and selection.
fn run(text: &str, sel: Sel, op: Op) -> Option<(String, Sel)> {
    let (after, sel) = apply(&Block::parse(text, false), sel, &env(Indent::Spaces(4)), op)?;
    Some((after.text(), sel))
}

fn range(anchor: usize, head: usize) -> Sel {
    Sel { anchor, head }
}

#[test]
fn tab_indents_whole_selected_lines_and_shift_tab_takes_it_back() {
    let text = "a\nb\n\nc\nd";
    // Lines `b` through `c`, from the start of `b` to the start of `d`.
    let (indented, sel) = run(text, range(2, 7), Op::Indent).unwrap();
    assert_eq!(indented, "a\n    b\n\n    c\nd");
    assert_eq!(
        sel,
        range(2, 15),
        "the selection still covers the same whole lines"
    );
    let (back, _) = run(&indented, sel, Op::Outdent).unwrap();
    assert_eq!(back, text);
    // No selection: one level at the caret, never a tab character in a space-indented file.
    assert_eq!(
        run("ab", Sel::caret(1), Op::Indent).unwrap(),
        ("a    b".to_owned(), Sel::caret(5))
    );
    // Nothing to outdent changes nothing.
    assert_eq!(run("ab", Sel::caret(1), Op::Outdent), None);
}

#[test]
fn tabs_files_indent_with_a_tab() {
    let block = Block::parse("x\ny", false);
    let (after, _) = apply(&block, range(0, 3), &env(Indent::Tabs), Op::Indent).unwrap();
    assert_eq!(after.text(), "\tx\n\ty");
}

#[test]
fn enter_keeps_the_indent_and_opens_a_bracket_pair() {
    assert_eq!(
        run("    let x = 1;", Sel::caret(14), Op::Newline).unwrap(),
        ("    let x = 1;\n    ".to_owned(), Sel::caret(19))
    );
    // Between `{` and `}`: the caret goes one level deeper, the closer to its own line.
    let (text, sel) = run("    fn a() {}", Sel::caret(12), Op::Newline).unwrap();
    assert_eq!(text, "    fn a() {\n        \n    }");
    assert_eq!(sel, Sel::caret(21));
    // A CRLF file keeps CRLF.
    assert_eq!(
        run("a\r\nb", Sel::caret(1), Op::Newline).unwrap().0,
        "a\r\n\r\nb"
    );
}

#[test]
fn a_colon_opens_a_block_only_where_the_language_says_so() {
    let mut python = env(Indent::Spaces(4));
    python.colon_opens = true;
    let block = Block::parse("if x:", false);
    let (after, _) = apply(&block, Sel::caret(5), &python, Op::Newline).unwrap();
    assert_eq!(after.text(), "if x:\n    ");
    assert_eq!(run("a:", Sel::caret(2), Op::Newline).unwrap().0, "a:\n");
}

#[test]
fn line_comments_go_at_the_shallowest_indent_and_come_off_byte_for_byte() {
    let text = "    a();\n        b();\n";
    let (commented, sel) = run(text, range(0, 21), Op::ToggleLineComment).unwrap();
    assert_eq!(commented, "    // a();\n    //     b();\n");
    let (back, _) = run(&commented, sel, Op::ToggleLineComment).unwrap();
    assert_eq!(back, text);
    // The caret moves past the inserted marker.
    assert_eq!(
        run("x", Sel::caret(0), Op::ToggleLineComment).unwrap(),
        ("// x".to_owned(), Sel::caret(3))
    );
}

#[test]
fn block_comments_wrap_and_unwrap_the_selection() {
    let (wrapped, sel) = run("a b c", range(2, 3), Op::ToggleBlockComment).unwrap();
    assert_eq!(wrapped, "a /* b */ c");
    assert_eq!(
        run(&wrapped, sel, Op::ToggleBlockComment).unwrap().0,
        "a b c"
    );
    let mut no_block = env(Indent::Spaces(4));
    no_block.block_comment = None;
    assert!(
        apply(
            &Block::parse("x", false),
            Sel::caret(0),
            &no_block,
            Op::ToggleBlockComment
        )
        .is_none()
    );
}

#[test]
fn lines_move_copy_and_delete_with_the_caret_on_the_moved_text() {
    let text = "a\nb\nc";
    assert_eq!(
        run(text, Sel::caret(2), Op::MoveLineDown).unwrap(),
        ("a\nc\nb".to_owned(), Sel::caret(4))
    );
    assert_eq!(
        run(text, Sel::caret(2), Op::MoveLineUp).unwrap(),
        ("b\na\nc".to_owned(), Sel::caret(0))
    );
    assert_eq!(
        run(text, Sel::caret(0), Op::MoveLineUp),
        None,
        "the first line cannot move up"
    );
    assert_eq!(
        run(text, Sel::caret(4), Op::MoveLineDown),
        None,
        "the last line cannot move down"
    );
    assert_eq!(
        run(text, Sel::caret(2), Op::CopyLineDown).unwrap(),
        ("a\nb\nb\nc".to_owned(), Sel::caret(4))
    );
    assert_eq!(
        run(text, Sel::caret(2), Op::CopyLineUp).unwrap(),
        ("a\nb\nb\nc".to_owned(), Sel::caret(2))
    );
    assert_eq!(
        run(text, Sel::caret(2), Op::DeleteLine).unwrap(),
        ("a\nc".to_owned(), Sel::caret(2))
    );
    assert_eq!(run(text, Sel::caret(4), Op::DeleteLine).unwrap().0, "a\nb");
}

#[test]
fn a_block_followed_by_more_text_never_moves_past_its_end() {
    // The block `a\nb\n` is followed by more text: `b` is its last real line.
    let block = Block::parse("a\nb\n", true);
    let env = env(Indent::Spaces(4));
    assert!(apply(&block, Sel::caret(2), &env, Op::MoveLineDown).is_none());
    let (after, _) = apply(&block, Sel::caret(2), &env, Op::DeleteLine).unwrap();
    assert_eq!(after.text(), "a\n");
}

#[test]
fn brackets_and_quotes_close_wrap_step_over_and_delete_in_pairs() {
    assert_eq!(
        run("", Sel::caret(0), Op::Type('(')).unwrap(),
        ("()".to_owned(), Sel::caret(1))
    );
    // The closer after the caret is stepped over, with no edit.
    assert_eq!(
        run("()", Sel::caret(1), Op::Type(')')).unwrap(),
        ("()".to_owned(), Sel::caret(2))
    );
    assert_eq!(
        run("x", range(0, 1), Op::Type('(')).unwrap(),
        ("(x)".to_owned(), range(1, 2))
    );
    assert_eq!(
        run("()", Sel::caret(1), Op::DeletePair).unwrap(),
        (String::new(), Sel::caret(0))
    );
    // An apostrophe in a word, and an opener before a word, type as usual.
    assert_eq!(run("don", Sel::caret(3), Op::Type('\'')), None);
    assert_eq!(run("x", Sel::caret(0), Op::Type('(')), None);
    // A language whose `'` can stand alone (Rust lifetimes) never closes it.
    let mut rust = env(Indent::Spaces(4));
    rust.lone_single_quote = true;
    assert!(
        apply(
            &Block::parse("<", false),
            Sel::caret(1),
            &rust,
            Op::Type('\'')
        )
        .is_none()
    );
}

/// One frame of `editor` with `events`, as the window draws it.
fn frame(ctx: &Context, editor: &mut Editor, events: Vec<egui::Event>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        show(ui, editor);
    });
    output.textures_delta.clear();
}

fn press(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
    ]
}

/// Tab with three lines selected, then Shift+Tab, through the drawn widget of a file of
/// `lines` lines: below 2,000 lines one widget holds the text, above it a window of it does.
fn tab_round_trip(lines: usize) {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("a.rs");
    let mut text = String::new();
    for n in 0..lines {
        let _ = writeln!(text, "line{n}");
    }
    std::fs::write(&path, &text).unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let ctx = crate::look::typeface::test_context();
    frame(&ctx, &mut editor, Vec::new());
    let id = editor.view.widget.unwrap();
    // `line1` through `line3`.
    select(&ctx, id, 6, 24);
    frame(&ctx, &mut editor, Vec::new());
    frame(
        &ctx,
        &mut editor,
        press(egui::Key::Tab, egui::Modifiers::NONE),
    );
    assert!(
        editor
            .text
            .starts_with("line0\n    line1\n    line2\n    line3\nline4\n"),
        "{lines} lines: {:?}",
        &editor.text[..40]
    );
    frame(
        &ctx,
        &mut editor,
        press(egui::Key::Tab, egui::Modifiers::SHIFT),
    );
    assert_eq!(
        editor.text, text,
        "{lines} lines: Shift+Tab takes the indent back"
    );
    // Enter keeps the indent of the line it splits.
    editor.text.insert_str(0, "  ");
    editor.changed(std::time::Instant::now());
    // A caret move, as a click makes it: the widget's state and the editor's caret agree.
    select(&ctx, id, 7, 7);
    editor.cursor = Some(7);
    frame(&ctx, &mut editor, Vec::new());
    frame(
        &ctx,
        &mut editor,
        press(egui::Key::Enter, egui::Modifiers::NONE),
    );
    assert!(
        editor.text.starts_with("  line0\n  \nline1"),
        "{lines} lines: {:?}",
        &editor.text[..20]
    );
}

#[test]
fn keys_reach_the_operations_in_both_widget_paths() {
    tab_round_trip(50);
    tab_round_trip(3_000);
}
