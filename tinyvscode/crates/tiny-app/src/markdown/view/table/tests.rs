//! Table width is shared by every row and the ordinary Markdown view keeps its prior behavior.
use std::path::PathBuf;

use eframe::egui::{Pos2, RawInput};

use super::*;
use crate::markdown::view::{Kind, Look, MdView, parse};

const SAMPLE: &str = "| Check | Details | Count |\n| :--- | :---: | ---: |\n| A | A long explanation with several readable words | 800 |\n| B | `Inline code` and [link](https://example.test) | 2 |";

fn run(f: impl FnOnce(&mut Ui)) {
    let ctx = tiny_ui::typeface::test_context();
    let mut f = Some(f);
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        if let Some(f) = f.take() {
            f(ui);
        }
    });
    output.textures_delta.clear();
}

#[test]
fn chat_columns_keep_gfm_alignment_and_wrap_within_their_shared_widths() {
    run(|ui| {
        let mut look = Look::of(ui);
        look.chat = true;
        let blocks = parse::parse(SAMPLE, &look, &|_| None);
        let table = blocks[0].table.as_ref().unwrap();
        assert_eq!(table.rows.len(), 3);
        assert_eq!(table.rows[0][1].job.text, "Details");
        assert_eq!(table.rows[2][1].links[0].1, "https://example.test");
        let wide = LaidTable::new(ui, table, 740.0);
        let compact = LaidTable::new(ui, table, 220.0);
        assert!(compact.size().x <= 220.0);
        assert!(compact.scrollbar <= f32::EPSILON);
        assert!(compact.body_height > wide.body_height);
        for row in &compact.rows {
            let aligned: Vec<_> = row.cells.iter().map(|cell| cell.job.halign).collect();
            assert_eq!(aligned, [Align::LEFT, Align::Center, Align::RIGHT]);
            for (galley, column) in row.cells.iter().zip(&compact.columns) {
                assert!(galley.size().x <= column - 2.0 * PAD.x + 1.0);
                assert!(!galley.elided);
            }
        }
    });
}

#[test]
fn a_table_with_more_columns_than_fit_keeps_the_viewport_within_the_chat() {
    let document = "| A | B | C | D | E | F |\n| --- | --- | --- | --- | --- | --- |\n| Alpha | Beta | Gamma | Delta | Epsilon | Zeta |";
    run(|ui| {
        let mut chat = ChatContent {
            folder: crate::markdown::chat::Folder::Worktree(PathBuf::new()),
            clicked: None,
        };
        let mut view = MdView::default();
        let width = 160.0;
        let mut pane = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 400.0)))
                .layout(Layout::top_down(Align::Min)),
        );
        let area = view
            .show_chat(&mut pane, 1, document, &|_| None, &mut chat)
            .rect;
        let table = view.laid[0].table.as_ref().unwrap();
        assert!(table.width > width);
        assert!(table.scrollbar > 0.0);
        assert!(area.width() <= width);
        assert_eq!(table.rows[1].cells[5].job.text, "Zeta");
    });
}

#[test]
fn a_streamed_partial_row_reflows_and_fences_keep_literal_pipes() {
    run(|ui| {
        let mut look = Look::of(ui);
        look.chat = true;
        let header = "| Check | Count |";
        let before = parse::parse(header, &look, &|_| None);
        assert_eq!(before[0].kind, Kind::Text);
        let partial = format!("{header}\n| --- | ---: |\n| First");
        let blocks = parse::parse(&partial, &look, &|_| None);
        let table = blocks[0].table.as_ref().unwrap();
        assert_eq!(table.rows[1][0].job.text, "First");
        let complete = format!("{partial} | 12 |");
        let blocks = parse::parse(&complete, &look, &|_| None);
        assert_eq!(blocks[0].table.as_ref().unwrap().rows[1][1].job.text, "12");

        let fenced = format!("```text\n{complete}");
        let blocks = parse::parse(&fenced, &look, &|_| None);
        assert_eq!(blocks[0].kind, Kind::Code);
        assert!(blocks[0].jobs[0].text.contains(header));
        assert!(blocks[0].table.is_none());
    });
}

#[test]
fn compact_table_keeps_short_headings_whole_and_bounds_a_long_token() {
    run(|ui| {
        let mut look = Look::of(ui);
        look.chat = true;
        look.body.size = 15.0;
        let token = "ExtremelyLongHeader".repeat(20);
        let doc = format!(
            "| Check | {token} | Count |\n| --- | --- | ---: |\n| A | Long description | 800 |"
        );
        let blocks = parse::parse(&doc, &look, &|_| None);
        let table = blocks[0].table.as_ref().unwrap();
        let compact = LaidTable::new(ui, table, 255.0);
        assert!(compact.scrollbar <= f32::EPSILON);
        for index in [0, 2] {
            assert_eq!(compact.rows[0].cells[index].rows.len(), 1);
        }
        let wrapped = &compact.rows[0].cells[1];
        assert!(wrapped.rows.len() > 1);
        assert_eq!(wrapped.job.text, token);
        let narrow = LaidTable::new(ui, table, 140.0);
        assert!(narrow.scrollbar > 0.0);
        assert!(narrow.size().x <= 140.0);
        assert!(narrow.width <= 6.0 * MIN_COLUMN);
    });
}
