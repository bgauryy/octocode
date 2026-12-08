//! Exercise diagrams through the native Markdown view used by assistant messages.
use super::{MdView, tests::frame};

#[test]
fn chat_diagrams_fit_the_pane_and_keep_unrenderable_source() {
    let ctx = crate::look::typeface::test_context();
    let mut view = MdView::default();
    let source =
        "~~~mermaid\nflowchart LR\nA[Editor] --> B[Provider]\n~~~\n\n~~~rust\nfn main() {}\n~~~";
    for width in [580.0, 136.0] {
        let rect = frame(&ctx, &mut view, source, width);
        assert!(rect.width() <= width + 1.0 && rect.height().is_finite());
        assert!(
            view.laid[0].diagram,
            "expected the flowchart as native geometry"
        );
        assert!(view.laid[0].height > 40.0);
        let code = &view.blocks[1].jobs[0];
        assert!(
            code.sections
                .iter()
                .any(|s| s.format.color != code.sections[0].format.color)
        );
    }
    for markdown in [
        "~~~mermaid\nunknownDiagram\nkeep this text\n~~~",
        "~~~mermaid\nflowchart LR\n~~~",
        "~~~mermaid\nflowchart TD\nA --> B",
        "~~~new-language\nkeep this text\n~~~",
    ] {
        frame(&ctx, &mut view, markdown, 136.0);
        assert!(!view.laid[0].diagram);
        assert!(!view.laid[0].galleys[0].job.text.trim().is_empty());
    }
}
