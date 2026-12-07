//! Drawing one toast, its buttons and a history row.

use eframe::egui::{
    self, Align, Color32, Frame, Label, Layout, Margin, Popup, ProgressBar, RectAlign, RichText,
    Spinner, Ui, Vec2,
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

/// Whether the button at `at` is drawn on the toast: the first [`MAX_PRIMARY`] primary ones.
pub(super) fn on_toast(buttons: &[Button], at: usize) -> bool {
    buttons[at].primary && buttons[..at].iter().filter(|b| b.primary).count() < MAX_PRIMARY
}

/// A strip in the level's color along the left edge of `rect`.
fn level_strip(ui: &Ui, rect: egui::Rect, color: Color32) {
    let strip = egui::Rect::from_min_max(
        rect.left_top(),
        egui::pos2(rect.left() + design::MARK, rect.bottom()),
    );
    ui.painter().rect_filled(strip, 0.0, color);
}

pub(super) fn toast(ui: &mut Ui, theme: &Theme, n: &Notification, events: &mut Vec<Event>) {
    let color = level_color(ui, theme, n.level);
    let frame = Frame::window(ui.style()).inner_margin(Margin::same(design::PAD));
    let shown = frame.show(ui, |ui| {
        ui.set_width(design::DIALOG_WIDTH);
        ui.spacing_mut().item_spacing.y = design::UNIT;
        ui.horizontal_top(|ui| {
            ui.scope(|ui| {
                ui.set_width(design::DIALOG_WIDTH - design::ICON_BUTTON - design::UNIT);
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
                        ui.add(Spinner::new().size(design::ICON).color(theme.accent));
                        ui.add(Label::new(line).truncate());
                    });
                }
            }
        }
        if !n.buttons.is_empty() {
            buttons(ui, theme, n, events);
        }
    });
    level_strip(ui, shown.response.rect, color);
}

/// The buttons of a toast, at its right: up to [`MAX_PRIMARY`] drawn, the first filled with the
/// accent, and the rest under "More".
fn buttons(ui: &mut Ui, theme: &Theme, n: &Notification, events: &mut Vec<Event>) {
    let count = n.buttons.len();
    let first = (0..count).find(|&at| on_toast(&n.buttons, at));
    // One row as high as a button: an unbounded right-to-left layout would take the whole
    // height of the toasts' area.
    let row = Vec2::new(ui.available_width(), design::BUTTON);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0 * design::UNIT;
        if (0..count).any(|at| !on_toast(&n.buttons, at)) {
            let more = ui.add(IconButton::new(icons::MORE, "More"));
            Popup::menu(&more).align(RectAlign::TOP_END).show(|ui| {
                ui.set_min_width(design::MENU_WIDTH);
                for button in (0..count)
                    .filter(|&at| !on_toast(&n.buttons, at))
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
        for at in (0..count).rev().filter(|&at| on_toast(&n.buttons, at)) {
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
    level_strip(ui, rect, level_color(ui, theme, n.level));
    let first_line = n
        .body
        .as_deref()
        .and_then(|body| body.lines().next())
        .unwrap_or_default();
    let job = design::row_text(
        ui,
        &[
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
