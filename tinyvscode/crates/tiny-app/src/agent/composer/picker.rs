//! The list that opens above the chat composer for `/` and `@`: arrow keys move the
//! highlight, Enter or Tab take the highlighted row, Escape closes it until the query
//! changes. At most [`ROWS`] rows show at once, virtualized, and the list snaps open. Its
//! rows ([`row`]) are ranked once per query ([`cached`]), not on every frame.
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::{Context, Id, Key, Popup, RectAlign, Response, Ui};
use tiny_ui::design::{self, motion};

mod row;
pub(in crate::agent) use row::{Look, Row};

/// The most rows on show; more scroll.
pub(super) const ROWS: usize = 8;

/// What one list shows on this frame.
pub(super) struct List<'a> {
    pub id: Id,
    pub query: &'a str,
    /// `None` while the source still loads.
    pub rows: Option<&'a [Row]>,
    /// What an empty list says.
    pub empty: &'a str,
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
        let mut row = cursor.row.unwrap_or(0).min(count - 1);
        if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Escape) {
            cursor.dismissed = true;
            return None;
        }
        if tiny_ui::list::navigate(input, count, &mut row, tiny_ui::list::KeyScope::Arrows) {
            cursor.row = Some(row);
            cursor.follow = true;
        }
        if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Tab)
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

/// The value `build` makes for `key`, kept in the list's memory until the key changes: a
/// ranking is made once per query and source, not on every frame.
pub(super) fn cached<T: Send + Sync + 'static>(
    ctx: &Context,
    id: Id,
    key: impl Hash,
    build: impl FnOnce() -> T,
) -> Arc<T> {
    let mut hasher = std::hash::DefaultHasher::new();
    key.hash(&mut hasher);
    let key = hasher.finish();
    let id = id.with("ranked");
    if let Some((kept, value)) = ctx.data(|data| data.get_temp::<(u64, Arc<T>)>(id))
        && kept == key
    {
        return value;
    }
    let value = Arc::new(build());
    ctx.data_mut(|data| data.insert_temp(id, (key, Arc::clone(&value))));
    value
}

/// The height of `count` rows, at most [`ROWS`] of them.
fn rows_height(count: usize) -> f32 {
    let shown = u16::try_from(count.clamp(1, ROWS)).unwrap_or(1);
    design::ROW * f32::from(shown)
}

/// Draws the list above `anchor`. Returns the row the pointer took.
pub(super) fn show(host: &Ui, anchor: &Response, look: &Look, list: &List<'_>) -> Option<usize> {
    let ctx = &anchor.ctx;
    let mut cursor = load(ctx, list.id, list.query);
    if cursor.dismissed {
        return None;
    }
    // As wide as the draft: a file's folder and a skill's description need the room.
    let width = anchor.rect.width().max(design::TAB_MAX);
    let mut open = true;
    let mut picked = None;
    Popup::new(list.id.with("popup"), ctx.clone(), anchor, anchor.layer_id)
        .style(host.style().as_ref().clone())
        .align(RectAlign::TOP_START)
        .gap(design::UNIT)
        .width(width)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .open_bool(&mut open)
        .show(|ui| {
            ui.set_min_width(width);
            let shown = motion::ease(ui, list.id.with("open"), true, motion::SNAP);
            ui.set_opacity(shown);
            ui.add_space((1.0 - shown) * design::UNIT);
            let rows = match list.rows {
                Some(rows) if !rows.is_empty() => rows,
                Some(_) => return note(ui, list.empty),
                None => return note(ui, "Loading…"),
            };
            let highlight = cursor.row.unwrap_or(0).min(rows.len() - 1);
            let reveal = cursor.follow.then_some(highlight);
            let height = rows_height(rows.len());
            // The pop-up's area keeps last frame's size as this frame's room: a list that
            // opened on one "Loading…" line would stay that short. Its rows take their room.
            ui.allocate_ui(egui::vec2(width, height), |ui| {
                // The rows meet: no gap counts toward their height, so rows that fit show no
                // scroll bar.
                ui.spacing_mut().item_spacing.y = 0.0;
                let id = list.id.with("rows");
                tiny_ui::list::virtual_list(
                    ui,
                    id,
                    design::ROW,
                    rows.len(),
                    reveal,
                    Some(height),
                    |ui, range| {
                        for index in range {
                            let divided = index
                                .checked_sub(1)
                                .is_some_and(|above| rows[above].group != rows[index].group);
                            if row::paint(ui, &rows[index], index == highlight, divided, look) {
                                picked = Some(index);
                            }
                        }
                    },
                );
            });
        });
    cursor.dismissed = !open;
    cursor.follow = false;
    ctx.data_mut(|data| data.insert_temp(list.id, cursor));
    picked
}

/// A list with no rows: one row's height saying why.
fn note(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), design::ROW),
        egui::Sense::hover(),
    );
    let weak = ui.visuals().weak_text_color();
    let galley = design::label_galley(ui, text, design::TEXT, weak, rect.width());
    design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), galley);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, RawInput, epaint::Shape};

    fn has_fill(shape: &Shape, fill: Color32) -> bool {
        match shape {
            Shape::Rect(rect) => rect.fill == fill,
            // A shadowed popup paints the shadow and its frame as one group.
            Shape::Vec(shapes) => shapes.iter().any(|shape| has_fill(shape, fill)),
            _ => false,
        }
    }

    #[test]
    fn popup_frame_uses_the_composer_style() {
        let ctx = tiny_ui::typeface::test_context();
        // The native popup area has a separate egui fade driven by the window style.
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let fill = tiny_ui::theme::Theme::light().accent;
        assert_ne!(ctx.global_style().visuals.window_fill(), fill);
        let id = Id::unique("scoped-picker");
        let rows = [Row::plain("Open sample", "")];
        let look = Look::of(&tiny_ui::theme::Theme::light());
        let list = List {
            id,
            query: "/",
            rows: Some(&rows),
            empty: "No matches",
        };
        let draw = |ui: &mut Ui| {
            ui.scope(|ui| {
                ui.visuals_mut().window_fill = fill;
                let anchor = ui.label("Picker anchor");
                show(ui, &anchor, &look, &list);
            });
        };
        // The area sizes itself before drawing at its resolved position.
        let first = ctx.run_ui(RawInput::default(), draw);
        first.drop_without_applying_deltas();
        let frame = ctx.run_ui(RawInput::default(), draw);
        assert!(
            frame
                .shapes
                .iter()
                .any(|clipped| has_fill(&clipped.shape, fill))
        );
        assert_ne!(ctx.global_style().visuals.window_fill(), fill);
        frame.drop_without_applying_deltas();
    }

    #[test]
    fn a_list_that_opened_on_loading_grows_to_its_rows() {
        let ctx = tiny_ui::typeface::test_context();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let id = Id::unique("growing-picker");
        let look = Look::of(&tiny_ui::theme::Theme::dark());
        let rows: Vec<Row> = (0..7)
            .map(|at| Row::plain(format!("skill-{at}"), ""))
            .collect();
        let frame = |rows: Option<&[Row]>| {
            let list = List {
                id,
                query: "",
                rows,
                empty: "No matches",
            };
            ctx.run_ui(RawInput::default(), |ui| {
                // The composer's field spaces its items a unit apart.
                ui.spacing_mut().item_spacing.y = design::UNIT;
                let anchor = ui.label("Picker anchor");
                show(ui, &anchor, &look, &list);
            })
            .drop_without_applying_deltas();
        };
        frame(None);
        frame(None);
        for _ in 0..3 {
            frame(Some(&rows));
        }
        let area = ctx
            .memory(|memory| memory.area_rect(id.with("popup")))
            .expect("the list is open");
        assert!(
            area.height() >= rows_height(rows.len()),
            "{} rows need {}, the list is {}",
            rows.len(),
            rows_height(rows.len()),
            area.height()
        );
        assert!(
            rows_height(40) <= rows_height(ROWS),
            "at most ROWS rows show"
        );
    }

    #[test]
    fn a_ranking_is_made_once_per_key() {
        let ctx = Context::default();
        let id = Id::unique("cached-ranking");
        let mut made = 0;
        let mut rank = |key: &str| {
            cached(&ctx, id, key, || {
                made += 1;
                key.len()
            })
        };
        let first = rank("ab");
        let again = rank("ab");
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(*rank("abc"), 3);
        assert_eq!(made, 2, "the same key does not rank again");
    }
}
