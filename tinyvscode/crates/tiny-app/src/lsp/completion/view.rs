//! Drawing the suggestion list under the word being typed, with the selected item's details
//! beside it.

use eframe::egui::{self, Context, Id, Order, ScrollArea, Ui};
use tiny_core::lsp::Completion;

use super::{Accept, List};
use crate::lsp::fenced;
use crate::lsp::place::{anchor, slot_for};
use crate::lsp::{Drawn, LanguageOf, State};
use tiny_ui::design;

/// The rows of the suggestion list; returns the item clicked (an index into its items).
fn suggestion_rows(ui: &mut Ui, list: &mut List, height: f32, editor: u64) -> Option<usize> {
    let offset = std::mem::take(&mut list.reveal).then(|| {
        let top = rows_height(list.selected);
        if top < list.offset {
            top
        } else if top + design::ROW > list.offset + height {
            top + design::ROW - height
        } else {
            list.offset
        }
    });
    let config = tiny_ui::list::ListConfig::new(
        Id::unique(("lsp-list-rows", editor)),
        design::ROW,
        list.shown.len(),
    )
    .max_height(Some(height))
    .vertical_scroll_offset(offset);
    let mut clicked = None;
    let output = design::tight(ui, |ui| {
        tiny_ui::list::virtual_list_with(ui, config, |ui, rows| {
            for place in rows {
                let index = list.shown[place];
                let item = &list.items[index];
                let (rect, response) = design::list_row(ui, place == list.selected);
                let detail = item.detail.as_deref().unwrap_or_default();
                let job = design::row_text(
                    ui,
                    &[
                        (item.label.as_str(), ui.visuals().text_color()),
                        (detail, ui.visuals().weak_text_color()),
                    ],
                );
                let pad = f32::from(design::PAD);
                let galley = design::one_line(ui, job, rect.width() - 2.0 * pad);
                design::paint_left(ui, rect, rect.left() + pad, galley);
                if response.clicked() {
                    clicked = Some(index);
                }
            }
        })
    });
    list.offset = output.state.clamped_offset().y;
    clicked
}

/// The height of `rows` list rows.
fn rows_height(rows: usize) -> f32 {
    design::ROW * f32::from(u16::try_from(rows).unwrap_or(u16::MAX))
}

/// The docs of a suggestion: its detail as code, then its documentation.
fn docs_of(item: &Completion, fence: &str) -> Option<String> {
    let detail = item.detail.as_deref().map(|detail| fenced(fence, detail));
    match (detail, &item.documentation) {
        (Some(detail), Some(docs)) => Some(format!("{detail}\n\n{docs}")),
        (Some(detail), None) => Some(detail),
        (None, Some(docs)) => Some(docs.clone()),
        (None, None) => None,
    }
}

impl State {
    /// Draws the suggestion list; returns the item clicked, to accept (the list then closes).
    pub(crate) fn draw_list(
        &mut self,
        ctx: &Context,
        drawn: &Drawn<'_>,
        language_of: LanguageOf<'_>,
    ) -> Option<Accept> {
        let list = self.list.as_mut()?;
        if list
            .docs
            .as_ref()
            .is_none_or(|(index, _)| Some(*index) != list.chosen_index())
        {
            list.docs = list
                .chosen_index()
                .map(|index| (index, docs_of(&list.items[index], drawn.fence)));
            // The details are asked for once the selection rests.
            self.resolve_due =
                Some(ctx.input(|input| input.time) + design::SUGGEST_DELAY.as_secs_f64());
            ctx.request_repaint_after(design::SUGGEST_DELAY);
        }
        let anchor = anchor(drawn, list.start);
        let rows = list.shown.len().min(design::SUGGEST_ROWS);
        // The side is picked for the tallest the list gets (with its docs), so moving through
        // items with and without docs never flips it above or below the caret.
        let desired_h = rows_height(rows).max(design::POPUP_HEIGHT);
        let slot = slot_for(drawn, anchor, true, desired_h);
        let list_h = rows_height(rows).min(slot.inner_max_height);
        let docs_h = slot.inner_max_height;
        let docs_view = &mut self.docs_view;
        let mut clicked = None;
        let response = egui::Area::new(Id::unique(("lsp-list", drawn.editor)))
            .order(Order::Foreground)
            .fixed_pos(slot.pos)
            .pivot(slot.pivot)
            .constrain_to(slot.side_rect)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_height(slot.inner_max_height);
                    ui.set_max_width(design::SUGGEST_WIDTH + design::SUGGEST_DOCS_WIDTH);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(design::SUGGEST_WIDTH);
                            clicked = suggestion_rows(ui, list, list_h, drawn.editor);
                        });
                        if let Some((_, Some(docs))) = &list.docs {
                            ui.separator();
                            ui.vertical(|ui| {
                                ui.set_width(design::SUGGEST_DOCS_WIDTH);
                                ScrollArea::vertical()
                                    .id_salt(("lsp-docs", drawn.editor))
                                    .max_height(docs_h)
                                    .show(ui, |ui| {
                                        docs_view.show(ui, docs, language_of);
                                    });
                            });
                        }
                    });
                });
            });
        self.rects.push(response.response.rect);
        let chosen = clicked.and_then(|index| {
            let list = self.list.as_ref()?;
            Some(Accept {
                item: list.items.get(index)?.clone(),
                start: list.start,
                asked_at: list.asked_at,
            })
        });
        if chosen.is_some() {
            self.close_list();
        }
        chosen
    }
}
