//! Tests of the editor view.

use std::time::Instant;

use eframe::egui::text::CCursorRange;
use eframe::egui::{Context, FontId};

use super::conflicts::tint_conflicts;
use super::selection::{editor_target, sorted};
use super::*;
use crate::look::theme::Theme;
use crate::shell::menu::{Selection, Target};

#[test]
fn the_menu_target_has_the_lines_and_text_of_the_selection() {
    let text = "one\ntwo\nthree\n";
    let range = |a: usize, b: usize| Some(CCursorRange::two(CCursor::new(a), CCursor::new(b)));
    let path = std::path::Path::new("/r/a.rs");
    let Target::EditorText {
        line,
        end_line,
        selection,
        ..
    } = editor_target(path, text, range(9, 5))
    else {
        panic!("an editor target");
    };
    // Backwards selections count from their start.
    assert_eq!((line, end_line), (2, 3));
    let selection = selection.unwrap();
    assert_eq!(
        (selection.text.as_str(), selection.range),
        ("wo\nt", (5, 9))
    );
    let Target::EditorText {
        line, selection, ..
    } = editor_target(path, text, range(1, 1))
    else {
        panic!("an editor target");
    };
    assert_eq!((line, selection), (1, None));
}

#[test]
fn a_replaced_selection_is_one_undo_step() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "b\na\nc").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let ctx = Context::default();
    let id = Id::unique("test-editor");
    editor.view.widget = Some(id);
    let selection = Selection {
        text: "b\na".to_owned(),
        range: (0, 3),
    };
    replace(&ctx, &mut editor, &selection, "a\nb").unwrap();
    assert_eq!(editor.text, "a\nb\nc");
    assert!(editor.dirty);
    let state = TextEditState::load(&ctx, id).unwrap();
    // The new text is selected, and undo brings the old text back.
    assert_eq!(state.cursor.char_range().map(sorted), Some((0, 3)));
    let now = Instant::now();
    assert_eq!(editor.undo(now), Some(3));
    assert_eq!(editor.text, "b\na\nc");
    editor.redo(now);
    assert_eq!(editor.text, "a\nb\nc");
    // Copy puts the selection on the clipboard; cut also takes it out.
    let copied = |ctx: &Context| {
        ctx.output(|output| {
            output.commands.iter().any(
                |command| matches!(command, egui::OutputCommand::CopyText(text) if text == "a\nb"),
            )
        })
    };
    let ctx = Context::default();
    editor.view.widget = Some(id);
    select(&ctx, id, 0, 3);
    assert_eq!(
        copy_selection(&ctx, &mut editor, false).as_deref(),
        Some("a\nb")
    );
    assert!(copied(&ctx));
    assert_eq!(editor.text, "a\nb\nc");
    assert_eq!(
        copy_selection(&ctx, &mut editor, true).as_deref(),
        Some("a\nb")
    );
    assert_eq!(editor.text, "\nc");
    select(&ctx, id, 1, 1);
    assert_eq!(copy_selection(&ctx, &mut editor, false), None);
    editor.text = "a\nb\nc".to_owned();
    // A selection that no longer holds its text replaces nothing.
    assert!(replace(&ctx, &mut editor, &selection, "x").is_err());
    assert_eq!(editor.text, "a\nb\nc");
}

#[test]
fn a_conflict_tints_its_sides_and_dims_its_markers() {
    let text = "top\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feature\nend\n";
    let colors = CodeColors::of(&Theme::dark());
    let font = FontId::monospace(13.0);
    let mut job = LayoutJob::default();
    for line in text.split_inclusive('\n') {
        let code = line.trim_end_matches('\n');
        highlight::append_line(&mut job, None, code, State::Code, &font, &colors);
        job.append(
            "\n",
            0.0,
            egui::TextFormat::simple(font.clone(), colors.plain),
        );
    }
    tint_conflicts(&mut job, text, &colors);
    let of = |wanted: &str| {
        let at = text.find(wanted).unwrap();
        let section = job
            .sections
            .iter()
            .find(|section| {
                (usize::from(section.byte_range.start)..usize::from(section.byte_range.end))
                    .contains(&at)
            })
            .unwrap_or_else(|| panic!("no section for {wanted}"));
        (section.format.background, section.format.color)
    };
    // Every byte is still in exactly one section, in order.
    let mut next = 0;
    for section in &job.sections {
        assert_eq!(usize::from(section.byte_range.start), next);
        next = section.byte_range.end.into();
    }
    assert_eq!(next, text.len());
    let clear = egui::Color32::TRANSPARENT;
    assert_eq!(of("top"), (clear, colors.plain));
    assert_eq!(of("end"), (clear, colors.plain));
    assert_ne!(of("mine").0, clear);
    assert_ne!(of("theirs").0, clear);
    assert_ne!(of("mine").0, of("theirs").0);
    assert_eq!(of("<<<<<<< HEAD"), (clear, colors.comment));
    assert_eq!(of("======="), (clear, colors.comment));
}
