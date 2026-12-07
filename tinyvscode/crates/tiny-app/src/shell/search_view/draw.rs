//! Drawing the Search view: the box with its option toggles, the status line and the
//! result list, one row per file and one per match.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Color32, FontId, Key, Margin, Pos2, Rect, RichText, ScrollArea, Stroke, Ui, Vec2,
};
use tiny_search::Match;

use super::{Asked, MIN_TYPED_CHARS, Progress, Row, SearchState, Shown, TYPING_PAUSE};
use crate::look::design::{self, IconButton};
use crate::look::theme::{Theme, mix};

/// How the result rows are drawn on this frame.
struct Look<'a> {
    theme: &'a Theme,
    body: FontId,
    small: FontId,
    /// The background of the searched text in a line.
    highlight: Color32,
    /// The width of the line-number column.
    number_w: f32,
}

/// The row of a file with `count` matches. Returns the place to open when it was clicked.
fn file_row(
    ui: &mut Ui,
    look: &Look,
    path: &Path,
    first: usize,
    count: usize,
    line: u32,
) -> Option<(PathBuf, u32)> {
    let theme = look.theme;
    let (rect, response) = design::list_row(ui, false);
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
    let tip = path.display().to_string();
    response
        .on_hover_text(tip)
        .clicked()
        .then(|| (path.to_owned(), line))
}

/// The row of match `index`: its line number and the line, with the match highlighted.
/// Returns the place to open when it was clicked.
fn match_row(
    ui: &mut Ui,
    look: &Look,
    index: usize,
    found: &Match,
    shown: Shown,
) -> Option<(PathBuf, u32)> {
    let theme = look.theme;
    let (rect, response) = design::list_row(ui, false);
    let key = crate::shell::menu::key::search(index, false);
    crate::shell::menu::attach_row(ui, &response, key, || {
        crate::shell::menu::Target::SearchMatch {
            path: found.path.clone(),
            line: found.line,
            text: found.text.clone(),
        }
    });
    // The line number, right-aligned in a column of its own so the texts line up.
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

    /// Search as the user types, once the box has been quiet for a moment.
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

    /// A failed search's problem, and the summary line (or, before any search, what is
    /// searched).
    fn status(&self, ui: &mut Ui, theme: &Theme) {
        if let Progress::Failed(problem) = &self.progress {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        let line = match self.summary_line() {
            Some(line) => Some(line),
            None if matches!(self.progress, Progress::Idle) => Some(
                "Searches text files, including hidden ones. Ignored and binary files are \
                 skipped."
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

    /// The results, grouped by file; only the rows on show are drawn.
    fn results_list(&self, ui: &mut Ui, theme: &Theme, asked: &mut Asked) {
        // The line-number column fits the widest number in the results.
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
        design::tight(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show_rows(
                ui,
                design::ROW,
                self.rows.len(),
                |ui, range| {
                    for row in &self.rows[range] {
                        let open = match *row {
                            Row::File { first, count } => {
                                let found = &self.results[first];
                                file_row(ui, &look, &found.path, first, count, found.line)
                            }
                            Row::Match(index) => {
                                match_row(ui, &look, index, &self.results[index], self.shown[index])
                            }
                        };
                        if open.is_some() {
                            asked.open = open;
                        }
                    }
                },
            );
        });
    }

    /// The search box, with the three options as toggles inside its right end.
    fn search_box(&mut self, ui: &mut Ui, theme: &Theme, asked: &mut Asked) {
        let toggles = 3.0 * design::ICON_BUTTON + design::UNIT;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "three icon buttons and two units are 68 points, well inside i8"
        )]
        let right = (toggles + design::UNIT) as i8;
        let margin = Margin {
            left: design::PAD,
            right,
            top: 3,
            bottom: 3,
        };
        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.query.text)
                .hint_text("Search")
                .margin(margin)
                .desired_width(f32::INFINITY),
        );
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
        let mut right = edit.rect.right() - design::UNIT / 2.0;
        // Right to left: regular expression, whole word, match case.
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
                Pos2::new(right - design::ICON_BUTTON / 2.0, edit.rect.center().y),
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
                // "ab" with a line under it: whole words.
                let y = at.center().y + design::SMALL / 2.0;
                let half = design::SMALL / 2.0;
                ui.painter().hline(
                    at.center().x - half..=at.center().x + half,
                    y,
                    Stroke::new(1.0, theme.weak_text),
                );
            }
        }
    }
}
