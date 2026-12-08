//! Drawing one row of the diff: a unified line, a side-by-side cell, a hunk header.

use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Ui, Vec2};
use tiny_git::{DiffKind, LineKind, PatchAction};

use super::colors::Colors;
use super::{DiffAction, DiffState, NUMBER_CHARS};
use crate::editor::highlight::{self, CodeColors, Language};
use crate::look::design::{self, IconButton};
use crate::look::theme::mix;

/// Paints `band` from clear at its left to `color` at its right.
fn fade_right(painter: &egui::Painter, band: Rect, color: Color32) {
    let mut mesh = egui::Mesh::default();
    let clear = Color32::TRANSPARENT;
    mesh.colored_vertex(band.left_top(), clear);
    mesh.colored_vertex(band.right_top(), color);
    mesh.colored_vertex(band.right_bottom(), color);
    mesh.colored_vertex(band.left_bottom(), clear);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

/// What every row of one frame is drawn with.
pub(super) struct Geometry {
    pub(super) font: FontId,
    pub(super) char_w: f32,
    /// How far a line's text sits below its row's top ([`design::CodeRow::inset`]).
    pub(super) inset: f32,
    pub(super) colors: Colors,
    pub(super) kind: DiffKind,
    /// The file's language and the theme's token colors, for the lines' text.
    pub(super) language: Option<&'static Language>,
    pub(super) code: CodeColors,
}

impl Geometry {
    /// The width of the unified view's gutter: two line numbers and the sign.
    pub(super) fn gutter(&self) -> f32 {
        (2.0 * NUMBER_CHARS + 2.0) * self.char_w
    }

    /// The fill of a line and of its gutter, by kind, selection and pointer.
    fn fills(
        &self,
        state: &DiffState,
        hunk: usize,
        line: usize,
        hovered: bool,
    ) -> (Option<Color32>, Color32) {
        let selected = state.selected.contains(&(hunk, line));
        let c = &self.colors;
        let (line_fill, gutter, strong) = match state.diff.hunks[hunk].lines[line].kind {
            LineKind::Context => return (None, c.gutter),
            LineKind::Added => (c.added, c.added_gutter, c.added_selected),
            LineKind::Removed => (c.removed, c.removed_gutter, c.removed_selected),
        };
        let fill = if selected {
            strong
        } else if hovered {
            mix(line_fill, strong, 0.5)
        } else {
            line_fill
        };
        (Some(fill), if selected { strong } else { gutter })
    }

    fn sign(&self, kind: LineKind) -> (&'static str, Color32) {
        match kind {
            LineKind::Context => (" ", self.colors.number),
            LineKind::Added => ("+", self.colors.added_sign),
            LineKind::Removed => ("-", self.colors.removed_sign),
        }
    }

    fn text(&self, painter: &egui::Painter, pos: Pos2, text: &str, color: Color32) {
        painter.text(pos, Align2::LEFT_TOP, text, self.font.clone(), color);
    }

    /// A line of the file in its syntax colors, as the editor shows it. Only lines in view
    /// are laid out, and egui keeps a laid-out line from one frame to the next.
    fn code(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        pos: Pos2,
        state: &DiffState,
        hunk: usize,
        line: usize,
    ) -> f32 {
        let text = &state.diff.hunks[hunk].lines[line].text;
        let start = state
            .starts
            .as_ref()
            .and_then(|(_, starts)| starts.get(hunk)?.get(line).copied())
            .unwrap_or_default();
        let mut job = LayoutJob::default();
        highlight::append_line(&mut job, self.language, text, start, &self.font, &self.code);
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        let width = galley.size().x;
        painter.galley(pos, galley, self.colors.text);
        width
    }

    fn number(
        &self,
        painter: &egui::Painter,
        right: f32,
        y: f32,
        number: Option<u32>,
        kind: LineKind,
    ) {
        let color = match kind {
            LineKind::Added => self.colors.added_number,
            LineKind::Removed => self.colors.removed_number,
            LineKind::Context => self.colors.number,
        };
        if let Some(number) = number {
            painter.text(
                Pos2::new(right, y),
                Align2::RIGHT_TOP,
                number.to_string(),
                self.font.clone(),
                color,
            );
        }
    }

    /// One line of the unified view. The gutter stays at the left edge of the view however
    /// far the diff is scrolled sideways.
    pub(super) fn unified_line(
        &self,
        ui: &Ui,
        rect: Rect,
        state: &DiffState,
        hunk: usize,
        line: usize,
        hovered: bool,
    ) {
        let data = &state.diff.hunks[hunk].lines[line];
        let painter = ui.painter();
        let (fill, gutter_fill) = self.fills(state, hunk, line, hovered);
        if let Some(fill) = fill {
            painter.rect_filled(rect, 0.0, fill);
        }
        let y = rect.top() + self.inset;
        self.code(
            ui,
            painter,
            Pos2::new(rect.left() + self.gutter(), y),
            state,
            hunk,
            line,
        );

        let left = rect.left().max(ui.clip_rect().left());
        let gutter = Rect::from_min_size(
            Pos2::new(left, rect.top()),
            Vec2::new(self.gutter() - self.char_w / 2.0, rect.height()),
        );
        painter.rect_filled(gutter, 0.0, gutter_fill);
        if state.selected.contains(&(hunk, line)) {
            let bar = Rect::from_min_size(gutter.min, Vec2::new(design::MARK, rect.height()));
            painter.rect_filled(bar, 0.0, self.colors.accent);
        }
        let number_w = NUMBER_CHARS * self.char_w;
        self.number(
            painter,
            left + number_w - self.char_w,
            y,
            data.old_no,
            data.kind,
        );
        self.number(
            painter,
            left + 2.0 * number_w - self.char_w,
            y,
            data.new_no,
            data.kind,
        );
        let (sign, color) = self.sign(data.kind);
        self.text(painter, Pos2::new(left + 2.0 * number_w, y), sign, color);
    }

    /// One half of a side-by-side row: the line `(hunk, line)` of the old side when
    /// `is_left`, else of the new side.
    pub(super) fn split_cell(
        &self,
        ui: &Ui,
        rect: Rect,
        state: &DiffState,
        (hunk, line): (usize, usize),
        (is_left, hovered): (bool, bool),
        offset: f32,
    ) -> f32 {
        let data = &state.diff.hunks[hunk].lines[line];
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let (fill, gutter_fill) = self.fills(state, hunk, line, hovered);
        if let Some(fill) = fill {
            painter.rect_filled(rect, 0.0, fill);
        }
        let number_w = NUMBER_CHARS * self.char_w;
        let gutter = Rect::from_min_size(
            rect.min,
            Vec2::new(number_w + 1.5 * self.char_w, rect.height()),
        );
        painter.rect_filled(gutter, 0.0, gutter_fill);
        if state.selected.contains(&(hunk, line)) {
            let bar = Rect::from_min_size(rect.min, Vec2::new(design::MARK, rect.height()));
            painter.rect_filled(bar, 0.0, self.colors.accent);
        }
        let y = rect.top() + self.inset;
        let number = if is_left { data.old_no } else { data.new_no };
        self.number(
            &painter,
            rect.left() + number_w - self.char_w,
            y,
            number,
            data.kind,
        );
        let (sign, color) = self.sign(data.kind);
        self.text(&painter, Pos2::new(rect.left() + number_w, y), sign, color);
        let at = Pos2::new(gutter.right() + self.char_w / 2.0, y);
        let code_rect = Rect::from_min_max(Pos2::new(at.x, rect.top()), rect.max);
        let code_painter = painter.with_clip_rect(code_rect.intersect(painter.clip_rect()));
        let width = self.code(
            ui,
            &code_painter,
            at - Vec2::new(offset, 0.0),
            state,
            hunk,
            line,
        );
        let room = rect.right() - at.x;
        if width > room + offset && room > 0.0 {
            let under = fill.unwrap_or(self.colors.background);
            let width = (3.0 * self.char_w).min(room);
            let band = Rect::from_min_max(Pos2::new(rect.right() - width, rect.top()), rect.max);
            fade_right(&painter, band, under);
        }
        at.x - rect.left() + width + self.char_w
    }

    /// A hunk's header: its range and section at the left, its actions at the right edge of
    /// the view, both kept in view however far the diff is scrolled sideways.
    pub(super) fn hunk_row(
        &self,
        ui: &mut Ui,
        rect: Rect,
        state: &DiffState,
        hunk: usize,
        actions: &mut Vec<DiffAction>,
    ) {
        ui.painter().rect_filled(rect, 0.0, self.colors.hunk);
        let visible = rect.intersect(ui.clip_rect());
        let buttons: &[(&str, &str, PatchAction)] = match self.kind {
            DiffKind::Unstaged => &[
                ("Discard", "Discard this hunk", PatchAction::Discard),
                ("Stage", "Stage this hunk", PatchAction::Stage),
            ],
            DiffKind::Staged => &[("Unstage", "Unstage this hunk", PatchAction::Unstage)],
        };
        let mut right = visible.right() - design::UNIT;
        for (label, tip, action) in buttons.iter().rev() {
            let button = IconButton::new(label, tip).size(design::SMALL);
            let galley =
                design::label_galley(ui, label, design::SMALL, self.colors.text, f32::INFINITY);
            let width = (galley.size().x + 1.5 * design::UNIT).max(design::ICON_BUTTON);
            let at = Rect::from_center_size(
                Pos2::new(right - width / 2.0, rect.center().y),
                Vec2::new(width, design::ICON_BUTTON),
            );
            if ui.put(at, button).clicked() {
                actions.push(DiffAction::Hunk(hunk, *action));
            }
            right -= width + design::UNIT;
        }
        let title = state.diff.hunks[hunk].title();
        let painter = ui
            .painter()
            .with_clip_rect(visible.with_max_x(right - design::UNIT));
        self.text(
            &painter,
            Pos2::new(
                visible.left() + design::UNIT + self.char_w,
                rect.top() + self.inset,
            ),
            &title,
            self.colors.hunk_text,
        );
    }
}
