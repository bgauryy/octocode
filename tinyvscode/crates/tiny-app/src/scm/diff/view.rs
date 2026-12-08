//! The diff view: its toolbar and the unified or side-by-side list of rows.

use std::path::Path;

use eframe::egui::{self, CursorIcon, FontId, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, Vec2};
use tiny_git::{DiffKind, PatchAction};

use super::colors::Colors;
use super::paint::Geometry;
use super::points;
use super::rows::{Row, SplitRow};
use super::{DiffAction, DiffState};
use crate::editor::highlight;
use crate::look::design::{self, IconButton};
use crate::look::theme::Theme;
use crate::shell::menu;

/// Shows the toolbar and the diff. Returns the actions the user triggered.
pub(crate) fn show(
    ui: &mut Ui,
    state: &mut DiffState,
    path: &Path,
    kind: DiffKind,
    split: &mut bool,
    theme: &Theme,
) -> Vec<DiffAction> {
    let mut actions = Vec::new();
    toolbar(ui, state, kind, split, theme, &mut actions);

    if state.diff.binary {
        note(
            ui,
            theme,
            "Binary file: stage or unstage it whole from the Source Control list.",
        );
        return actions;
    }
    if state.diff.is_empty() {
        note(ui, theme, "No differences.");
        return actions;
    }

    let font: FontId = egui::TextStyle::Monospace.resolve(ui.style());
    let char_w = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
    let code_row = design::code_row(ui, &font);
    let row_h = code_row.height;
    let scroll_to = state.scroll_to.take();
    let previous_spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;

    let language = highlight::language(path);
    state.line_starts(language);
    let colors = Colors::of(theme);
    let layout = Geometry {
        font,
        char_w,
        inset: code_row.inset,
        code: colors.code,
        colors,
        kind,
        language,
    };
    let view = View {
        layout: &layout,
        path,
        kind,
        row_h,
        scroll_to,
    };
    if *split {
        view.split(ui, state, &mut actions);
    } else {
        view.unified(ui, state, &mut actions);
    }
    ui.spacing_mut().item_spacing = previous_spacing;
    actions
}

/// The line actions for the selection, and the Split / Unified switch.
fn toolbar(
    ui: &mut Ui,
    state: &mut DiffState,
    kind: DiffKind,
    split: &mut bool,
    theme: &Theme,
    actions: &mut Vec<DiffAction>,
) {
    ui.horizontal_wrapped(|ui| {
        if design::segment(ui, "Unified", "One column", !*split).clicked() {
            *split = false;
        }
        if design::segment(ui, "Split", "Side by side", *split).clicked() {
            *split = true;
        }
        let count = state.selected.len();
        if count == 0 {
            ui.label(
                egui::RichText::new("Click changed lines to select them")
                    .size(design::SMALL)
                    .color(theme.weak_text),
            );
        } else {
            let lines = if count == 1 { "line" } else { "lines" };
            match kind {
                DiffKind::Unstaged => {
                    if ui.button(format!("Stage {count} {lines}")).clicked() {
                        actions.push(DiffAction::Lines(PatchAction::Stage));
                    }
                    if ui.button(format!("Discard {count} {lines}")).clicked() {
                        actions.push(DiffAction::Lines(PatchAction::Discard));
                    }
                }
                DiffKind::Staged => {
                    if ui.button(format!("Unstage {count} {lines}")).clicked() {
                        actions.push(DiffAction::Lines(PatchAction::Unstage));
                    }
                }
            }
            if ui
                .add(
                    IconButton::new(crate::look::icons::CLOSE, "Clear selection")
                        .size(design::TEXT),
                )
                .clicked()
            {
                state.selected.clear();
            }
        }
    });
}

/// One frame of the list of rows.
struct View<'a> {
    layout: &'a Geometry,
    path: &'a Path,
    kind: DiffKind,
    row_h: f32,
    /// The hunk to bring to the top this frame.
    scroll_to: Option<usize>,
}

impl View<'_> {
    /// The side-by-side view: removed lines at the left, the added lines that replaced them
    /// at the right. Both columns share one horizontal offset.
    fn split(&self, ui: &mut Ui, state: &mut DiffState, actions: &mut Vec<DiffAction>) {
        let total = state.split_rows.len();
        let viewport = ui.available_rect_before_wrap();
        let content = (points(state.longest_line) + super::NUMBER_CHARS + 3.0) * self.layout.char_w;
        let area = ScrollArea::both().id_salt("diff-split").auto_shrink(false);
        let row = self.scroll_to.and_then(|hunk| {
            state
                .split_rows
                .iter()
                .position(|row| *row == SplitRow::Hunk(hunk))
        });
        area.show_rows(ui, self.row_h, total, |ui, range| {
            if let Some(row) = row {
                design::motion::reveal_row(ui, range.start, row, self.row_h, false);
            }
            let width = (viewport.width() + (content - viewport.width() / 2.0).max(0.0))
                .max(viewport.right() - ui.cursor().left());
            for index in range {
                let row = state.split_rows[index];
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(width, self.row_h), Sense::click());
                match row {
                    SplitRow::Hunk(hunk) => self.layout.hunk_row(
                        ui,
                        Rect::from_x_y_ranges(viewport.x_range(), rect.y_range()),
                        state,
                        hunk,
                        actions,
                    ),
                    SplitRow::Pair { hunk, left, right } => {
                        let visible = Rect::from_x_y_ranges(viewport.x_range(), rect.y_range());
                        self.pair(
                            ui,
                            visible,
                            &response,
                            state,
                            (hunk, left, right),
                            viewport.left() - rect.left(),
                        );
                    }
                }
            }
        });
    }

    /// One side-by-side row: `left` and `right` are the lines of `hunk` on each side.
    fn pair(
        &self,
        ui: &mut Ui,
        rect: Rect,
        response: &egui::Response,
        state: &mut DiffState,
        (hunk, left, right): (usize, Option<usize>, Option<usize>),
        offset: f32,
    ) {
        let layout = self.layout;
        let middle = rect.center().x.round();
        let halves = [
            (
                left,
                Rect::from_min_max(rect.min, Pos2::new(middle, rect.max.y)),
                true,
            ),
            (
                right,
                Rect::from_min_max(Pos2::new(middle + 1.0, rect.min.y), rect.max),
                false,
            ),
        ];
        let pointer = response.hover_pos();
        let clicked_left = response
            .interact_pointer_pos()
            .is_some_and(|pos| pos.x < middle);
        if let Some(shown) = right.or(left) {
            let side = if clicked_left { left } else { right };
            menu::attach(ui, response, menu::key::diff_line(hunk, shown), || {
                line_target(state, self.path, self.kind, hunk, side.unwrap_or(shown))
            });
        }
        for (line, half, is_left) in halves {
            match line {
                Some(line) => {
                    let hovered = pointer.is_some_and(|pos| half.contains(pos));
                    let hovered = hovered && state.is_change(hunk, line);
                    let content = layout.split_cell(
                        ui,
                        half,
                        state,
                        (hunk, line),
                        (is_left, hovered),
                        offset,
                    );
                    ui.set_min_width(rect.width() + (content - half.width()).max(0.0));
                    if hovered {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if response.clicked() && clicked_left == is_left {
                        state.toggle(hunk, line);
                    }
                }
                // The side a line is missing from.
                None => {
                    ui.painter().rect_filled(half, 0.0, layout.colors.empty);
                }
            }
        }
        ui.painter().vline(
            middle + 0.5,
            rect.y_range(),
            Stroke::new(1.0, layout.colors.line),
        );
    }

    /// The unified view: every line in one column, which scrolls sideways.
    fn unified(&self, ui: &mut Ui, state: &mut DiffState, actions: &mut Vec<DiffAction>) {
        let layout = self.layout;
        let total = state.rows.len();
        let content_width = layout.gutter() + (points(state.longest_line) + 2.0) * layout.char_w;
        let area = ScrollArea::both()
            .id_salt("diff-unified")
            .auto_shrink(false);
        let row = self
            .scroll_to
            .and_then(|hunk| state.rows.iter().position(|row| *row == Row::Hunk(hunk)));
        area.show_rows(ui, self.row_h, total, |ui, range| {
            if let Some(row) = row {
                design::motion::reveal_row(ui, range.start, row, self.row_h, false);
            }
            let width = content_width.max(ui.available_width());
            for index in range {
                let row = state.rows[index];
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(width, self.row_h), Sense::click());
                match row {
                    Row::Hunk(hunk) => layout.hunk_row(ui, rect, state, hunk, actions),
                    Row::Line(hunk, line) => {
                        menu::attach(ui, &response, menu::key::diff_line(hunk, line), || {
                            line_target(state, self.path, self.kind, hunk, line)
                        });
                        let hovered = response.hovered() && state.is_change(hunk, line);
                        layout.unified_line(ui, rect, state, hunk, line, hovered);
                        if hovered {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if response.clicked() {
                            state.toggle(hunk, line);
                        }
                    }
                }
            }
        });
    }
}

/// What a diff line's menu is opened on. A removed line is not in the file: it opens at
/// the start of its hunk there.
fn line_target(
    state: &DiffState,
    path: &Path,
    kind: DiffKind,
    hunk: usize,
    line: usize,
) -> menu::Target {
    let of_hunk = &state.diff.hunks[hunk];
    let shown = &of_hunk.lines[line];
    menu::Target::DiffLine {
        path: path.to_owned(),
        kind,
        hunk,
        line: Some(shown.new_no.unwrap_or(of_hunk.new_start.max(1))),
        text: shown.text.clone(),
        selected: state.selected.len(),
    }
}

/// A line of secondary text in place of the diff.
fn note(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add_space(2.0 * design::UNIT);
    ui.label(
        egui::RichText::new(text)
            .size(design::SMALL)
            .color(theme.weak_text),
    );
}
