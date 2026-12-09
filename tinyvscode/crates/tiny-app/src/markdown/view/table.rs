//! The chat table retains cell styling and lays out shared columns once per available width.
#[cfg(test)]
mod tests;
use std::ops::Range;
use std::sync::Arc;

use eframe::egui::{
    Align, Galley, Id, Label, Layout, Pos2, Rect, ScrollArea, StrokeKind, Ui, UiBuilder, Vec2,
    text::LayoutJob,
};
use pulldown_cmark::Alignment;

use crate::markdown::chat::{ChatContent, link_widgets};
use tiny_ui::{design, theme};

const PAD: Vec2 = Vec2::new(2.0 * design::UNIT, design::UNIT);
const MIN_COLUMN: f32 = 10.0 * design::UNIT;
const HEADER_MINIMUM_CAP: f32 = 2.0 * MIN_COLUMN;

pub(super) struct Cell {
    pub job: LayoutJob,
    pub links: Vec<(Range<usize>, String)>,
}

pub(super) struct Table {
    pub columns: Vec<Alignment>,
    pub rows: Vec<Vec<Cell>>,
}

pub(super) struct LaidTable {
    columns: Vec<f32>,
    rows: Vec<Row>,
    width: f32,
    viewport: f32,
    body_height: f32,
    scrollbar: f32,
}

struct Row {
    top: f32,
    height: f32,
    cells: Vec<Arc<Galley>>,
}

impl LaidTable {
    pub(super) fn new(ui: &Ui, table: &Table, available: f32) -> Self {
        let painter = ui.painter();
        let mut preferred = vec![MIN_COLUMN; table.columns.len()];
        let natural: Vec<Vec<_>> = table
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .zip(&table.columns)
                    .enumerate()
                    .map(|(index, (cell, &alignment))| {
                        let mut job = cell.job.clone();
                        job.halign = align(alignment);
                        let galley = painter.layout_job(job);
                        preferred[index] = preferred[index].max(galley.size().x + 2.0 * PAD.x);
                        galley
                    })
                    .collect()
            })
            .collect();
        let mut minimum = vec![MIN_COLUMN; preferred.len()];
        if let Some(header) = natural.first() {
            for (width, label) in minimum.iter_mut().zip(header) {
                *width = (label.size().x + 2.0 * PAD.x).clamp(MIN_COLUMN, HEADER_MINIMUM_CAP);
            }
        }
        let required = minimum.iter().sum::<f32>();
        let columns = fit_columns(&minimum, &preferred, (available - required).max(0.0));
        let mut body_height = 0.0;
        let rows = natural
            .into_iter()
            .map(|row| {
                let cells: Vec<_> = row
                    .into_iter()
                    .zip(&columns)
                    .map(|(natural, &width)| {
                        let text_width = width - 2.0 * PAD.x;
                        if natural.size().x <= text_width {
                            natural
                        } else {
                            let mut job = (*natural.job).clone();
                            job.wrap.max_width = text_width;
                            painter.layout_job(job)
                        }
                    })
                    .collect();
                let height = cells.iter().fold(
                    ui.text_style_height(&egui::TextStyle::Body),
                    |height, galley| height.max(galley.size().y),
                ) + 2.0 * PAD.y;
                let row = Row {
                    top: body_height,
                    height,
                    cells,
                };
                body_height += height;
                row
            })
            .collect();
        let width = columns.iter().sum::<f32>();
        let viewport = width.min(available);
        let scrollbar = if required > available {
            egui::style::ScrollStyle::solid().allocated_width()
        } else {
            0.0
        };
        Self {
            columns,
            rows,
            width,
            viewport,
            body_height,
            scrollbar,
        }
    }

    pub(super) fn size(&self) -> Vec2 {
        Vec2::new(self.viewport, self.body_height + self.scrollbar)
    }

    pub(super) fn paint(
        &self,
        ui: &mut Ui,
        origin: Pos2,
        id: Id,
        table: &Table,
        chat: &mut ChatContent,
    ) {
        if self.scrollbar == 0.0 {
            self.paint_body(ui, origin, id, table, chat);
            return;
        }
        let mut child = ui.new_child(
            UiBuilder::new()
                .scope_id(id)
                .max_rect(Rect::from_min_size(origin, self.size()))
                .layout(Layout::top_down(Align::Min)),
        );
        child.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        ScrollArea::horizontal()
            .auto_shrink([false, false])
            .min_scrolled_width(self.viewport)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(&mut child, |ui| {
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(self.width, self.body_height),
                    egui::Sense::hover(),
                );
                self.paint_body(ui, rect.min, id, table, chat);
            });
    }

    fn paint_body(&self, ui: &mut Ui, origin: Pos2, id: Id, table: &Table, chat: &mut ChatContent) {
        let clip = ui.clip_rect();
        let body = Rect::from_min_size(origin, Vec2::new(self.width, self.body_height));
        let stroke = design::line(ui);
        let first = self
            .rows
            .partition_point(|row| origin.y + row.top + row.height < clip.top());
        if first == 0
            && let Some(header) = self.rows.first()
        {
            let fill = theme::mix(ui.visuals().panel_fill, ui.visuals().text_color(), 0.08);
            ui.painter().rect_filled(
                Rect::from_min_size(origin, Vec2::new(self.width, header.height)),
                0.0,
                fill,
            );
        }
        for (index, row) in self.rows.iter().enumerate().skip(first) {
            let top = origin.y + row.top;
            if top > clip.bottom() {
                break;
            }
            if index != 0 {
                ui.painter().hline(body.x_range(), top, stroke);
            }
            let mut left = origin.x;
            for (column, ((&width, galley), cell)) in self
                .columns
                .iter()
                .zip(&row.cells)
                .zip(&table.rows[index])
                .enumerate()
            {
                let region =
                    Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, row.height));
                left += width;
                if ui.is_rect_visible(region) {
                    paint_cell(ui, id.with((index, column)), region, galley, cell, chat);
                }
            }
        }
        let mut x = origin.x;
        for &width in self
            .columns
            .iter()
            .take(self.columns.len().saturating_sub(1))
        {
            x += width;
            if clip.x_range().contains(x) {
                ui.painter().vline(x, body.y_range(), stroke);
            }
        }
        ui.painter()
            .rect_stroke(body, 0.0, stroke, StrokeKind::Inside);
    }
}

fn paint_cell(
    ui: &mut Ui,
    id: Id,
    region: Rect,
    galley: &Arc<Galley>,
    cell: &Cell,
    chat: &mut ChatContent,
) {
    let padded = region.shrink2(PAD);
    let x = match galley.job.halign {
        Align::Min => padded.left(),
        Align::Center => padded.center().x,
        Align::Max => padded.right(),
    };
    let anchor = Pos2::new(x, padded.top());
    let place = galley.rect.translate(anchor.to_vec2());
    let mut child = ui.new_child(
        UiBuilder::new()
            .scope_id(id)
            .max_rect(place)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(region));
    let label = child.add(Label::new(Arc::clone(galley)).selectable(true));
    link_widgets(&child, galley, anchor, label.id, &cell.links, chat);
}

fn align(alignment: Alignment) -> Align {
    match alignment {
        Alignment::None | Alignment::Left => Align::Min,
        Alignment::Center => Align::Center,
        Alignment::Right => Align::Max,
    }
}

/// Assign minimum readable columns first, then share remaining width by each column's need.
fn fit_columns(minimum: &[f32], preferred: &[f32], available_extra: f32) -> Vec<f32> {
    let widths = || minimum.iter().zip(preferred);
    let needed = widths().map(|(min, wanted)| wanted - min).sum::<f32>();
    let fraction = (available_extra / needed.max(1.0)).min(1.0);
    widths()
        .map(|(&min, &wanted)| (wanted - min).mul_add(fraction, min))
        .collect()
}
