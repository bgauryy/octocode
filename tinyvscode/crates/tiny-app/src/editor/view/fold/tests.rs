
use super::*;

#[test]
fn language_brackets_fold_unindented_bodies_and_follow_edits() {
    let text = "fn main() {\ncall();\n}\n";
    let mut folds = Folds::default();
    folds.set_language(tiny_core::grammar::builtin_shared(std::path::Path::new(
        "a.rs",
    )));
    assert_eq!(folds.fold_at(text, 1), Some(0));
    assert_eq!(folds.header_over(2), Some(0));
    folds.follow(&format!("// lead\n{text}"), 1);
    assert_eq!(folds.header_over(3), Some(1));
}

const CODE: &str = "fn a() {\n    one();\n\n    two();\n}\nfn b() {\n    three();\n}\n";

#[test]
fn a_region_is_the_deeper_lines_after_its_header_without_trailing_blanks() {
    let lines: Vec<&str> = CODE.split('\n').collect();
    assert_eq!(region(&lines, 0), Some(3));
    assert_eq!(region(&lines, 1), None);
    let mut folds = Folds::default();
    assert_eq!(
        folds.fold_at(CODE, 3),
        Some(0),
        "a line inside folds its region"
    );
    let starts: Vec<usize> = std::iter::once(0)
        .chain(CODE.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    assert_eq!(folds.hidden_bytes(&starts, CODE.len()), vec![9..32]);
    assert_eq!(&CODE[9..32], "    one();\n\n    two();\n");
    folds.reveal(2);
    assert!(folds.is_empty(), "the caret inside unfolds it");
}

#[test]
fn folds_follow_their_header_and_fold_all_takes_top_level_regions() {
    let mut folds = Folds::default();
    folds.fold_all(CODE);
    assert_eq!(folds.headers().collect::<Vec<_>>(), vec![0, 5]);
    let edited = format!("// new\n{CODE}");
    folds.follow(&edited, 1);
    assert_eq!(folds.headers().collect::<Vec<_>>(), vec![1, 6]);
    // A header that is gone drops its fold.
    folds.follow(&edited.replace("fn b() {", "gone"), 2);
    assert_eq!(folds.headers().collect::<Vec<_>>(), vec![1]);
    assert!(folds.unfold_at(2));
    assert!(folds.is_empty());
}

#[test]
fn hidden_rows_take_no_height() {
    let ctx = tiny_ui::typeface::test_context();
    let font = FontId::monospace(14.0);
    let mut job = egui::text::LayoutJob::default();
    let shown = TextFormat::simple(font.clone(), Color32::WHITE);
    append_split(
        &mut job,
        CODE,
        0..CODE.len(),
        std::slice::from_ref(&(9..32)),
        &shown,
        &font,
    );
    let mut rows = Vec::new();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let galley = ui.fonts_mut(|f| f.layout_job(job.clone()));
        rows = galley.rows.iter().map(|r| r.rect().height()).collect();
    });
    output.textures_delta.clear();
    assert!(
        rows[0] > 10.0 && rows[1] < 1.0 && rows[3] < 1.0 && rows[4] > 10.0,
        "{rows:?}"
    );
}
