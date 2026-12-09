//! Tests of the Markdown view: blocks, layout cache, ids, links and limits.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Color32, FontFamily, Rect, Vec2};

use tiny_core::grammar::{self, Language};

use super::paint::char_at;
use super::parse::parse;
use super::{Block, CODE_CHUNK, GAP, ITEM_GAP, Kind, Look, MARKER, MAX_TEXT, MdView, fence_path};
use tiny_ui::design::{TITLE, UNIT};

/// Whether two sizes are equal; they come from the same constants.
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= f32::EPSILON
}

const HOVER: &str = "```rust\npub fn new() -> HashMap<K, V>\n```\n\n---\n\nCreates an empty \
                     `HashMap`.\n\n# Examples\n\n```\nlet m = HashMap::new();\n```";

fn language_of(tag: &str) -> Option<Arc<Language>> {
    grammar::builtin_shared(&fence_path(tag))
}

fn look() -> Look {
    let ctx = tiny_ui::typeface::test_context();
    let mut look = None;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| look = Some(Look::of(ui)));
    output.textures_delta.clear();
    look.unwrap()
}

/// The text of a block, its pieces joined.
fn text(block: &Block) -> String {
    let pieces: Vec<_> = block.jobs.iter().map(|job| job.text.as_str()).collect();
    pieces.join("\n")
}

#[test]
fn a_chat_table_keeps_all_rows_in_one_block() {
    let mut look = look();
    look.chat = true;
    let markdown = "| Signal | Reading |\n| --- | ---: |\n| Voltage | 7 |\n| Current | 18 |";
    let blocks = parse(markdown, &look, &language_of);
    assert_eq!(blocks.len(), 1);
}

/// One frame drawing `view` in a column `width` wide; the rectangle it took.
pub(super) fn frame(ctx: &egui::Context, view: &mut MdView, markdown: &str, width: f32) -> Rect {
    frame_clipped(ctx, view, markdown, width, None)
}

/// As [`frame`], with only `clip` of the window visible.
fn frame_clipped(
    ctx: &egui::Context,
    view: &mut MdView,
    markdown: &str,
    width: f32,
    clip: Option<Rect>,
) -> Rect {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let mut taken = Rect::NOTHING;
    let mut output = ctx.run_ui(input, |ui| {
        ui.allocate_ui(egui::vec2(width, 600.0), |ui| {
            if let Some(clip) = clip {
                ui.set_clip_rect(clip);
            }
            taken = view.show(ui, markdown, &language_of).rect;
        });
    });
    output.textures_delta.clear();
    taken
}

#[test]
fn a_hover_becomes_code_a_rule_a_paragraph_a_heading_and_code() {
    let look = look();
    let blocks = parse(HOVER, &look, &language_of);
    let kinds: Vec<_> = blocks.iter().map(|block| block.kind).collect();
    assert_eq!(
        kinds,
        [Kind::Code, Kind::Rule, Kind::Text, Kind::Text, Kind::Code]
    );
    let texts: Vec<_> = blocks.iter().map(text).collect();
    assert_eq!(
        texts,
        [
            "pub fn new() -> HashMap<K, V>",
            "",
            "Creates an empty HashMap.",
            "Examples",
            "let m = HashMap::new();"
        ]
    );
    // The Rust fence is highlighted; the bare one is plain.
    let colors = |block: &Block| -> Vec<Color32> {
        block.jobs[0]
            .sections
            .iter()
            .map(|s| s.format.color)
            .collect()
    };
    assert!(blocks[1].jobs.is_empty(), "a rule has no text");
    assert!(colors(&blocks[0]).contains(&look.colors.keyword));
    assert!(colors(&blocks[4]).iter().all(|&c| c == look.colors.plain));
    // Inline code is monospace on the code fill, in a proportional paragraph.
    let paragraph = &blocks[2].jobs[0].sections;
    assert!(
        paragraph
            .iter()
            .any(|s| s.format.font_id.family == FontFamily::Monospace
                && s.format.background == look.code_fill)
    );
    assert_eq!(paragraph[0].format.font_id, look.body);
    // The heading is title-sized in the strong color.
    let heading = &blocks[3].jobs[0].sections[0].format;
    assert!(same(heading.font_id.size, TITLE));
    assert_eq!(heading.color, look.strong);
}

#[test]
fn lists_quotes_links_and_emphasis_keep_their_shape() {
    let look = look();
    let markdown = "- one\n- two\n  1. three\n  2. four\n\n> quoted\n\n\
                    [docs](https://docs.rs) **bold** *it* ~~gone~~\n\n| a | b |\n|---|---|\n| 1 | 2 |";
    let blocks = parse(markdown, &look, &language_of);
    let shape: Vec<_> = blocks
        .iter()
        .map(|block| {
            let marker = block.marker.as_ref().map(|job| job.text.clone());
            (text(block), marker, block.lists.clone(), block.quote)
        })
        .collect();
    let bullet = Some("•".to_owned());
    assert_eq!(
        shape,
        [
            ("one".to_owned(), bullet.clone(), vec![0], 0),
            ("two".to_owned(), bullet, vec![0], 0),
            ("three".to_owned(), Some("1.".to_owned()), vec![0, 1], 0),
            ("four".to_owned(), Some("2.".to_owned()), vec![0, 1], 0),
            ("quoted".to_owned(), None, vec![], 1),
            ("docs bold it gone".to_owned(), None, vec![], 0),
            ("a | b".to_owned(), None, vec![], 0),
            ("1 | 2".to_owned(), None, vec![], 0),
        ]
    );
    // Items of one list sit closer than the blocks after it.
    assert!(same(blocks[1].gap, ITEM_GAP));
    assert!(same(blocks[4].gap, GAP));
    let line = &blocks[5];
    assert_eq!(line.links, [(0..4, "https://docs.rs".to_owned())]);
    let job = &line.jobs[0];
    let format_of = |word: &str| {
        let at = job.text.find(word).unwrap();
        let section = job.sections.iter().find(|s| s.byte_range.start.0 == at);
        section.unwrap().format.clone()
    };
    assert_eq!(format_of("docs").color, look.link);
    assert_eq!(format_of("bold").color, look.strong);
    assert!(format_of("it").italics);
    assert!(format_of("gone").strikethrough.width > 0.0);
}

#[test]
fn the_layout_is_kept_until_the_text_or_the_width_changes() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = MdView::default();
    let first = frame(&ctx, &mut view, HOVER, 300.0);
    assert!(first.height() > 0.0 && first.width() <= 300.0);
    frame(&ctx, &mut view, HOVER, 300.0);
    assert_eq!(view.builds, (1, 1), "same text and width: nothing rebuilt");
    let narrow = frame(&ctx, &mut view, HOVER, 120.0);
    assert_eq!(
        view.builds,
        (1, 2),
        "a new width lays out again, parses once"
    );
    assert!(
        narrow.height() > first.height(),
        "narrower text wraps taller"
    );
    frame(&ctx, &mut view, "Other *text*.", 120.0);
    assert_eq!(view.builds, (2, 3), "a new text parses and lays out again");
    frame(&ctx, &mut view, "Other *text*.", 120.0);
    assert_eq!(view.builds, (2, 3));
}

#[test]
fn empty_text_draws_nothing() {
    let ctx = tiny_ui::typeface::test_context();
    for markdown in ["", "  \n\t \n"] {
        let mut view = MdView::default();
        let taken = frame(&ctx, &mut view, markdown, 300.0);
        assert!(view.blocks.is_empty(), "{markdown:?}");
        assert!(same(taken.height(), 0.0), "{markdown:?}");
    }
}

#[test]
fn block_ids_do_not_depend_on_which_blocks_are_on_screen() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = MdView::default();
    let markdown = (0..12)
        .map(|n| format!("Paragraph {n}.\n\n"))
        .collect::<Vec<_>>()
        .concat();
    frame(&ctx, &mut view, &markdown, 300.0);
    let all = view.painted.clone();
    assert_eq!(all.len(), 12);
    let clip = Rect::from_min_max(egui::pos2(0.0, 150.0), egui::pos2(800.0, 600.0));
    frame_clipped(&ctx, &mut view, &markdown, 300.0, Some(clip));
    let some = view.painted.clone();
    assert!(!some.is_empty() && some.len() < all.len(), "{some:?}");
    for painted in &some {
        assert!(all.contains(painted), "{painted:?} changed id");
    }
}

#[test]
fn a_view_that_missed_a_pass_lays_out_again() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = MdView::default();
    frame(&ctx, &mut view, HOVER, 300.0);
    frame(&ctx, &mut view, HOVER, 300.0);
    assert_eq!(view.builds, (1, 1));
    // A pass without the view: the atlas may have been cleared meanwhile.
    let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
    output.textures_delta.clear();
    frame(&ctx, &mut view, HOVER, 300.0);
    assert_eq!(view.builds, (1, 2), "laid out again, not parsed again");
    frame(&ctx, &mut view, HOVER, 300.0);
    assert_eq!(view.builds, (1, 2));
}

#[test]
fn a_link_is_found_under_either_half_of_its_glyphs() {
    let ctx = tiny_ui::typeface::test_context();
    let body = look().body;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let job =
            LayoutJob::simple_singleline("docs bold".to_owned(), body.clone(), Color32::WHITE);
        let galley = ui.painter().layout_job(job);
        let x = |index: usize| {
            let cursor = egui::text::CCursor::new(index);
            galley.pos_from_cursor(cursor).min.x
        };
        let y = galley.size().y / 2.0;
        let (left, right) = (x(3), x(4));
        let third = (right - left) / 4.0;
        // The last letter of "docs", under its left and right halves, and the space after.
        assert_eq!(char_at(&galley, Vec2::new(left + third, y)), 3);
        assert_eq!(char_at(&galley, Vec2::new(right - third, y)), 3);
        assert_eq!(char_at(&galley, Vec2::new(right + third / 2.0, y)), 4);
        assert_eq!(char_at(&galley, Vec2::new(0.0, y)), 0);
    });
    output.textures_delta.clear();
}

#[test]
fn raw_html_keeps_its_line_breaks() {
    let blocks = parse("<div>\nhello\n</div>\n\nafter", &look(), &language_of);
    let texts: Vec<_> = blocks.iter().map(text).collect();
    assert_eq!(texts, ["<div>\nhello\n</div>", "after"]);
}

#[test]
fn a_list_column_fits_its_widest_marker() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = MdView::default();
    let taken = frame(
        &ctx,
        &mut view,
        "- x\n\ntext\n\n98. a\n99. b\n100. c\n",
        300.0,
    );
    let indents: Vec<_> = view.laid.iter().map(|laid| laid.indent).collect();
    assert!(
        same(indents[0], MARKER),
        "a bullet needs no more than the column"
    );
    assert!(same(indents[1], 0.0));
    assert!(indents[2] > MARKER, "{indents:?}");
    assert!(indents[2..].iter().all(|&indent| same(indent, indents[2])));
    for laid in &view.laid {
        if let Some(marker) = &laid.marker {
            let left = taken.left() + laid.indent - UNIT - marker.size().x;
            assert!(left >= taken.left(), "{} is cut", marker.text());
        }
    }
}

#[test]
fn long_code_is_drawn_in_pieces_and_huge_text_is_cut() {
    let look = look();
    let code = (0..450)
        .map(|n| format!("line {n}\n"))
        .collect::<Vec<_>>()
        .concat();
    let blocks = parse(&format!("```\n{code}```"), &look, &language_of);
    let lines: Vec<_> = blocks[0]
        .jobs
        .iter()
        .map(|job| job.text.lines().count())
        .collect();
    assert_eq!(lines, [CODE_CHUNK, CODE_CHUNK, 450 - 2 * CODE_CHUNK]);
    assert_eq!(text(&blocks[0]) + "\n", code);

    let huge = "word ".repeat(MAX_TEXT / 4);
    let blocks = parse(&huge, &look, &language_of);
    assert_eq!(blocks.len(), 2);
    assert!(text(&blocks[0]).len() <= MAX_TEXT);
    let left_out = (huge.len() - MAX_TEXT).div_ceil(1024);
    assert_eq!(text(&blocks[1]), format!("{left_out} KiB more not shown."));
}

#[test]
fn a_short_text_is_only_as_wide_as_itself() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = MdView::default();
    let taken = frame(&ctx, &mut view, "word", 300.0);
    assert!(taken.width() > 0.0 && taken.width() < 300.0, "{taken:?}");
}

#[test]
fn fence_tags_map_to_files_the_highlighter_knows() {
    for (tag, file) in [
        ("rust", "x.rs"),
        ("rs", "x.rs"),
        ("typescript", "x.ts"),
        ("ts", "x.ts"),
        ("javascript", "x.js"),
        ("js", "x.js"),
        ("python", "x.py"),
        ("py", "x.py"),
        ("go", "x.go"),
        ("c", "x.c"),
        ("cpp", "x.cpp"),
        ("c++", "x.cpp"),
        ("java", "x.java"),
        ("json", "x.json"),
        ("toml", "x.toml"),
        ("yaml", "x.yaml"),
        ("sh", "x.sh"),
        ("bash", "x.sh"),
        ("shell", "x.sh"),
        ("Rust", "x.rs"),
        ("lua", "x.lua"),
        ("", "x"),
    ] {
        assert_eq!(fence_path(tag), PathBuf::from(file), "{tag}");
    }
    for tag in [
        "rust", "ts", "js", "py", "go", "c", "c++", "java", "json", "toml", "yaml", "bash",
    ] {
        assert!(language_of(tag).is_some(), "{tag} has a built-in language");
    }
    assert!(language_of("").is_none());
}

#[test]
fn show_keyed_rebuilds_only_when_its_key_changes() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = MdView::default();
    let run = |view: &mut MdView, key: u64, md: &str| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.allocate_ui(egui::vec2(300.0, 600.0), |ui| {
                    view.show_keyed(ui, key, md, &language_of);
                });
            },
        );
        out.textures_delta.clear();
    };
    run(&mut view, 1, HOVER);
    run(&mut view, 1, HOVER);
    assert_eq!(view.builds, (1, 1));
    run(&mut view, 2, "Updated *message*.");
    assert_eq!(view.builds, (2, 2));
}
