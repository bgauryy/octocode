//! Laying the blocks out at a width: once per width, never per frame.

use eframe::egui::{Ui, Vec2};

use super::{CODE_PAD, Kind, Laid, MARKER, MdView, QUOTE, RULE};
use tiny_ui::design::UNIT;

impl MdView {
    pub(super) fn lay_out(&mut self, ui: &mut Ui, width: f32) {
        let painter = ui.painter().clone();
        let code_pad = self
            .parsed
            .as_ref()
            .map_or(CODE_PAD, |(_, look)| look.code_padding());
        let markers: Vec<_> = self
            .blocks
            .iter()
            .map(|block| block.marker.clone().map(|job| painter.layout_job(job)))
            .collect();
        // Each list's column is wide enough for its widest marker ("100." as well as "•").
        let lists = self.blocks.iter().flat_map(|block| &block.lists).max();
        let mut columns = vec![MARKER; lists.map_or(0, |last| last + 1)];
        for (block, marker) in self.blocks.iter().zip(&markers) {
            if let (Some(&list), Some(marker)) = (block.lists.last(), marker) {
                columns[list] = columns[list].max(marker.size().x + UNIT);
            }
        }
        let (mut top, mut widest) = (0.0_f32, 0.0_f32);
        self.laid = self
            .blocks
            .iter_mut()
            .zip(markers)
            .enumerate()
            .map(|(index, (block, marker))| {
                if index > 0 {
                    top += block.gap;
                }
                let indent = f32::from(block.quote) * QUOTE
                    + block.lists.iter().map(|&list| columns[list]).sum::<f32>();
                let pad = if block.kind == Kind::Code {
                    code_pad
                } else {
                    0.0
                };
                let wrap = (width - indent - 2.0 * pad).max(UNIT);
                let galleys: Vec<_> = block
                    .jobs
                    .iter()
                    .map(|job| {
                        let mut job = job.clone();
                        job.wrap.max_width = wrap;
                        painter.layout_job(job)
                    })
                    .collect();
                let mut size = if block.kind == Kind::Rule {
                    Vec2::new(0.0, RULE)
                } else {
                    let content = galleys.iter().fold(Vec2::ZERO, |size, galley| {
                        Vec2::new(size.x.max(galley.size().x), size.y + galley.size().y)
                    });
                    content + Vec2::splat(2.0 * pad)
                };
                if block.fence.is_some() {
                    size.x = (width - indent).max(0.0);
                    size.y += super::fence::HEIGHT;
                }
                if let Some(picture) = &block.picture {
                    let preview = picture.layout_size(ui, wrap);
                    size.x = size.x.max(preview.x);
                    size.y += preview.y;
                }
                let table = block
                    .table
                    .as_ref()
                    .map(|table| super::table::LaidTable::new(ui, table, wrap));
                if let Some(table) = &table {
                    size = table.size();
                }
                let mut rendered = false;
                if let Some(diagram) = &mut block.diagram {
                    if let Some(diagram_size) = diagram.measure(ui, index, wrap)
                        && !diagram.source_visible
                    {
                        rendered = true;
                        size = diagram_size + Vec2::splat(2.0 * pad);
                    }
                    size.y += diagram.header_height(ui, wrap);
                }
                widest = widest.max(indent + size.x);
                let laid = Laid {
                    galleys,
                    marker,
                    indent,
                    top,
                    height: size.y,
                    diagram: rendered,
                    table,
                };
                top += size.y;
                laid
            })
            .collect();
        // As wide as the widest block, so a one-word hover is a small pop-up.
        self.size = Vec2::new(widest.min(width), top);
    }
}
