//! Stream real Markdown through the same native view as assistant replies.
use super::{MdView, tests::frame};

#[test]
fn streaming_unicode_prose_and_mermaid_only_promotes_a_closed_fence() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = MdView::default();
    let complete = "Response 🦀\n\n```mermaid\nflowchart LR\nA[Input] --> B[Output]\n```";
    for width in [220.0, 720.0] {
        for (index, _) in complete.char_indices().skip(1) {
            let taken = frame(&ctx, &mut view, &complete[..index], width);
            assert!(taken.size().is_finite());
            assert!(taken.width() <= width + 1.0);
            assert!(!view.laid.iter().any(|block| block.diagram));
        }
        frame(&ctx, &mut view, complete, width);
        assert!(view.laid.iter().any(|block| block.diagram));
        frame(
            &ctx,
            &mut view,
            &format!("{complete}\n\nThe output is **ready**."),
            width,
        );
        assert!(view.laid.iter().any(|block| block.diagram));
    }
}
