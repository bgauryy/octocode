use super::mouse::cell_at_point;
use super::show::Frame;
use super::*;
use crate::terminal::session::Run;

fn plain_run(text: &str) -> Run {
    Run {
        column: 0,
        text: text.to_owned(),
        width: u16::try_from(text.chars().count()).unwrap(),
        fg: Rgb {
            r: 204,
            g: 204,
            b: 204,
        },
        bg: None,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        hyperlink: None,
    }
}

fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, Pos2, String)> {
    fn visit(clip: Rect, shape: &egui::Shape, out: &mut Vec<(Rect, Pos2, String)>) {
        match shape {
            egui::Shape::Text(text) => {
                out.push((clip, text.pos, text.galley.text().to_owned()));
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    visit(clip, child, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        visit(clipped.clip_rect, &clipped.shape, &mut out);
    }
    out
}

fn find_text(shapes: &[(Rect, Pos2, String)], needle: &str) -> Option<(Rect, Pos2)> {
    shapes
        .iter()
        .find(|(_, _, text)| text == needle || (!needle.is_empty() && text.starts_with(needle)))
        .map(|(clip, pos, _)| (*clip, *pos))
}

#[test]
fn styled_run_cache_reuses_galley_without_relayout_and_parks_cleanly() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = TermView::default();
    let font = egui::FontId::monospace(13.0);
    let fg = tiny_ui::theme::Theme::dark().text;
    let mut g1 = None;
    let mut g2 = None;
    let mut out1 = ctx.run_ui(egui::RawInput::default(), |ui| {
        g1 = Some(view.cached_run_galley(ui, "Compiling crate v0.1.0", &font, fg));
    });
    out1.textures_delta.clear();
    let mut out2 = ctx.run_ui(egui::RawInput::default(), |ui| {
        g2 = Some(view.cached_run_galley(ui, "Compiling crate v0.1.0", &font, fg));
    });
    out2.textures_delta.clear();
    assert!(Arc::ptr_eq(&g1.unwrap(), &g2.unwrap()));
    assert_eq!(view.cached_run_count(), 1);
    let tex = ctx.load_texture(
        "term-img-test",
        ColorImage::from_rgba_unmultiplied([1, 1], &[255, 0, 0, 255]),
        TextureOptions::LINEAR,
    );
    view.textures.insert(1, (0x1234, tex));
    assert_eq!(view.textures.len(), 1);
    view.park();
    assert_eq!(view.cached_run_count(), 0);
    assert!(view.textures.is_empty());
}

#[test]
fn half_line_scroll_shifts_painted_rows_reveals_overhang_and_maps_clicks() {
    let ctx = tiny_ui::typeface::test_context();
    let mut view = TermView::default();
    let font = egui::FontId::monospace(13.0);
    let cell = Vec2::new(8.0, 16.0);
    let outer = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 120.0));
    let rect = Rect::from_min_size(Pos2::new(14.0, 12.0), Vec2::new(280.0, 48.0));
    let snapshot = Snapshot {
        rows: vec![
            vec![plain_run("ROW_0")],
            vec![plain_run("ROW_1")],
            vec![plain_run("ROW_2")],
        ],
        top_overhang_row: Some(vec![plain_run("ABOVE_ROW")]),
        display_offset: 0,
        history_size: 3_000,
        ..Snapshot::default()
    };

    let paint_snapshot = |v: &mut TermView, sub_line_px: f32| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(outer),
                ..Default::default()
            },
            |ui| {
                let painter = ui.painter_at(rect);
                let frame = Frame {
                    rect,
                    outer,
                    cell,
                    sub_line_px,
                    font: font.clone(),
                    palette: &Palette::DARK,
                };
                v.paint_rows(ui, &painter, &snapshot, &frame);
            },
        );
        out.textures_delta.clear();
        collect_text_shapes(&out.shapes)
    };

    let before = paint_snapshot(&mut view, 0.0);
    let (_, row0_before) = find_text(&before, "ROW_0").expect("ROW_0 painted");
    let (_, row1_before) = find_text(&before, "ROW_1").expect("ROW_1 painted");
    assert!(find_text(&before, "ABOVE_ROW").is_none());

    view.scroll_rest = 0.5;
    let sub_line_px = view.sub_line_offset_px(&snapshot, cell.y);
    assert!((sub_line_px - 0.5 * cell.y).abs() < 1e-4);

    let after = paint_snapshot(&mut view, sub_line_px);
    let (_, row0_after) = find_text(&after, "ROW_0").expect("ROW_0 painted after scroll");
    let (_, row1_after) = find_text(&after, "ROW_1").expect("ROW_1 painted after scroll");
    let (overhang_clip, overhang_pos) =
        find_text(&after, "ABOVE_ROW").expect("top overhang row revealed in gap");

    assert!((row0_after.y - (row0_before.y + 0.5 * cell.y)).abs() < 1e-3);
    assert!((row1_after.y - (row1_before.y + 0.5 * cell.y)).abs() < 1e-3);
    assert!((overhang_pos.y - (rect.top() - 0.5 * cell.y)).abs() < 1e-3);
    assert_eq!(overhang_clip, rect);

    // Lower half of shifted ROW_0 sits at `rect.top() + 1.25 * cell.y` (which would hit ROW_1
    // without sub-line compensation), and must still resolve to cell `(0, 2)`.
    let shifted_row0_click = Pos2::new(rect.left() + 2.5 * cell.x, rect.top() + 1.25 * cell.y);
    assert_eq!(
        cell_at_point(rect, cell, 3, sub_line_px, shifted_row0_click),
        (0, 2)
    );
    let shifted_row1_click = Pos2::new(rect.left() + 4.5 * cell.x, rect.top() + 2.25 * cell.y);
    assert_eq!(
        cell_at_point(rect, cell, 3, sub_line_px, shifted_row1_click),
        (1, 4)
    );

    // When no row exists above visible row 0 (top of scrollback or empty history), the offset
    // clamps cleanly to zero so no empty gap appears.
    let at_top = Snapshot {
        top_overhang_row: None,
        display_offset: 3_000,
        history_size: 3_000,
        ..snapshot
    };
    assert!(view.sub_line_offset_px(&at_top, cell.y).abs() < f32::EPSILON);
}

#[cfg(unix)]
fn spawn_3000_scrollback_terminal(ansi: &crate::terminal::session::AnsiPalette) -> Terminal {
    use std::time::{Duration, Instant};

    let script = "awk 'BEGIN { for (i = 0; i < 3040; i++) printf \"row%04d word%04d\\n\", i, i }'";
    let mut terminal = Terminal::spawn(
        &std::env::temp_dir(),
        Some((
            "/bin/sh".to_owned(),
            vec!["-c".to_owned(), script.to_owned()],
        )),
        GridSize {
            columns: 80,
            lines: 12,
        },
        Arc::new(|| {}),
        5_000,
        None,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !(terminal.exited() && terminal.snapshot(ansi).history_size >= 3_000) {
        assert!(
            Instant::now() < deadline,
            "terminal did not produce 3,000 scrollback lines"
        );
        terminal.pump(ansi);
        std::thread::sleep(Duration::from_millis(5));
    }
    terminal
}

#[cfg(unix)]
fn step_terminal_view(
    ctx: &egui::Context,
    bounds: Rect,
    view: &mut TermView,
    terminal: &mut Terminal,
    time: f64,
    events: Vec<egui::Event>,
) -> (Vec2, Vec<(Rect, Pos2, String)>) {
    let mut cell = Vec2::ZERO;
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(bounds),
            time: Some(time),
            events,
            ..Default::default()
        },
        |ui| {
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            cell = ui.fonts_mut(|f| Vec2::new(f.glyph_width(&font, 'M'), f.row_height(&font)));
            view.show(ui, terminal, false, false, &Palette::DARK);
        },
    );
    out.textures_delta.clear();
    (cell, collect_text_shapes(&out.shapes))
}

#[cfg(unix)]
#[test]
fn wheel_scroll_by_half_line_with_3000_scrollback_shifts_rows_and_selects_clicked_cell() {
    let ansi = crate::terminal::ansi_palette(&Palette::DARK);
    let mut terminal = spawn_3000_scrollback_terminal(&ansi);
    let ctx = tiny_ui::typeface::test_context();
    let mut view = TermView::default();
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 240.0));

    let _ = step_terminal_view(
        &ctx,
        bounds,
        &mut view,
        &mut terminal,
        0.0,
        vec![egui::Event::PointerMoved(bounds.center())],
    );
    let (cell, shapes_before) = step_terminal_view(
        &ctx,
        bounds,
        &mut view,
        &mut terminal,
        0.01,
        vec![egui::Event::PointerMoved(bounds.center())],
    );
    let snap = terminal.snapshot(&ansi);
    assert_eq!(snap.display_offset, 0);
    assert!(snap.history_size >= 3_000);
    let row0_text = snap.rows[0][0].text.trim_end().to_owned();
    let row1_text = snap.rows[1][0].text.trim_end().to_owned();
    let above_text = snap
        .top_overhang_row
        .as_deref()
        .expect("scrollback row above visible row 0")[0]
        .text
        .trim_end()
        .to_owned();
    let (_, pos0_before) = find_text(&shapes_before, &row0_text).expect("row 0 painted");
    let (_, pos1_before) = find_text(&shapes_before, &row1_text).expect("row 1 painted");
    assert!(find_text(&shapes_before, &above_text).is_none());

    // Move the wheel up by exactly half a line into scrollback.
    let wheel_events = vec![
        egui::Event::PointerMoved(bounds.center()),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::ZERO,
            phase: egui::TouchPhase::Start,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: Modifiers::NONE,
        },
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, 0.5 * cell.y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: Modifiers::NONE,
        },
    ];
    let (_, shapes_after) =
        step_terminal_view(&ctx, bounds, &mut view, &mut terminal, 0.05, wheel_events);
    let (_, pos0_after) = find_text(&shapes_after, &row0_text).expect("row 0 painted after scroll");
    let (_, pos1_after) = find_text(&shapes_after, &row1_text).expect("row 1 painted after scroll");
    let (above_clip, pos_above) =
        find_text(&shapes_after, &above_text).expect("row above visible in top gap");
    assert!((pos0_after.y - (pos0_before.y + 0.5 * cell.y)).abs() < 0.05);
    assert!((pos1_after.y - (pos1_before.y + 0.5 * cell.y)).abs() < 0.05);
    assert!((pos_above.y - (pos0_before.y - 0.5 * cell.y)).abs() < 0.05);
    assert!((above_clip.top() - pos0_before.y).abs() < 0.05);

    // Double-click the lower half of shifted row 0 (`pos0_before.y + 1.25 * cell.y`), which
    // would hit row 1 without sub-line adjustment, and verify it selects row 0's first word.
    let click_pos = Pos2::new(pos0_before.x + cell.x * 2.0, pos0_before.y + 1.25 * cell.y);
    let button = |pressed| egui::Event::PointerButton {
        pos: click_pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let steps = [
        (
            0.10,
            vec![egui::Event::PointerMoved(click_pos), button(true)],
        ),
        (0.12, vec![button(false)]),
        (0.15, vec![button(true)]),
        (0.17, vec![button(false)]),
    ];
    for (time, events) in steps {
        step_terminal_view(&ctx, bounds, &mut view, &mut terminal, time, events);
    }

    let expected_word = row0_text.split_whitespace().next().unwrap();
    assert_eq!(terminal.selection_text().as_deref(), Some(expected_word));
}

mod scrollbar;
