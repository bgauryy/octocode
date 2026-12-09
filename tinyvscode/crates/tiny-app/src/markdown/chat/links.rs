//! One clickable hit area per visible row of a wrapped Markdown link.
use super::ChatContent;
use egui::{Galley, Id, Pos2, Rect, Sense, Ui, WidgetInfo};
use std::ops::Range;

pub(crate) fn link_widgets(
    ui: &Ui,
    galley: &Galley,
    origin: Pos2,
    id: Id,
    links: &[(Range<usize>, String)],
    chat: &mut ChatContent,
) {
    if links.is_empty() {
        return;
    }
    let mut first = 0;
    let mut n = 0;
    for (row_index, row) in galley.rows.iter().enumerate() {
        let end = first + row.glyphs.len();
        while n < links.len() && links[n].0.end <= first {
            n += 1;
        }
        let row_rect = row.rect().translate(origin.to_vec2());
        if row_rect.top() > ui.clip_rect().bottom() || n == links.len() {
            break;
        }
        if !ui.is_rect_visible(row_rect) {
            first = end + usize::from(row.ends_with_newline);
            continue;
        }
        for (offset, (range, href)) in links[n..]
            .iter()
            .take_while(|(range, _)| range.start < end)
            .enumerate()
        {
            let left = range.start.max(first);
            let right = range.end.min(end);
            if left < right {
                let x = |i: usize| row.glyphs.get(i - first).map_or(row.size.x, |g| g.pos.x);
                let pos = origin + row.pos.to_vec2();
                let rect = Rect::from_min_max(
                    pos + egui::vec2(x(left), 0.0),
                    pos + egui::vec2(x(right), row.height()),
                );
                let hit = ui
                    .interact(rect, id.with((row_index, n + offset)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(href);
                hit.widget_info(|| WidgetInfo::labeled(egui::Role::Link, true, href));
                if crate::shell::smoke::is_active() && ui.is_rect_visible(rect) {
                    crate::shell::smoke::publish_button(
                        ui.ctx(),
                        &format!("chat-link:{href}"),
                        rect,
                    );
                }
                if hit.clicked() {
                    chat.clicked = Some(href.clone());
                }
            }
        }
        first = end + usize::from(row.ends_with_newline);
    }
}
