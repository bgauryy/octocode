//! Drawing the Search view: Find/Replace boxes, include/exclude globs, and grouped result rows.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Color32, FontId, Key, Margin, Pos2, Rect, RichText, ScrollArea, Stroke, Ui, Vec2,
};
use tiny_search::Match;

use super::{Asked, MIN_TYPED_CHARS, Progress, Row, SearchState, Shown, TYPING_PAUSE};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::look::theme::{Theme, mix};

struct Look<'a> {
    theme: &'a Theme,
    body: FontId,
    small: FontId,
    highlight: Color32,
    number_w: f32,
}

fn file_row(
    ui: &mut Ui,
    look: &Look,
    path: &Path,
    first: usize,
    count: usize,
    line: u32,
    selected: bool,
) -> Option<(PathBuf, u32)> {
    let theme = look.theme;
    let (rect, response) = design::list_row(ui, selected);
    let key = crate::shell::menu::key::search(first, true);
    crate::shell::menu::attach_row(ui, &response, key, || crate::shell::menu::Target::File {
        path: path.to_owned(),
    });
    let pill = design::pill(
        ui,
        rect.right() - f32::from(design::PAD),
        rect.center().y,
        count,
    );
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let folder = path
        .parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default();
    let mut job = LayoutJob::default();
    job.append(
        &name,
        0.0,
        TextFormat::simple(look.body.clone(), theme.text),
    );
    job.append(
        &folder,
        2.0 * design::UNIT,
        TextFormat::simple(look.small.clone(), theme.weak_text),
    );
    let left = rect.left() + 2.5 * design::UNIT;
    let galley = design::one_line(ui, job, pill.left() - design::UNIT - left);
    design::paint_left(ui, rect, left, galley);
    response
        .on_hover_text(path.display().to_string())
        .clicked()
        .then(|| (path.to_owned(), line))
}

fn match_row(
    ui: &mut Ui,
    look: &Look,
    index: usize,
    found: &Match,
    shown: Shown,
    selected: bool,
) -> Option<(PathBuf, u32)> {
    let theme = look.theme;
    let (rect, response) = design::list_row(ui, selected);
    let key = crate::shell::menu::key::search(index, false);
    crate::shell::menu::attach_row(ui, &response, key, || {
        crate::shell::menu::Target::SearchMatch {
            path: found.path.clone(),
            line: found.line,
            text: found.text.clone(),
        }
    });
    let number = design::label_galley(
        ui,
        &found.line.to_string(),
        design::SMALL,
        theme.weak_text,
        f32::INFINITY,
    );
    let column = rect.left() + 2.5 * design::UNIT + look.number_w;
    design::paint_left(ui, rect, column - number.size().x, number);
    let mut job = LayoutJob::default();
    let plain = TextFormat::simple(look.body.clone(), theme.text);
    let text = &found.text;
    let lead = if shown.from > text.len() - text.trim_start().len() {
        "…"
    } else {
        ""
    };
    match shown.hit.filter(|(at, _)| *at >= shown.from) {
        Some((at, end)) => {
            job.append(
                &format!("{lead}{}", &text[shown.from..at]),
                0.0,
                plain.clone(),
            );
            let mut hit = plain.clone();
            hit.background = look.highlight;
            job.append(&text[at..end], 0.0, hit);
            job.append(text[end..].trim_end(), 0.0, plain);
        }
        None => job.append(
            &format!("{lead}{}", text[shown.from..].trim_end()),
            0.0,
            plain,
        ),
    }
    let left = column + 2.0 * design::UNIT;
    let galley = design::one_line(ui, job, rect.right() - f32::from(design::PAD) - left);
    design::paint_left(ui, rect, left, galley);
    response.clicked().then(|| (found.path.clone(), found.line))
}

impl SearchState {
    pub fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Asked {
        let mut asked = Asked::default();
        ui.spacing_mut().item_spacing.y = design::UNIT;
        design::padded(ui, |ui| self.search_box(ui, theme, &mut asked));
        self.search_when_quiet(ui, &mut asked);
        design::padded(ui, |ui| self.status(ui, theme));
        self.results_list(ui, theme, &mut asked);
        asked
    }

    fn search_when_quiet(&mut self, ui: &Ui, asked: &mut Asked) {
        let Some(at) = self.typed_at else {
            return;
        };
        let long_enough = self.query.text.trim().chars().count() >= MIN_TYPED_CHARS
            || self.query.text.trim().is_empty();
        match TYPING_PAUSE.checked_sub(at.elapsed()) {
            None if long_enough => asked.search = true,
            None => self.typed_at = None,
            Some(left) => ui.ctx().request_repaint_after(left),
        }
    }

    fn status(&self, ui: &mut Ui, theme: &Theme) {
        if let Progress::Failed(problem) = &self.progress {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        let line = match self.summary_line() {
            Some(line) => Some(line),
            None if matches!(self.progress, Progress::Idle) => Some(
                "Searches text files, including hidden ones. Ignored and binary files are skipped."
                    .to_owned(),
            ),
            None => None,
        };
        if let Some(line) = line {
            ui.add(
                egui::Label::new(
                    RichText::new(line)
                        .size(design::SMALL)
                        .color(theme.weak_text),
                )
                .wrap(),
            );
        }
    }

    fn results_list(&mut self, ui: &mut Ui, theme: &Theme, asked: &mut Asked) {
        let row_len = self.rows.len();
        self.cursor = self.cursor.min(row_len.saturating_sub(1));
        let step = (row_len > 0 && crate::shell::list_nav::panel_has_keys(ui, "search"))
            .then(|| {
                crate::shell::list_nav::consume_vertical_nav(ui.ctx(), row_len, &mut self.cursor)
            })
            .flatten();
        let moved = step.as_ref().is_some_and(|s| s.moved);
        if step.is_some_and(|s| s.activated) {
            asked.open = match self.rows[self.cursor] {
                Row::File { first, .. } => {
                    self.results.get(first).map(|f| (f.path.clone(), f.line))
                }
                Row::Match(idx) => self.results.get(idx).map(|f| (f.path.clone(), f.line)),
            };
        }
        let digits = self.highest_line;
        let number_w = design::label_galley(
            ui,
            &"0".repeat(digits.to_string().len().max(2)),
            design::SMALL,
            theme.weak_text,
            f32::INFINITY,
        )
        .size()
        .x;
        let look = Look {
            theme,
            body: egui::TextStyle::Body.resolve(ui.style()),
            small: FontId::proportional(design::SMALL),
            highlight: mix(
                theme.panel,
                theme.accent,
                if theme.dark { 0.45 } else { 0.25 },
            ),
            number_w,
        };
        let selected_row = self.cursor;
        let mut clicked_row = None;
        design::tight(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show_rows(
                ui,
                design::ROW,
                row_len,
                |ui, range| {
                    if moved {
                        // A key moved the cursor: keep its row in view.
                        design::motion::reveal_row(
                            ui,
                            range.start,
                            selected_row,
                            design::ROW,
                            false,
                        );
                    }
                    for row_idx in range {
                        let selected = row_idx == selected_row;
                        let open = match self.rows[row_idx] {
                            Row::File { first, count } => {
                                let found = &self.results[first];
                                file_row(ui, &look, &found.path, first, count, found.line, selected)
                            }
                            Row::Match(index) => match_row(
                                ui,
                                &look,
                                index,
                                &self.results[index],
                                self.shown[index],
                                selected,
                            ),
                        };
                        if open.is_some() {
                            clicked_row = Some(row_idx);
                            asked.open = open;
                        }
                    }
                },
            );
        });
        if let Some(idx) = clicked_row {
            self.cursor = idx;
        }
    }

    fn search_box(&mut self, ui: &mut Ui, theme: &Theme, asked: &mut Asked) {
        let toggles = 3.0 * design::ICON_BUTTON + design::UNIT;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "three icon buttons and two units are 68 points, well inside i8"
        )]
        let right_margin = (toggles + design::UNIT) as i8;
        let margin = Margin {
            left: design::PAD,
            right: right_margin,
            top: 3,
            bottom: 3,
        };
        let mut edit_rect = Rect::NOTHING;
        ui.horizontal(|ui| {
            let toggle_lbl = if self.show_replace {
                icons::EXPANDED
            } else {
                icons::COLLAPSED
            };
            if ui
                .add(IconButton::new(toggle_lbl, "Toggle Replace in Files"))
                .clicked()
            {
                self.show_replace = !self.show_replace;
            }
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.query.text)
                    .hint_text("Search")
                    .margin(margin)
                    .desired_width(f32::INFINITY),
            );
            edit_rect = edit.rect;
            if std::mem::take(&mut self.focus) {
                edit.request_focus();
            }
            if edit.changed() {
                self.typed_at = Some(Instant::now());
            }
            if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                asked.search = true;
                edit.request_focus();
            }
        });

        let mut right = edit_rect.right() - design::UNIT / 2.0;
        for (index, (flag, label, meaning)) in [
            (&mut self.query.regex, ".*", "Use regular expression"),
            (&mut self.query.whole_word, "ab", "Match whole word"),
            (
                &mut self.query.match_case,
                "Aa",
                "Match case (off: case is ignored unless you type a capital)",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let at = Rect::from_center_size(
                Pos2::new(right - design::ICON_BUTTON / 2.0, edit_rect.center().y),
                Vec2::splat(design::ICON_BUTTON - design::UNIT / 2.0),
            );
            right -= design::ICON_BUTTON;
            if ui
                .put(at, IconButton::toggle(label, meaning, *flag))
                .clicked()
            {
                *flag = !*flag;
                asked.search = true;
            }
            if index == 1 {
                let y = at.center().y + design::SMALL / 2.0;
                let half = design::SMALL / 2.0;
                ui.painter().hline(
                    at.center().x - half..=at.center().x + half,
                    y,
                    Stroke::new(1.0, theme.weak_text),
                );
            }
        }

        self.draw_replace_and_filters(ui, asked);
    }

    fn draw_replace_and_filters(&mut self, ui: &mut Ui, asked: &mut Asked) {
        if self.show_replace {
            ui.horizontal(|ui| {
                ui.add_space(design::ICON_BUTTON + design::UNIT);
                ui.add(
                    egui::TextEdit::singleline(&mut self.replace_text)
                        .hint_text("Replace")
                        .desired_width((ui.available_width() - 84.0).max(60.0)),
                );
                if ui
                    .add_enabled(!self.results.is_empty(), egui::Button::new("Replace All"))
                    .on_hover_text("Replace all matches across matched files")
                    .clicked()
                {
                    asked.replace_all = true;
                }
            });
        }
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.include_files)
                    .hint_text("files to include (e.g. src/**/*.rs)")
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.typed_at = Some(Instant::now());
        }
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.exclude_files)
                    .hint_text("files to exclude (e.g. target/**, *.lock)")
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.typed_at = Some(Instant::now());
        }
    }
}
