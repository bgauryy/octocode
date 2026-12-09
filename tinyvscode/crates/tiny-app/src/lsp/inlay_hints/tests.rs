use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Shape};
use tiny_core::grammar::{Registry, SnippetRegistry};
use tiny_core::lsp::{Capabilities, InlayHintItem, InlayHintKind, Position};
use tiny_core::lsp_offer::message::{Answer, Ask, Request};
use tiny_core::plugin::PluginManifest;
use tiny_ui::theme::Theme;

use super::build_inlay_entries;
use crate::editor::files::Editor;
use crate::editor::prefs::EditorPrefs;
use crate::editor::selection_expand::{apply_goto_bracket, apply_step};
use crate::editor::view::{put_cursor, show};

#[test]
fn formats_type_and_parameter_hints_and_skips_diagnostic_lines() {
    let src = "fn main() {\n    let count = parse(raw, 16);\n    let broken = nope();\n}\n";
    let hints = vec![
        InlayHintItem {
            position: Position {
                line: 1,
                character: 13,
            },
            label: ": u32".into(),
            kind: InlayHintKind::Type,
            padding_left: false,
            padding_right: false,
        },
        InlayHintItem {
            position: Position {
                line: 1,
                character: 27,
            },
            label: "radix:".into(),
            kind: InlayHintKind::Parameter,
            padding_left: false,
            padding_right: true,
        },
        InlayHintItem {
            position: Position {
                line: 2,
                character: 14,
            },
            label: ": ()".into(),
            kind: InlayHintKind::Type,
            padding_left: false,
            padding_right: false,
        },
    ];
    let skip = BTreeSet::from([3]);
    let entries = build_inlay_entries(src, &hints, &skip);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1, "count: u32 · radix: 16");
}

fn run_frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    time: f64,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(960.0, 600.0),
        )),
        time: Some(time),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        show(ui, editor);
    });
    out.textures_delta.clear();
    out
}

#[test]
fn viewport_inlay_hints_paint_in_light_and_dark_themes_at_zero_idle_hz_and_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("demo.rs");
    std::fs::write(&file, "fn main() {\n    let total = 42;\n}\n").unwrap();

    for theme in [Theme::dark(), Theme::light()] {
        let ctx = tiny_ui::typeface::test_context();
        ctx.set_visuals(theme.visuals());
        tiny_ui::design::apply(&ctx, 13.0);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        EditorPrefs::default().publish(&ctx);

        let mut editor = Editor::open(&file).unwrap();
        let sent: Arc<Mutex<Vec<Request>>> = Arc::default();
        let captured = Arc::clone(&sent);
        let caps = Capabilities {
            inlay_hint: true,
            ..Default::default()
        };
        editor.view.lsp.attach(
            Arc::new(caps),
            Arc::new(Registry::default()),
            Arc::new(move |req| {
                captured.lock().unwrap().push(req);
            }),
        );

        let _ = run_frame(&ctx, &mut editor, 0.0, Vec::new());
        let first_reqs: Vec<Request> = std::mem::take(&mut *sent.lock().unwrap());
        let inlay_req = first_reqs
            .iter()
            .find(|r| matches!(r.ask, Ask::InlayHints { .. }))
            .expect("initial viewport Ask::InlayHints");

        editor.view.lsp.answer(
            inlay_req.seq,
            Answer::InlayHints(vec![InlayHintItem {
                position: Position {
                    line: 1,
                    character: 13,
                },
                label: ": i32".into(),
                kind: InlayHintKind::Type,
                padding_left: false,
                padding_right: false,
            }]),
        );

        let painted = run_frame(&ctx, &mut editor, 0.5, Vec::new());
        assert!(
            sent.lock().unwrap().is_empty(),
            "settled frame must send zero extra inlay requests"
        );
        let has_pill_text = painted.shapes.iter().any(|s| match &s.shape {
            Shape::Text(t) => t.galley.text().contains("total: i32"),
            _ => false,
        });
        assert!(
            has_pill_text,
            "theme {} did not render inlay pill",
            theme.name
        );
        // Settle egui ScrollArea's initial sizing pass, then verify 0 Hz idle repaint.
        let _ = run_frame(&ctx, &mut editor, 1.0, Vec::new());
        let settled = run_frame(&ctx, &mut editor, 1.5, Vec::new());
        let idle_wait = settled
            .viewport_output
            .values()
            .map(|v| v.repaint_delay)
            .min()
            .unwrap_or(Duration::MAX);
        assert!(
            idle_wait >= Duration::from_secs(60),
            "expected 0 Hz idle after inlay paint, got {idle_wait:?}"
        );

        // Server `workspace/inlayHint/refresh` triggers a fresh query on the next frame.
        editor.view.lsp.inlays.bump_refresh();
        let _ = run_frame(&ctx, &mut editor, 2.0, Vec::new());
        assert!(
            sent.lock()
                .unwrap()
                .iter()
                .any(|r| matches!(r.ask, Ask::InlayHints { .. })),
            "refresh must re-request viewport inlay hints"
        );
    }
}

#[test]
fn declarative_plugin_snippets_complete_without_server_and_undo_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("widget.rs");
    let initial = "tmo";
    std::fs::write(&file, initial).unwrap();

    let ctx = tiny_ui::typeface::test_context();
    tiny_ui::design::apply(&ctx, 13.0);
    EditorPrefs::default().publish(&ctx);

    let manifest = PluginManifest::parse_v1(
        r##"
manifest_version = 1
id = "snips"
name = "Snippets"
version = "1.0.0"
description = "Test snippets"

[[snippet]]
extensions = ["rs"]
prefix = "tmod"
body = "mod ${1:${TM_FILENAME_BASE}}_tests { $0 }"
"##,
    )
    .unwrap();
    crate::lsp::snippets::publish(&ctx, Arc::new(SnippetRegistry::new(&manifest.snippets)));

    let mut editor = Editor::open(&file).unwrap();
    let _ = run_frame(&ctx, &mut editor, 0.0, Vec::new());
    put_cursor(&ctx, &mut editor, 3);
    editor.view.lsp.trigger_suggest();
    let _ = run_frame(&ctx, &mut editor, 0.1, Vec::new());

    // Accept the snippet with Tab and verify single-step undo.
    let tab_press = vec![egui::Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }];
    let _ = run_frame(&ctx, &mut editor, 0.2, tab_press);
    assert_eq!(editor.text, "mod widget_tests {  }");
    assert_eq!(editor.cursor, Some(4));

    assert!(apply_step(&ctx, &mut editor, true));
    assert!(apply_step(&ctx, &mut editor, false));
    put_cursor(&ctx, &mut editor, 17);
    assert!(apply_goto_bracket(&ctx, &mut editor).is_some());
    assert_eq!(editor.cursor, Some(20));

    let undone = editor.undo(Instant::now());
    assert!(undone.is_some());
    assert_eq!(editor.text, initial);
}
