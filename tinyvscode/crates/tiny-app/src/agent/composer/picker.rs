//! The list that opens above the chat composer for `/` and `@`: arrow keys move the
//! highlight, Enter or Tab take the highlighted row, Escape closes it until the query
//! changes. At most [`ROWS`] rows show at once, virtualized, and the list snaps open.
use egui::{Context, Id, Key, Popup, RectAlign, Response, Ui};
use tiny_ui::design::{self, motion};

use crate::shell::smoke::publish_button;

/// The most rows on show; more scroll.
pub(super) const ROWS: usize = 8;

/// One row: a name, and a line that says what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub title: String,
    pub detail: String,
}

/// The highlight of one list, kept per draft between frames.
#[derive(Debug, Clone, Default)]
struct Cursor {
    query: String,
    row: Option<usize>,
    dismissed: bool,
    follow: bool,
}

fn load(ctx: &Context, id: Id, query: &str) -> Cursor {
    let cursor = ctx.data(|data| data.get_temp::<Cursor>(id));
    match cursor {
        Some(cursor) if cursor.query == query => cursor,
        _ => Cursor {
            query: query.to_owned(),
            ..Cursor::default()
        },
    }
}

/// Whether the list for `query` is closed by Escape.
pub(super) fn dismissed(ctx: &Context, id: Id, query: &str) -> bool {
    load(ctx, id, query).dismissed
}

/// The highlighted row of a list of `count` rows.
pub(super) fn highlighted(ctx: &Context, id: Id, query: &str, count: usize) -> Option<usize> {
    let cursor = load(ctx, id, query);
    (count > 0 && !cursor.dismissed).then(|| cursor.row.unwrap_or(0).min(count - 1))
}

/// Reads the list's keys before the text field sees them. Returns the row Enter or Tab took.
/// `takes_enter` says whether Enter on the unmoved highlight takes it: a row that would
/// leave the draft as it is lets Enter send instead.
pub(super) fn keys(
    ctx: &Context,
    id: Id,
    query: &str,
    count: usize,
    takes_enter: bool,
) -> Option<usize> {
    let mut cursor = load(ctx, id, query);
    if cursor.dismissed || count == 0 {
        return None;
    }
    let picked = ctx.input_mut(|input| {
        let row = cursor.row.unwrap_or(0).min(count - 1);
        if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Escape) {
            cursor.dismissed = true;
        } else if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::ArrowDown) {
            cursor.row = Some(
                cursor
                    .row
                    .map_or(usize::from(count > 1), |r| (r + 1) % count),
            );
            cursor.follow = true;
        } else if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::ArrowUp) {
            cursor.row = Some(cursor.row.map_or(count - 1, |r| (r + count - 1) % count));
            cursor.follow = true;
        } else if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Tab)
            || ((takes_enter || cursor.row.is_some())
                && tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Enter))
        {
            return Some(row);
        }
        None
    });
    ctx.data_mut(|data| data.insert_temp(id, cursor));
    picked
}

/// Keeps the open animation's state while no list is open, so the next one snaps open.
pub(super) fn closed(ui: &Ui, id: Id) {
    motion::ease(ui, id.with("open"), false, motion::SNAP);
}

/// Draws the list above `anchor`. `rows` is `None` while the source still loads; `empty` is
/// what an empty list says. Returns the row the pointer took.
pub(super) fn show(
    anchor: &Response,
    id: Id,
    query: &str,
    rows: Option<&[Row]>,
    empty: &str,
) -> Option<usize> {
    let ctx = &anchor.ctx;
    let mut cursor = load(ctx, id, query);
    if cursor.dismissed {
        return None;
    }
    let width = anchor.rect.width().min(design::TAB_MAX * 2.0);
    let mut open = true;
    let mut picked = None;
    Popup::new(id.with("popup"), ctx.clone(), anchor, anchor.layer_id)
        .align(RectAlign::TOP_START)
        .gap(design::UNIT)
        .width(width)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .open_bool(&mut open)
        .show(|ui| {
            ui.set_min_width(width);
            let shown = motion::ease(ui, id.with("open"), true, motion::SNAP);
            ui.set_opacity(shown);
            ui.add_space((1.0 - shown) * design::UNIT);
            let Some(rows) = rows else {
                ui.weak("Loading…");
                return;
            };
            if rows.is_empty() {
                ui.weak(empty);
                return;
            }
            let lit = cursor.row.unwrap_or(0).min(rows.len() - 1);
            let reveal = cursor.follow.then_some(lit);
            let max = Some(design::ROW * f32::from(u8::try_from(ROWS).unwrap_or(u8::MAX)));
            tiny_ui::list::virtual_list(
                ui,
                id.with("rows"),
                design::ROW,
                rows.len(),
                reveal,
                max,
                |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for index in range {
                        if row(ui, &rows[index], index == lit) {
                            picked = Some(index);
                        }
                    }
                },
            );
        });
    cursor.dismissed = !open;
    cursor.follow = false;
    ctx.data_mut(|data| data.insert_temp(id, cursor));
    picked
}

fn row(ui: &mut Ui, row: &Row, lit: bool) -> bool {
    let visuals = ui.visuals();
    let mut job = egui::text::LayoutJob::default();
    let font = egui::FontId::proportional(design::TEXT);
    job.append(
        &row.title,
        0.0,
        egui::TextFormat::simple(font.clone(), visuals.text_color()),
    );
    if !row.detail.is_empty() {
        job.append(
            &row.detail,
            2.0 * design::UNIT,
            egui::TextFormat::simple(font, visuals.weak_text_color()),
        );
    }
    let response = ui
        .add(
            egui::Button::selectable(lit, job)
                .min_size(egui::vec2(ui.available_width(), design::ROW))
                .truncate(),
        )
        .on_hover_text(if row.detail.is_empty() {
            &row.title
        } else {
            &row.detail
        });
    publish_button(ui.ctx(), &row.title, response.rect);
    response.clicked()
}
