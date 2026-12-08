//! Painting the laid-out blocks: the only part of the view that runs every frame.

use std::sync::Arc;

use eframe::egui::{
    Align, CornerRadius, Galley, Label, Layout, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2,
};

use super::{CODE_PAD, Kind, MdView, QUOTE};
use crate::look::design::{MARK, RADIUS, UNIT};

impl MdView {
    pub(super) fn paint(&mut self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(self.size, Sense::hover());
        #[cfg(test)]
        self.painted.clear();
        if self.blocks.is_empty() || !ui.is_rect_visible(rect) {
            return response;
        }
        let line = crate::look::design::line_color(ui);
        let fill = self
            .parsed
            .as_ref()
            .map_or(line, |(_, look)| look.code_fill);
        let text = ui.visuals().text_color();
        let mut quote_above = 0;
        for (index, (block, laid)) in self.blocks.iter_mut().zip(&self.laid).enumerate() {
            let area = Rect::from_min_size(
                rect.min + Vec2::new(laid.indent, laid.top),
                Vec2::new(rect.width() - laid.indent, laid.height),
            );
            // Quote bars run on through the gap above when the block above is quoted too.
            for level in 0..block.quote {
                let top = if level < quote_above {
                    area.top() - block.gap
                } else {
                    area.top()
                };
                let x = rect.left() + f32::from(level) * QUOTE + MARK / 2.0;
                ui.painter()
                    .vline(x, top..=area.bottom(), Stroke::new(MARK, line));
            }
            quote_above = block.quote;
            if !ui.is_rect_visible(area) {
                continue;
            }
            if let Some(marker) = &laid.marker {
                let at = area.left_top() - Vec2::new(UNIT + marker.size().x, 0.0);
                ui.painter().galley(at, Arc::clone(marker), text);
            }
            let mut at = area.min;
            match block.kind {
                Kind::Rule => {
                    ui.painter()
                        .hline(area.x_range(), area.center().y, Stroke::new(1.0, line));
                    continue;
                }
                Kind::Code => {
                    ui.painter()
                        .rect_filled(area, CornerRadius::same(RADIUS), fill);
                    at += Vec2::splat(CODE_PAD);
                }
                Kind::Text => {}
            }
            if let Some(diagram) = &mut block.diagram
                && diagram.valid == Some(true)
            {
                let mut region = area.shrink(CODE_PAD);
                if diagram.toggle(ui, response.id.with((index, "diagram-toggle")), &mut region) {
                    self.laid_at = None;
                }
                at.y = region.top();
                if laid.diagram {
                    diagram.paint(ui, response.id.with((index, "diagram")), region);
                    continue;
                }
            }
            for (piece, galley) in laid.galleys.iter().enumerate() {
                let place = Rect::from_min_size(at, galley.size());
                at.y += galley.size().y;
                if !ui.is_rect_visible(place) {
                    continue;
                }
                // An id of its own, not the next automatic one: which blocks are on screen
                // must not change it, or a selection would jump while scrolling.
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .scope_id(response.id.with((index, piece)))
                        .max_rect(place)
                        .layout(Layout::top_down(Align::Min)),
                );
                let label = child.add(Label::new(Arc::clone(galley)).selectable(true));
                #[cfg(test)]
                self.painted.push((index, piece, label.id));
                let hovered_link = label.hover_pos().and_then(|pointer| {
                    let index = char_at(galley, pointer - place.min);
                    block.links.iter().find(|(chars, _)| chars.contains(&index))
                });
                if let Some((_, url)) = hovered_link {
                    label.on_hover_text_at_pointer(url.as_str());
                }
            }
        }
        response
    }
}

/// The character under `pos`, a point in `galley`. The galley gives the nearest place between
/// characters, which over the right half of a glyph is the start of the next one: step back.
pub(super) fn char_at(galley: &Galley, pos: Vec2) -> usize {
    let cursor = galley.cursor_from_pos(pos);
    let index = cursor.index.0;
    if index > 0 && galley.pos_from_cursor(cursor).min.x > pos.x {
        index - 1
    } else {
        index
    }
}
