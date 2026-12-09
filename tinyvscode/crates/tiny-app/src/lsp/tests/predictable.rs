//! Predictable editor popups: active line stays uncovered, Escape dismisses top-most first,
//! and keyboard focus returns to the editor with caret preserved.

use std::fmt::Write as _;
use std::sync::Arc;

use eframe::egui::{self, Context};
use tiny_core::lsp::Completion;

use crate::editor::files::Editor;
use crate::editor::view::{select, show};
use crate::lsp::completion::List;

fn tight_frame(ctx: &Context, editor: &mut Editor, events: Vec<egui::Event>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 190.0),
        )),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let _ = show(ui, editor);
    });
    out.textures_delta.clear();
}

fn escape_event() -> Vec<egui::Event> {
    vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]
}

fn open_all_three_popups(editor: &mut Editor, src: &str, caret: usize) {
    let line3_start = src.find("let value_02").unwrap();
    editor.view.lsp.open_hover(
        &editor.text,
        line3_start + 4,
        (line3_start + 4)..(line3_start + 12),
        false,
        true,
    );
    let hover_seq = editor.view.lsp.waiting.hover.unwrap();
    editor.view.lsp.answer(
        hover_seq,
        crate::lsp::Answer::Hover(Some(tiny_core::lsp::Hover {
            markdown: "Detailed hover paragraph.\n\n".repeat(25),
            range: None,
        })),
    );
    let param_span = 11..21;
    editor.view.lsp.signature = Some(crate::lsp::SignatureBox {
        seq: 77,
        help: tiny_core::lsp::Signatures {
            signatures: vec![tiny_core::lsp::Signature {
                label: "fn compute(arg: usize) -> usize".to_owned(),
                documentation: Some("Signature documentation.\n\n".repeat(15)),
                parameters: [param_span].to_vec(),
            }],
            active_signature: 0,
            active_parameter: Some(0),
        },
    });
    let mut items: Vec<Completion> = (0..12)
        .map(|n| Completion::new(format!("alpha_{n:02}")))
        .collect();
    items[0].documentation = Some("Completion item docs.\n\n".repeat(20));
    editor.view.lsp.list = Some(List::new(
        tiny_core::lsp::Completions {
            incomplete: false,
            items,
        },
        caret,
        caret,
        "",
    ));
}

#[test]
fn popups_keep_active_line_visible_dismiss_topmost_on_escape_and_restore_editor_focus() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("predictable.rs");
    let mut src = String::new();
    for idx in 0..12 {
        let _ = writeln!(src, "let value_{idx:02} = compute(alpha_{idx:02});");
    }
    std::fs::write(&path, &src).unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let capabilities = tiny_core::lsp::Capabilities {
        hover: true,
        completion: Some(tiny_core::lsp::CompletionOptions {
            trigger_characters: vec![".".into()],
            resolve: false,
        }),
        signature_help: Some(tiny_core::lsp::SignatureOptions {
            trigger_characters: vec!["(".into()],
            retrigger_characters: vec![",".into()],
        }),
        ..Default::default()
    };
    editor
        .view
        .lsp
        .attach(Arc::new(capabilities), Arc::default(), Arc::new(|_| {}));

    let ctx = tiny_ui::typeface::test_context();
    tight_frame(&ctx, &mut editor, Vec::new());
    let widget_id = editor.view.widget.unwrap();

    let caret = src.find("compute(alpha_03)").unwrap() + "compute(".len();
    select(&ctx, widget_id, caret, caret);
    tight_frame(&ctx, &mut editor, Vec::new());
    assert_eq!(editor.cursor, Some(caret));

    open_all_three_popups(&mut editor, &src, caret);
    tight_frame(&ctx, &mut editor, Vec::new());
    tight_frame(&ctx, &mut editor, Vec::new());
    let active_line = editor.view.lsp.active_line_rect().unwrap();
    let rects = editor.view.lsp.popup_rects().to_vec();
    assert_eq!(rects.len(), 3, "hover + signature + completion all drawn");
    for (idx, popup_rect) in rects.iter().enumerate() {
        assert!(
            !popup_rect.intersects(active_line),
            "popup #{idx} {popup_rect:?} covered active line {active_line:?}"
        );
    }

    ctx.memory_mut(|m| m.surrender_focus(widget_id));
    tight_frame(&ctx, &mut editor, escape_event());
    assert!(editor.view.lsp.list.is_none());
    assert!(editor.view.lsp.signature.is_some());
    assert!(editor.view.lsp.hover.is_some());
    assert_eq!(ctx.memory(egui::Memory::focused), Some(widget_id));
    assert_eq!(editor.cursor, Some(caret));

    tight_frame(&ctx, &mut editor, escape_event());
    assert!(editor.view.lsp.signature.is_none());
    assert!(editor.view.lsp.hover.is_some());
    assert_eq!(ctx.memory(egui::Memory::focused), Some(widget_id));
    assert_eq!(editor.cursor, Some(caret));

    ctx.memory_mut(|m| m.surrender_focus(widget_id));
    tight_frame(&ctx, &mut editor, escape_event());
    assert!(editor.view.lsp.hover.is_none());
    assert!(editor.view.lsp.popup_rects().is_empty());
    assert_eq!(ctx.memory(egui::Memory::focused), Some(widget_id));
    assert_eq!(editor.cursor, Some(caret));
}
