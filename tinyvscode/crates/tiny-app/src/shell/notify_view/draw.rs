//! Drawing one toast, its buttons and a history row.

use eframe::egui::{
    Align, Color32, Frame, Label, Layout, Margin, Popup, ProgressBar, RectAlign, RichText, Spinner,
    Ui, Vec2,
};
use tiny_notify::{Button, Level, Notification};

use super::{Event, MAX_PRIMARY};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::look::theme::Theme;

fn level_color(ui: &Ui, theme: &Theme, level: Level) -> Color32 {
    match level {
        Level::Info => theme.accent,
        Level::Success => theme.added,
        Level::Warning => ui.visuals().warn_fg_color,
        Level::Error => ui.visuals().error_fg_color,
    }
}

/// Whether the button at `at` is drawn on the toast: the first `fit` primary ones, and never
/// more than [`MAX_PRIMARY`].
pub(super) fn on_toast(buttons: &[Button], at: usize, fit: usize) -> bool {
    buttons[at].primary && buttons[..at].iter().filter(|b| b.primary).count() < fit.min(MAX_PRIMARY)
}

/// How many buttons of `widths` (in order) fit on one row `width` wide, with `gap` between
/// them and room for the "More" button (`more` wide, plus a gap) whenever one goes under it.
/// `under_more` says whether some button goes under "More" anyway. At least one fits, so a
/// toast always offers its first answer.
pub(super) fn fit_count(
    widths: impl ExactSizeIterator<Item = f32>,
    under_more: bool,
    width: f32,
    gap: f32,
    more: f32,
) -> usize {
    let total = widths.len();
    let (mut used, mut fit) = (0.0, 0);
    for button in widths {
        let next = if fit == 0 {
            button
        } else {
            used + gap + button
        };
        let reserve = if under_more || fit + 1 < total {
            gap + more
        } else {
            0.0
        };
        if fit > 0 && next + reserve > width {
            break;
        }
        (used, fit) = (next, fit + 1);
    }
    fit
}

/// How many of the toast's buttons fit on its row: a row wider than the toast would push the
/// toast's frame out to the left of its text.
fn fitting(ui: &Ui, n: &Notification, width: f32, gap: f32) -> usize {
    // A button is its label plus the button padding at each side (`design::apply`).
    let padding = 2.0 * ui.spacing().button_padding.x;
    let color = ui.visuals().text_color();
    let (mut widths, mut len) = ([0.0; MAX_PRIMARY], 0);
    for at in (0..n.buttons.len()).filter(|&at| on_toast(&n.buttons, at, MAX_PRIMARY)) {
        let label = &n.buttons[at].label;
        widths[len] = design::label_galley(ui, label, design::TEXT, color, f32::INFINITY)
            .size()
            .x
            + padding;
        len += 1;
    }
    let under_more = (0..n.buttons.len()).any(|at| !on_toast(&n.buttons, at, MAX_PRIMARY));
    let widths = widths[..len].iter().copied();
    fit_count(widths, under_more, width, gap, design::ICON_BUTTON)
}

/// The glyph that says a notification is not plain information, in the level's color.
fn level_glyph(level: Level) -> Option<&'static str> {
    match level {
        Level::Info => None,
        Level::Success => Some(icons::CHECK),
        Level::Warning => Some(icons::WARNING),
        Level::Error => Some(icons::ERROR),
    }
}

pub(super) fn toast(ui: &mut Ui, theme: &Theme, n: &Notification, events: &mut Vec<Event>) {
    let color = level_color(ui, theme, n.level);
    let frame = Frame::window(ui.style()).inner_margin(Margin::same(design::PAD));
    frame.show(ui, |ui| {
        let width = design::TOAST_WIDTH - 2.0 * f32::from(design::PAD);
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = design::UNIT;
        ui.horizontal_top(|ui| {
            // The title is centered on the close button's row, so a one-line title and its ×
            // share a middle; a longer title wraps down from there.
            let title = Vec2::new(
                width - design::ICON_BUTTON - design::UNIT,
                design::ICON_BUTTON,
            );
            ui.allocate_ui_with_layout(title, Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(title.x);
                if let Some(glyph) = level_glyph(n.level) {
                    ui.label(RichText::new(glyph).size(design::ICON).color(color));
                }
                ui.add(
                    Label::new(
                        RichText::new(&n.title)
                            .size(design::TEXT)
                            .color(theme.text)
                            .strong(),
                    )
                    .wrap(),
                );
            });
            if ui.add(IconButton::new(icons::CLOSE, "Dismiss")).clicked() {
                events.push(Event::Dismiss { key: n.key.clone() });
            }
        });
        if let Some(body) = &n.body {
            ui.add(
                Label::new(
                    RichText::new(body)
                        .size(design::SMALL)
                        .line_height(Some(design::SMALL_LINE))
                        .color(theme.weak_text),
                )
                .wrap(),
            );
        }
        if let Some(progress) = &n.progress {
            let line = progress.line().lines().last().unwrap_or_default();
            let line = RichText::new(line)
                .size(design::SMALL)
                .color(theme.weak_text);
            match progress.fraction() {
                Some(done) => {
                    ui.add(
                        ProgressBar::new(done)
                            .desired_height(design::UNIT)
                            .fill(theme.accent),
                    );
                    ui.add(Label::new(line).truncate());
                }
                None => {
                    ui.horizontal(|ui| {
                        // A spinner repaints every frame; reduced motion shows a still glyph.
                        if design::motion::reduce_motion_enabled() {
                            ui.label(
                                RichText::new(icons::SYNC)
                                    .size(design::ICON)
                                    .color(theme.accent),
                            );
                        } else {
                            ui.add(Spinner::new().size(design::ICON).color(theme.accent));
                        }
                        ui.add(Label::new(line).truncate());
                    });
                }
            }
        }
        if !n.buttons.is_empty() {
            ui.add_space(design::UNIT);
            buttons(ui, theme, n, events);
        }
    });
}

/// The buttons of a toast, at its right: up to [`MAX_PRIMARY`] drawn, as many as fit on the
/// row, the first filled with the accent, and the rest under "More".
fn buttons(ui: &mut Ui, theme: &Theme, n: &Notification, events: &mut Vec<Event>) {
    let count = n.buttons.len();
    let gap = 2.0 * design::UNIT;
    let fit = fitting(ui, n, ui.available_width(), gap);
    let first = (0..count).find(|&at| on_toast(&n.buttons, at, fit));
    // One row as high as a button: an unbounded right-to-left layout would take the whole
    // height of the toasts' area.
    let row = Vec2::new(ui.available_width(), design::BUTTON);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap;
        if (0..count).any(|at| !on_toast(&n.buttons, at, fit)) {
            let more = ui.add(IconButton::new(icons::MORE, "More"));
            Popup::menu(&more).align(RectAlign::TOP_END).show(|ui| {
                ui.set_min_width(design::MENU_WIDTH);
                for button in (0..count)
                    .filter(|&at| !on_toast(&n.buttons, at, fit))
                    .map(|at| &n.buttons[at])
                {
                    if ui.button(button.label.as_str()).clicked() {
                        events.push(Event::Click {
                            key: n.key.clone(),
                            button: button.id.clone(),
                        });
                    }
                }
            });
        }
        // Right to left: the last one first, so the first ends up leftmost.
        for at in (0..count).rev().filter(|&at| on_toast(&n.buttons, at, fit)) {
            let button = &n.buttons[at];
            let response = if Some(at) == first {
                design::primary_button(ui, &button.label, theme.on_accent(), 0.0)
            } else {
                design::button(ui, &button.label)
            };
            crate::shell::smoke::publish_button(ui.ctx(), &button.label, response.rect);
            if response.clicked() {
                events.push(Event::Click {
                    key: n.key.clone(),
                    button: button.id.clone(),
                });
            }
        }
    });
}

/// One row of the history: a strip in the level's color, the title, and the body's first line;
/// the whole body in the tooltip.
pub(super) fn history_row(ui: &mut Ui, theme: &Theme, n: &Notification) {
    let (rect, response) = design::list_row(ui, false);
    let first_line = n
        .body
        .as_deref()
        .and_then(|body| body.lines().next())
        .unwrap_or_default();
    let job = design::row_text(
        ui,
        &[
            (
                level_glyph(n.level).unwrap_or_default(),
                level_color(ui, theme, n.level),
            ),
            (n.title.as_str(), theme.text),
            (first_line, theme.weak_text),
        ],
    );
    let left = rect.left() + f32::from(design::PAD);
    let galley = design::one_line(ui, job, rect.right() - left);
    design::paint_left(ui, rect, left, galley);
    if let Some(body) = &n.body {
        response.on_hover_text(body.as_str());
    }
}
