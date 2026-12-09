//! What a terminal pane draws, in order: prompt marks, styled runs, inline images, the cursor
//! and IME preedit, and Find matches.

use eframe::egui::{
    self, Color32, CornerRadius, FontId, IMEPurpose, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2,
    output::IMEOutput,
};

use super::show::Frame;
use super::{LEFT_GUTTER, TermView, color, rows_f32};
use crate::terminal::box_draw;
use crate::terminal::session::{CursorKind, Run, SearchMatch, Snapshot, Terminal};
use tiny_ui::fonts::is_likely_emoji;

impl TermView {
    /// Steps 0 to 5 of a frame.
    pub(super) fn paint(
        &mut self,
        ui: &Ui,
        terminal: &Terminal,
        snapshot: &Snapshot,
        frame: &Frame,
        search_hits: &[SearchMatch],
        focused: bool,
    ) {
        let outer_painter = ui.painter_at(frame.outer);
        paint_prompt_marks(ui, &outer_painter, snapshot, frame);
        let painter = ui.painter_at(frame.rect);
        self.paint_rows(ui, &painter, snapshot, frame);
        self.paint_images(ui, &painter, terminal, snapshot, frame);
        self.paint_cursor(ui, &painter, snapshot, frame, focused);
        self.paint_hits(&painter, search_hits, snapshot, terminal, frame);
        super::chrome::paint_scroll_thumb(&outer_painter, snapshot, terminal, frame);
    }

    /// 1. Cell backgrounds, procedural box/block/Braille/Powerline, styled runs, hyperlinks.
    pub(super) fn paint_rows(
        &mut self,
        ui: &Ui,
        painter: &Painter,
        snapshot: &Snapshot,
        frame: &Frame,
    ) {
        let (rect, cell, sub_line_px) = (frame.rect, frame.cell, frame.sub_line_px);
        if sub_line_px > 0.0
            && let Some(overhang) = &snapshot.top_overhang_row
        {
            let y = rect.top() - cell.y + sub_line_px;
            self.paint_row(ui, painter, overhang, y, frame);
        }
        for (line, runs) in (0u16..).zip(snapshot.rows.iter()) {
            let y = rect.top() + f32::from(line) * cell.y + sub_line_px;
            self.paint_row(ui, painter, runs, y, frame);
        }
    }

    fn paint_row(&mut self, ui: &Ui, painter: &Painter, runs: &[Run], y: f32, frame: &Frame) {
        let (rect, cell) = (frame.rect, frame.cell);
        for run in runs {
            let x = rect.left() + f32::from(run.column) * cell.x;
            let width = f32::from(run.width) * cell.x;
            let run_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, cell.y));

            if let Some(bg) = run.bg {
                painter.rect_filled(run_rect, 0.0, color(bg));
            }
            let fg = color(run.fg);
            if run.text != " " {
                self.draw_box_cells(ui, painter, run_rect, run, &frame.font, fg);
            }
            if run.underline || run.hyperlink.is_some() {
                let stroke_w = if run.underline { 1.0 } else { 0.8 };
                let stroke_col = if run.underline {
                    fg
                } else {
                    fg.gamma_multiply(0.65)
                };
                painter.hline(
                    x..=x + width,
                    y + cell.y - 1.5,
                    Stroke::new(stroke_w, stroke_col),
                );
            }
            if run.strike {
                painter.hline(x..=x + width, y + cell.y * 0.5, Stroke::new(1.0, fg));
            }
        }
    }

    /// The text of one run: a procedural glyph, a color emoji, or shaped text.
    fn draw_box_cells(
        &mut self,
        ui: &Ui,
        painter: &Painter,
        run_rect: Rect,
        run: &Run,
        font: &FontId,
        fg: Color32,
    ) {
        let mut chars = run.text.chars();
        let first = chars.next();
        let is_single_proc = run.width == 1
            && chars.next().is_none()
            && first.is_some_and(box_draw::is_procedural_glyph);

        if is_single_proc && let Some(ch) = first {
            box_draw::draw_box_cell(painter, run_rect, ch, fg);
        } else if let Some(ch) = first.filter(|&c| is_likely_emoji(c))
            && let Some(tex) = self.emoji_texture(ui.ctx(), ch)
        {
            let side = run_rect.width().min(run_rect.height());
            let emoji_rect = Rect::from_center_size(run_rect.center(), Vec2::splat(side));
            painter.image(
                tex.id(),
                emoji_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            self.paint_styled_run(ui, painter, run_rect, run, font, fg);
        }
    }

    /// 3. Cursor + IME candidate window anchor + live IME preedit overlay.
    fn paint_cursor(
        &self,
        ui: &Ui,
        painter: &Painter,
        snapshot: &Snapshot,
        frame: &Frame,
        focused: bool,
    ) {
        let (rect, cell, sub_line_px) = (frame.rect, frame.cell, frame.sub_line_px);
        let cursor_cell_pos = snapshot.cursor.unwrap_or((0, 0));
        let cursor_min = Pos2::new(
            rect.left() + f32::from(cursor_cell_pos.1) * cell.x,
            rect.top() + f32::from(cursor_cell_pos.0) * cell.y + sub_line_px,
        );
        if focused {
            let cursor_rect = Rect::from_min_size(cursor_min, Vec2::new(2.0, cell.y));
            ui.ctx().output_mut(|out| {
                out.ime = Some(IMEOutput {
                    purpose: IMEPurpose::Terminal,
                    rect,
                    cursor_rect,
                    should_interrupt_composition: false,
                });
            });
        }

        let Some((line, column)) = snapshot.cursor else {
            return;
        };
        let min = Pos2::new(
            rect.left() + f32::from(column) * cell.x,
            rect.top() + f32::from(line) * cell.y + sub_line_px,
        );
        let cursor = frame.palette.foreground;
        let block = Rect::from_min_size(min, cell);
        if !self.ime_preedit.is_empty() && focused {
            let galley = ui.fonts_mut(|f| {
                f.layout_no_wrap(self.ime_preedit.clone(), frame.font.clone(), cursor)
            });
            let preedit_w = galley.size().x.max(cell.x);
            let preedit_rect = Rect::from_min_size(min, Vec2::new(preedit_w, cell.y));
            painter.rect_filled(preedit_rect, 0.0, frame.palette.background);
            painter.galley(min, galley, cursor);
            painter.hline(
                min.x..=min.x + preedit_w,
                min.y + cell.y - 1.5,
                Stroke::new(1.5, cursor),
            );
        } else if !focused {
            painter.rect_stroke(
                block,
                0.0,
                Stroke::new(1.0, cursor),
                egui::StrokeKind::Inside,
            );
        } else {
            let shape = match snapshot.cursor_shape {
                CursorKind::Block => block,
                CursorKind::Underline => {
                    Rect::from_min_max(Pos2::new(min.x, block.bottom() - 2.0), block.max)
                }
                CursorKind::Beam => Rect::from_min_size(min, Vec2::new(2.0, cell.y)),
            };
            painter.rect_filled(shape, 0.0, cursor.gamma_multiply(0.6));
        }
    }

    /// 4. Search match highlights on visible rows.
    fn paint_hits(
        &self,
        painter: &Painter,
        search_hits: &[SearchMatch],
        snapshot: &Snapshot,
        terminal: &Terminal,
        frame: &Frame,
    ) {
        if search_hits.is_empty() {
            return;
        }
        let (rect, cell) = (frame.rect, frame.cell);
        let offset = i32::try_from(snapshot.display_offset)
            .expect("invariant: the display offset fits the grid's i32 line index");
        let vis_lines = i32::from(terminal.size().lines);
        let first_vis = search_hits.partition_point(|h| h.abs_line.saturating_add(offset) < 0);
        for (rel_idx, hit) in search_hits[first_vis..].iter().enumerate() {
            let idx = first_vis + rel_idx;
            let vis_row = hit.abs_line.saturating_add(offset);
            if vis_row >= vis_lines {
                break;
            }
            let Ok(row) = u16::try_from(vis_row) else {
                continue;
            };
            let hx = rect.left() + f32::from(hit.col_start) * cell.x;
            let hw = f32::from(hit.col_end.saturating_sub(hit.col_start).max(1)) * cell.x;
            let hy = rect.top() + f32::from(row) * cell.y + frame.sub_line_px;
            let hrect = Rect::from_min_size(Pos2::new(hx, hy), Vec2::new(hw, cell.y));
            // The theme's terminal yellows: bright for the current match, dim for the rest.
            let (bright, dim) = (frame.palette.ansi[11], frame.palette.ansi[3]);
            if idx == self.find_active {
                painter.rect_filled(hrect, CornerRadius::same(2), bright.linear_multiply(0.45));
                painter.rect_stroke(
                    hrect,
                    CornerRadius::same(2),
                    Stroke::new(1.0, bright),
                    egui::StrokeKind::Inside,
                );
            } else {
                painter.rect_filled(hrect, CornerRadius::same(2), dim.linear_multiply(0.27));
            }
        }
    }
}

/// 0. OSC 133 Shell Integration prompt markers in the left gutter (`○` active, `●` done).
fn paint_prompt_marks(ui: &Ui, outer_painter: &Painter, snapshot: &Snapshot, frame: &Frame) {
    let (rect, cell) = (frame.rect, frame.cell);
    let gutter_clip = Rect::from_min_max(
        Pos2::new(frame.outer.left(), rect.top()),
        Pos2::new(rect.left(), rect.bottom()),
    );
    let gutter_painter =
        outer_painter.with_clip_rect(gutter_clip.intersect(outer_painter.clip_rect()));
    for mark in &snapshot.prompts {
        let cy = rect.top() + f32::from(mark.row) * cell.y + cell.y * 0.5 + frame.sub_line_px;
        let center = Pos2::new(frame.outer.left() + LEFT_GUTTER * 0.5, cy);
        match mark.exit_code {
            None => {
                gutter_painter.circle_stroke(
                    center,
                    2.8,
                    Stroke::new(1.2, frame.palette.foreground.gamma_multiply(0.55)),
                );
            }
            Some(0) => {
                gutter_painter.circle_filled(
                    center,
                    2.6,
                    ui.visuals().hyperlink_color.gamma_multiply(0.85),
                );
            }
            Some(_) => {
                gutter_painter.circle_filled(center, 2.8, frame.palette.ansi[1]);
            }
        }
    }
}

impl TermView {
    /// 2. Inline images (Kitty Graphics + iTerm2 OSC 1337), clipped cleanly inside `rect`.
    fn paint_images(
        &mut self,
        ui: &Ui,
        painter: &Painter,
        terminal: &Terminal,
        snapshot: &Snapshot,
        frame: &Frame,
    ) {
        self.prune_stale_textures(terminal);
        let (rect, cell) = (frame.rect, frame.cell);
        for img in &snapshot.images {
            if let Some(tex) = self.terminal_image_texture(ui.ctx(), terminal, img.image_id) {
                let x = rect.left() + f32::from(img.col) * cell.x;
                let y = rect.top() + rows_f32(img.row) * cell.y + frame.sub_line_px;
                let img_rect = Rect::from_min_size(
                    Pos2::new(x, y),
                    Vec2::new(f32::from(img.cols) * cell.x, f32::from(img.rows) * cell.y),
                );
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                painter.image(tex.id(), img_rect, uv, Color32::WHITE);
            }
        }
    }

    /// Shaped text of a run, with fallback glyphs scaled into their cells and synthetic bold and
    /// italic for a single-weight font.
    fn paint_styled_run(
        &mut self,
        ui: &Ui,
        painter: &Painter,
        run_rect: Rect,
        run: &Run,
        font: &FontId,
        fg: Color32,
    ) {
        let text = run.text.as_str();
        let mut active_font = font.clone();
        let mut galley = self.cached_run_galley(ui, text, &active_font, fg);

        // If a fallback emoji/symbol glyph is wider than its allocated cell span, scale the font
        // down proportionally and clip to `run_rect` so wide glyphs never bleed into neighbor cells.
        let avail_w = run_rect.width();
        if !text.is_ascii() && galley.size().x > avail_w + 1.5 && galley.size().x > 0.0 {
            let ratio = (avail_w / galley.size().x).clamp(0.55, 1.0);
            active_font.size *= ratio;
            galley = self.cached_run_galley(ui, text, &active_font, fg);
        }

        let pos = if !text.is_ascii() && galley.size().x < avail_w {
            Pos2::new(
                run_rect.left() + (avail_w - galley.size().x) * 0.5,
                run_rect.top() + ((run_rect.height() - galley.size().y) * 0.5).max(0.0),
            )
        } else {
            run_rect.min
        };

        let target_painter = if text.is_ascii() {
            painter.clone()
        } else {
            painter.with_clip_rect(run_rect.intersect(painter.clip_rect()))
        };

        if run.italic {
            let mut shape = egui::epaint::TextShape::new(pos, galley.clone(), fg);
            shape.angle = 0.0;
            target_painter.add(Shape::Text(shape));
        } else {
            target_painter.galley(pos, galley.clone(), fg);
        }

        if run.bold {
            target_painter.galley(Pos2::new(pos.x + 0.5, pos.y), galley, fg);
        }
    }
}
