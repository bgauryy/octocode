use super::*;

#[test]
fn large_editor_uses_code_row_height_not_gutter_width() {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-scroll");
    std::fs::create_dir_all(&base).unwrap();
    let scratch = tempfile::tempdir_in(base).unwrap();
    let path = scratch.path().join("large.txt");
    std::fs::write(&path, "text\n".repeat(LARGE_EDITOR_MIN_LINES + 1)).unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let ctx = tiny_ui::typeface::test_context();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let expected = tiny_ui::design::code_row(ui, &font).height;
        super::super::show(ui, &mut editor);
        let (_, galley) = editor.view.window_galley.0.as_ref().unwrap();
        assert!(
            (galley.rows[1].rect().top() - galley.rows[0].rect().top() - expected).abs()
                < f32::EPSILON
        );
    });
    output.textures_delta.clear();
}

#[test]
fn window_galley_invalidates_when_row_height_changes() {
    let ctx = tiny_ui::typeface::test_context();
    let mut cache = WindowGalley::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let font = FontId::monospace(13.0);
        let colors = CodeColors::current(ui);
        let first = cache.get(
            ui,
            "one\ntwo",
            (State::Code, None),
            (&crate::lsp::semantic::SemanticState::default(), Some(0), 0),
            (&font, &colors),
            (20.0, f32::INFINITY),
        );
        let next = cache.get(
            ui,
            "one\ntwo",
            (State::Code, None),
            (&crate::lsp::semantic::SemanticState::default(), Some(0), 0),
            (&font, &colors),
            (30.0, f32::INFINITY),
        );
        assert!(!Arc::ptr_eq(&first, &next));
        assert!(
            (next.rows[1].rect().top() - next.rows[0].rect().top() - 30.0).abs() < f32::EPSILON
        );
    });
    output.textures_delta.clear();
}
