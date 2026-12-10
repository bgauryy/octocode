//! The pop-ups in a drawn editor: keys taken before the text widget, Cmd+click.

use std::time::Instant;

use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Context};
use tiny_core::lsp::Completion;

use crate::editor::files::Editor;
use crate::editor::view::{select, show};
use crate::lsp::State;
use crate::lsp::completion::List;
use tiny_ui::design;

impl State {
    /// Opens a suggestion list as a server's answer would.
    fn open_list(&mut self, items: Vec<Completion>, start: usize, asked_at: usize, prefix: &str) {
        let completions = tiny_core::lsp::Completions {
            incomplete: false,
            items,
        };
        self.list = Some(List::new(completions, start, asked_at, prefix));
    }

    /// The label of the selected suggestion, while the list is open.
    fn selected_label(&self) -> Option<&str> {
        let list = self.list.as_ref()?;
        Some(list.items[list.chosen_index()?].label.as_str())
    }
}

/// One frame of `editor` in an 800×600 window, with `events` as its input.
fn editor_frame(ctx: &Context, editor: &mut Editor, events: Vec<egui::Event>) {
    editor_frame_with(ctx, editor, events, egui::Modifiers::NONE);
}

fn editor_frame_with(
    ctx: &Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) {
    let mut events = events;
    events.insert(0, egui::Event::ModifiersChanged(modifiers));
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

fn key(key: egui::Key) -> Vec<egui::Event> {
    vec![egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]
}

#[test]
fn an_open_suggestion_list_takes_its_keys_before_the_text_does() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("a.rs");
    std::fs::write(&path, "ab\ncd").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let ctx = tiny_ui::typeface::test_context();
    editor_frame(&ctx, &mut editor, Vec::new());
    let id = editor.view.widget.unwrap();
    let caret_at = |editor: &mut Editor, at: usize| {
        select(&ctx, id, at, at);
        editor_frame(&ctx, editor, Vec::new());
        assert_eq!(editor.cursor, Some(at));
    };
    caret_at(&mut editor, 1);
    // With no list, Down moves the caret a line down: the keys do reach the widget.
    editor_frame(&ctx, &mut editor, key(egui::Key::ArrowDown));
    assert_eq!(editor.cursor, Some(4));
    caret_at(&mut editor, 1);

    let items = vec![Completion::new("alpha"), Completion::new("beta")];
    editor.view.lsp.open_list(items.clone(), 0, 1, "a");
    assert_eq!(editor.view.lsp.selected_label(), Some("alpha"));
    editor_frame(&ctx, &mut editor, key(egui::Key::ArrowDown));
    assert_eq!(
        editor.cursor,
        Some(1),
        "Down moved the selection, not the caret"
    );
    assert_eq!(editor.view.lsp.selected_label(), Some("beta"));
    editor_frame(&ctx, &mut editor, key(egui::Key::ArrowUp));
    assert_eq!(editor.view.lsp.selected_label(), Some("alpha"));
    editor_frame(&ctx, &mut editor, key(egui::Key::ArrowUp));
    assert_eq!(
        editor.view.lsp.selected_label(),
        Some("alpha"),
        "Up stops at the first result"
    );
    // Escape closes the list and leaves the text as it was.
    editor_frame(&ctx, &mut editor, key(egui::Key::Escape));
    assert_eq!(editor.view.lsp.selected_label(), None);
    assert_eq!((editor.text.as_str(), editor.cursor), ("ab\ncd", Some(1)));
    // Enter accepts the selected item in place of the typed word; one undo takes it back.
    editor.view.lsp.open_list(items.clone(), 0, 1, "a");
    editor_frame(&ctx, &mut editor, key(egui::Key::ArrowDown));
    editor_frame(&ctx, &mut editor, key(egui::Key::Enter));
    assert_eq!(editor.text, "betab\ncd");
    assert_eq!(editor.cursor, Some(4));
    assert_eq!(editor.view.lsp.selected_label(), None);
    editor.undo(Instant::now());
    assert_eq!(editor.text, "ab\ncd");
    // Tab accepts too, and no tab character is typed.
    caret_at(&mut editor, 1);
    editor.view.lsp.open_list(items, 0, 1, "a");
    editor_frame(&ctx, &mut editor, key(egui::Key::Tab));
    assert_eq!(editor.text, "alphab\ncd");
}

#[test]
fn cmd_click_asks_for_the_definition_and_leaves_the_caret() {
    use std::sync::{Arc, Mutex};
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("a.rs");
    std::fs::write(&path, "foo bar").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let sent = Arc::clone(&sent);
        Arc::new(move |request: crate::lsp::Request| {
            sent.lock().unwrap().push(request.ask);
        }) as crate::lsp::Sink
    };
    let capabilities = tiny_core::lsp::Capabilities {
        definition: true,
        ..Default::default()
    };
    editor
        .view
        .lsp
        .attach(Arc::new(capabilities), Arc::default(), sink);
    let ctx = tiny_ui::typeface::test_context();
    editor_frame(&ctx, &mut editor, Vec::new());
    let id = editor.view.widget.unwrap();
    select(&ctx, id, 6, 6);
    editor_frame(&ctx, &mut editor, Vec::new());
    assert_eq!(editor.cursor, Some(6));
    // The middle of the second character of `foo`.
    let origin = editor.view.lsp.origin.unwrap();
    let font = egui::FontId::monospace(design::TEXT);
    let char_w = ctx.fonts_mut(|fonts| fonts.glyph_width(&font, 'o'));
    let pos = origin + egui::vec2(1.5 * char_w, design::UNIT);
    let command = egui::Modifiers::COMMAND;
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: command,
    };
    editor_frame_with(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(pos)],
        command,
    );
    editor_frame_with(&ctx, &mut editor, vec![button(true)], command);
    editor_frame_with(&ctx, &mut editor, vec![button(false)], command);
    let asked = sent.lock().unwrap().clone();
    assert_eq!(asked, [crate::lsp::Ask::GoTo { at: 1 }]);
    let range = TextEditState::load(&ctx, id)
        .and_then(|state| state.cursor.char_range())
        .map(|range| {
            let (a, b) = (range.primary.index.0, range.secondary.index.0);
            (a.min(b), a.max(b))
        });
    assert_eq!(range, Some((6, 6)), "no selection change is left behind");
    assert_eq!(editor.cursor, Some(6));
}

#[test]
fn hover_stays_while_scrolling_inside_it_and_closes_on_escape_or_outside_press() {
    use std::sync::Arc;
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("a.rs");
    std::fs::write(&path, "let alpha = 1;\n").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let capabilities = tiny_core::lsp::Capabilities {
        hover: true,
        ..Default::default()
    };
    editor
        .view
        .lsp
        .attach(Arc::new(capabilities), Arc::default(), Arc::new(|_| {}));
    let ctx = tiny_ui::typeface::test_context();
    editor_frame(&ctx, &mut editor, Vec::new());
    let origin = editor.view.lsp.origin.unwrap();
    let font = egui::FontId::monospace(design::TEXT);
    let char_w = ctx.fonts_mut(|fonts| fonts.glyph_width(&font, 'a'));
    let word_pos = origin + egui::vec2(5.5 * char_w, design::UNIT);

    editor
        .view
        .lsp
        .open_hover(&editor.text, 4, 4..9, false, false);
    let seq = editor.view.lsp.waiting.hover.unwrap();
    let long_doc = "Line of hover docs.\n\n".repeat(40);
    editor.view.lsp.answer(
        seq,
        crate::lsp::Answer::Hover(Some(tiny_core::lsp::Hover {
            markdown: long_doc,
            range: None,
        })),
    );
    editor_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(word_pos)]);
    let popup_rect = editor.view.lsp.rects[0];
    let inside = popup_rect.center();

    // Moving the pointer into the hover popup and scrolling keeps it open.
    editor_frame(
        &ctx,
        &mut editor,
        vec![
            egui::Event::PointerMoved(inside),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -48.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        editor.view.lsp.hover.is_some(),
        "hover stays while scrolling"
    );

    // Escape closes the hover even while the pointer rests inside it.
    let mut esc = vec![egui::Event::PointerMoved(inside)];
    esc.extend(key(egui::Key::Escape));
    editor_frame(&ctx, &mut editor, esc);
    assert!(editor.view.lsp.hover.is_none());

    // Pressing outside an open hover also closes it.
    editor
        .view
        .lsp
        .open_hover(&editor.text, 4, 4..9, false, false);
    let seq = editor.view.lsp.waiting.hover.unwrap();
    editor.view.lsp.answer(
        seq,
        crate::lsp::Answer::Hover(Some(tiny_core::lsp::Hover {
            markdown: "Doc.".to_owned(),
            range: None,
        })),
    );
    editor_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(word_pos)]);
    let outside = egui::pos2(780.0, 580.0);
    editor_frame(
        &ctx,
        &mut editor,
        vec![
            egui::Event::PointerMoved(outside),
            egui::Event::PointerButton {
                pos: outside,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(editor.view.lsp.hover.is_none());
}

#[test]
fn windowed_large_editor_renders_lsp_popups_and_accepts_completions() {
    use std::fmt::Write as _;
    use std::sync::Arc;

    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("huge.rs");
    let mut source = String::with_capacity(140_000);
    for i in 1..=3_000 {
        let _ = writeln!(source, "pub fn item_{i:04}() -> usize {{ {i} }}");
    }
    std::fs::write(&path, &source).unwrap();
    let mut editor = Editor::open(&path).unwrap();
    assert!(
        crate::editor::view::windowed_edit::is_windowed(&editor),
        "3,000-line file must exercise the viewport-windowed editor"
    );

    let capabilities = tiny_core::lsp::Capabilities {
        hover: true,
        definition: true,
        completion: Some(tiny_core::lsp::CompletionOptions {
            trigger_characters: vec![".".into()],
            resolve: false,
        }),
        ..Default::default()
    };
    editor
        .view
        .lsp
        .attach(Arc::new(capabilities), Arc::default(), Arc::new(|_| {}));
    editor
        .view
        .lsp
        .set_diagnostics(Arc::new(vec![tiny_core::lsp::Diagnostic {
            line: 2_501,
            column: 8,
            end_line: 2_501,
            end_column: 17,
            severity: tiny_core::lsp::Severity::Error,
            message: "windowed diagnostic".into(),
        }]));

    // Scroll to line 2,500 and place caret inside `item_2500` (`pub fn ` = 7 chars -> `item` = +4 chars).
    editor.scroll_to_line = Some(2_500);
    let (_, line_2500_char) = editor.buf.line_start_offsets(2_499);
    let word_start = line_2500_char + 7;
    let caret = word_start + 4;
    editor.cursor = Some(caret);

    let ctx = tiny_ui::typeface::test_context();
    editor_frame(&ctx, &mut editor, Vec::new());

    // Open a completion popup on line 2,500 of the 3,000-line windowed buffer.
    let items = vec![Completion::new("item_replaced_2500")];
    editor.view.lsp.open_list(items, word_start, caret, "item");
    editor_frame(&ctx, &mut editor, Vec::new());
    assert!(
        !editor.view.lsp.popup_rects().is_empty(),
        "windowed editor (> 2,000 lines) must render LSP completion popups"
    );

    // Focus editor widget and press Enter: accepts completion at line 2,500!
    let id = editor.view.widget.unwrap();
    ctx.memory_mut(|m| m.request_focus(id));
    editor_frame(&ctx, &mut editor, key(egui::Key::Enter));
    let updated_line = editor.buf.slice_lines(2_499..2_500).text;
    assert!(
        updated_line.contains("pub fn item_replaced_2500"),
        "expected completion accepted at line 2,500, got: {updated_line:?}"
    );
}
