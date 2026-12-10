use super::*;
use eframe::egui::{FontId, TextFormat};

fn token(line: u32, start: u32, length: u32) -> SemanticToken {
    SemanticToken {
        line,
        start,
        length,
        kind: "function".into(),
    }
}

#[test]
fn semantic_overlay_preserves_unicode_text_and_folded_geometry() {
    let colors = CodeColors::of(&tiny_ui::theme::Theme::dark());
    let text = "😀 call\nfolded";
    let font = FontId::monospace(13.0);
    let mut job = LayoutJob::default();
    job.append(
        "😀 call\n",
        0.0,
        TextFormat::simple(font.clone(), colors.plain),
    );
    job.append(
        "folded",
        0.0,
        crate::editor::view::fold::hidden_format(&font),
    );
    overlay(&mut job, &[token(90, 3, 4), token(91, 0, 6)], 90, &colors);
    assert_eq!(job.text, text);
    assert!(job.sections.iter().any(|s| &job.text
        [usize::from(s.byte_range.start)..usize::from(s.byte_range.end)]
        == "call"
        && s.format.color == colors.ansi[3]));
    assert!(crate::editor::view::fold::is_hidden(
        &job.sections.last().unwrap().format
    ));
    let mut at = 0;
    for section in &job.sections {
        assert_eq!(usize::from(section.byte_range.start), at);
        at = usize::from(section.byte_range.end);
    }
    assert_eq!(at, text.len());
}

#[test]
fn malformed_utf16_ranges_leave_local_colors_unchanged() {
    let colors = CodeColors::of(&tiny_ui::theme::Theme::dark());
    let mut job = LayoutJob::default();
    job.append(
        "😀 x",
        0.0,
        TextFormat::simple(FontId::monospace(13.0), colors.string),
    );
    overlay(&mut job, &[token(0, 1, 1), token(0, 8, 2)], 0, &colors);
    assert_eq!(job.sections.len(), 1);
    assert_eq!(job.sections[0].format.color, colors.string);
}

#[test]
fn edits_restarts_and_superseded_answers_never_reuse_old_tokens() {
    let mut state = SemanticState::default();
    let key = Key {
        text: 7,
        lines: (0, 20),
        refresh: 0,
    };
    state.waiting = Some((2, key));
    state.answer(1, vec![token(0, 0, 1)]);
    assert!(state.tokens(7).is_empty());
    state.answer(2, vec![token(0, 0, 1)]);
    assert_eq!(state.tokens(7).len(), 1);
    assert!(state.tokens(8).is_empty());
    state.clear();
    state.answer(2, vec![token(0, 0, 1)]);
    assert!(state.tokens(7).is_empty());
}

#[test]
fn wheel_scrolling_requests_the_new_viewport_without_changing_the_buffer() {
    use eframe::egui::{self, Event, Modifiers};
    use std::sync::{Arc, Mutex};
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/semantic-scroll");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let path = dir.path().join("large.rs");
    let source = "fn demo() {}\n".repeat(4000);
    std::fs::write(&path, &source).unwrap();
    let mut editor = crate::editor::files::Editor::open(&path).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&requests);
    let caps = tiny_core::lsp::Capabilities {
        semantic: Some(tiny_core::lsp::SemanticOptions {
            types: vec!["function".into()],
            full: true,
            range: true,
        }),
        ..Default::default()
    };
    editor.view.lsp.attach(
        Arc::new(caps),
        Arc::new(crate::editor::highlight::Registry::new([])),
        Arc::new(move |r| captured.lock().unwrap().push(r)),
    );
    let ctx = tiny_ui::typeface::test_context();
    for frame in 0..12 {
        let mut events = vec![Event::PointerMoved(egui::pos2(400.0, 300.0))];
        if frame == 3 {
            events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -2400.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            });
        }
        let mut output = ctx.run_ui(
            egui::RawInput {
                time: Some(f64::from(frame) * 0.25),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                crate::editor::view::show(ui, &mut editor);
            },
        );
        output.textures_delta.clear();
    }
    assert!(editor.view.last_scroll_y > 0.0);
    assert_eq!(editor.text, source);
    let requests = requests.lock().unwrap();
    assert!(
        requests
            .iter()
            .any(|r| matches!(r.ask, Ask::Semantic { start_line: 0, .. }))
    );
    assert!(
        requests
            .iter()
            .any(|r| matches!(r.ask, Ask::Semantic { start_line,.. } if start_line > 0))
    );
}
