//! Shared typography, colors, surfaces, controls and loaders in a scrollable specimen page.
//! Native audits capture its top, end and moving controls; geometry tests cover each entrypoint.
//!
//! A scripted run shows it in place of the editor (`TINYEDITOR_SMOKE_GALLERY=1`, in a build
//! with the `gallery` feature); the shipped binary leaves it out. A new shared control gets a specimen here.

use egui::{Pos2, RichText, Sense, Ui, Vec2};

use super::{TabKind, loader, toolbar};
use crate::theme::Theme;

mod actions;
mod extra;
mod foundations;
mod status;

pub fn show(ui: &mut Ui, theme: &Theme) {
    page(ui, |ui| {
        ui.columns(
            if ui.available_width() < 3.0 * super::WELCOME_WIDTH {
                1
            } else {
                3
            },
            |columns| {
                let last = columns.len() - 1;
                foundations::tokens(&mut columns[0], theme);
                component_controls(&mut columns[last.min(1)], theme);
                component_layout(&mut columns[last], theme);
            },
        );
        foundations::icons(ui, theme);
    });
}

/// Typography, palette, metrics, motion and symbols from the running interface.
pub fn foundations(ui: &mut Ui, theme: &Theme) {
    page(ui, |ui| {
        foundations::tokens(ui, theme);
        foundations::icons(ui, theme);
    });
}

/// Real controls arranged as an interactive specimen page.
pub fn components(ui: &mut Ui, theme: &Theme) {
    page(ui, |ui| {
        ui.columns(
            if ui.available_width() < 2.0 * super::WELCOME_WIDTH {
                1
            } else {
                2
            },
            |columns| {
                let last = columns.len() - 1;
                component_controls(&mut columns[0], theme);
                component_layout(&mut columns[last], theme);
            },
        );
    });
}

fn page(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    crate::scroll::vertical().auto_shrink(false).show(ui, |ui| {
        super::padded(ui, |ui| {
            ui.add_space(f32::from(super::PAD));
            draw(ui);
        });
    });
}

fn component_controls(ui: &mut Ui, theme: &Theme) {
    actions::buttons(ui, theme);
    actions::small_controls(ui);
    extra::states(ui);
    counts(ui);
    extra::menus(ui);
}

fn component_layout(ui: &mut Ui, theme: &Theme) {
    rows_and_tabs(ui, theme);
    let (row, _) = super::list_row(ui, false);
    let left = row.left() + f32::from(super::PAD);
    let text = super::label_galley(ui, "deleted.rs", super::TEXT, theme.text, row.width());
    super::paint_left(ui, row, left, text.clone());
    super::paint_struck_range(ui, row, left, &text, 0..10, theme.weak_text);
    surfaces(ui, theme);
    extra::overlay(ui, theme);
    loaders(ui);
    status::specimens(ui, theme);
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(3.0 * super::UNIT);
    super::panel::heading(ui, title);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), super::HAIRLINE),
        Sense::hover(),
    );
    ui.painter()
        .hline(rect.x_range(), rect.center().y, super::soft_line(ui));
    ui.add_space(super::UNIT);
}

fn counts(ui: &mut Ui) {
    section(ui, "Counts and keys");
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), super::ROW), Sense::hover());
    let mut right = rect.right();
    for count in [1_usize, 8, 42, 387] {
        right = super::pill(ui, right, rect.center().y, count).left() - super::UNIT;
    }
    let visuals = ui.visuals();
    let colors = (
        visuals.hyperlink_color,
        crate::theme::readable_on(visuals.hyperlink_color),
    );
    for text in ["1", "9", "99+"] {
        let badge = super::count_badge(
            ui,
            right,
            rect.center().y,
            (text, super::BADGE),
            colors,
            Some(visuals.panel_fill),
        );
        right = badge.left() - super::UNIT;
    }
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), super::ROW), Sense::hover());
    ui.horizontal(|ui| {
        for (word, tone) in [
            ("main", ui.visuals().hyperlink_color),
            ("v1.2.0", ui.visuals().weak_text_color()),
            ("page", ui.visuals().warn_fg_color),
        ] {
            let colors = (super::tag_fill(ui, tone), ui.visuals().text_color());
            super::tag_label(ui, word, colors);
        }
    });
    super::keycaps(
        ui,
        rect.right(),
        rect.center().y,
        rect.width(),
        "Cmd+Shift+P",
    );
    super::keycaps(
        ui,
        rect.center().x,
        rect.center().y,
        rect.width() / 2.0,
        "Cmd+K Cmd+S",
    );
}

fn rows_and_tabs(ui: &mut Ui, theme: &Theme) {
    section(ui, "Rows and tabs");
    state(ui, "sample-selected-row", 0_usize, |ui, selected| {
        super::tight(ui, |ui| {
            for (index, (name, detail)) in [
                ("Selected row", "detail"),
                ("Plain row", "src/design"),
                ("Another row", ""),
            ]
            .into_iter()
            .enumerate()
            {
                let (mut rect, response) = super::list_row(ui, index == *selected);
                let left = rect.left() + f32::from(super::PAD);
                let center = Pos2::new(left + super::ICON / 2.0, rect.center().y);
                super::chevron(ui, center, index == *selected, theme.weak_text);
                rect.min.x += super::ICON + super::UNIT;
                super::panel::row_description(ui, rect, name, detail);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        ui.is_enabled(),
                        index == *selected,
                        name,
                    )
                });
                if response.clicked() {
                    *selected = index;
                }
            }
        });
    });
    actions::editor_tabs(ui, theme);
    state(ui, "sample-panel-tab", 0_usize, |ui, active| {
        let mut row = toolbar::tab_row(ui, |_| {});
        toolbar::tabs(&mut row, "gallery-panel-tabs", |ui| {
            for (index, label) in ["Terminal", "Problems"].into_iter().enumerate() {
                if super::tab(ui, TabKind::View, label, index == *active, false, label)
                    .response
                    .clicked()
                {
                    *active = index;
                }
            }
        });
    });
}

fn state<T: Clone + Send + Sync + 'static>(
    ui: &mut Ui,
    name: &'static str,
    initial: T,
    edit: impl FnOnce(&mut Ui, &mut T),
) {
    let id = ui.make_persistent_id(name);
    let mut value = ui.data(|data| data.get_temp::<T>(id)).unwrap_or(initial);
    edit(ui, &mut value);
    ui.data_mut(|data| data.insert_temp(id, value));
}

fn surfaces(ui: &mut Ui, theme: &Theme) {
    section(ui, "Surfaces");
    super::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Card").strong());
        ui.label(RichText::new("Raised fill, hairline, card radius.").small());
    });
    ui.add_space(super::UNIT);
    ui.horizontal(|ui| {
        for (filled, hot) in [(false, false), (true, false), (true, true)] {
            let size = Vec2::new(3.0 * super::BUTTON, super::BUTTON);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            super::drop_target(ui, rect, theme.accent, filled, hot);
        }
    });
    ui.add_space(super::UNIT);
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), super::ROW), Sense::hover());
    let third = rect.width() / 3.0;
    let y = rect.center().y;
    let painter = ui.painter();
    painter.hline(
        rect.left()..=rect.left() + third - super::UNIT,
        y,
        super::line(ui),
    );
    painter.hline(
        rect.left() + third..=rect.left() + 2.0 * third - super::UNIT,
        y,
        super::soft_line(ui),
    );
    painter.hline(
        rect.left() + 2.0 * third..=rect.right(),
        y,
        super::focus_stroke(ui),
    );
}

fn loaders(ui: &mut Ui) {
    section(ui, "Loaders and marks");
    let ink = ui.visuals().weak_text_color();
    let text = ui.visuals().text_color();
    ui.horizontal(|ui| {
        loader::wait_arc(ui, super::ICON, ink);
        ui.label("Connecting…");
        loader::typing_dots(ui, true);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(super::BUTTON), Sense::hover());
        super::chat_mark(ui, rect.center(), 21.0, ui.visuals().hyperlink_color);
    });
    let galley = super::label_galley(
        ui,
        "Search workspace symbols",
        super::TEXT,
        ink,
        f32::INFINITY,
    );
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    loader::text_sweep(ui, rect.min, &galley, rect, (ink, text), true);
}

#[cfg(test)]
mod tests {
    use egui::{RawInput, Rect, vec2};

    use super::*;

    /// The page draws at dock width and at window width without a shape leaving its column.
    #[test]
    fn every_specimen_stays_inside_the_page_at_any_width() {
        for width in [320.0, 900.0, 1600.0] {
            check_bounds(width, show);
            check_bounds(width, foundations);
            check_bounds(width, components);
        }
    }

    fn check_bounds(width: f32, page: fn(&mut Ui, &Theme)) {
        let ctx = crate::typeface::test_context();
        let theme = Theme::dark();
        ctx.set_visuals(theme.visuals());
        super::super::apply(&ctx, 13.0);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 4000.0));
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| page(ui, &theme),
        );
        output.textures_delta.clear();
        assert!(
            output.shapes.len() > 50,
            "the page drew {}",
            output.shapes.len()
        );
        for shape in &output.shapes {
            let bounds = shape
                .shape
                .visual_bounding_rect()
                .intersect(shape.clip_rect);
            if bounds.is_positive() && shape.clip_rect.intersects(bounds) {
                assert!(
                    bounds.left() >= -1.0 && bounds.right() <= width + 1.0,
                    "at {width}: {bounds:?} leaves the page"
                );
            }
        }
        output.drop_without_applying_deltas();
    }
}
