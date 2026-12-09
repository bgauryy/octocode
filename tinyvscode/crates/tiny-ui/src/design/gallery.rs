//! The design system on one page: every size, color, surface, control and loader, side by
//! side, so a change to one of them is checked against all the others in a single picture.
//!
//! A scripted run shows it in place of the editor (`TINYEDITOR_SMOKE_GALLERY=1`, in a build
//! with the `gallery` feature); the shipped binary leaves it out. A new shared control gets a specimen here.

use egui::{Pos2, Rect, RichText, ScrollArea, Sense, StrokeKind, Ui, Vec2};

use super::{IconButton, TabKind, glyphs, loader, logo, toolbar};
use crate::icons;
use crate::theme::Theme;

mod extra;
mod status;

/// The side of a color or radius specimen.
const SWATCH: f32 = 2.0 * super::BUTTON;

pub fn show(ui: &mut Ui, theme: &Theme) {
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        super::padded(ui, |ui| {
            ui.add_space(f32::from(super::PAD));
            // Three columns need room for a title bar each; a dock-wide page stacks them.
            let count = if ui.available_width() < 3.0 * super::WELCOME_WIDTH {
                1
            } else {
                3
            };
            ui.columns(count, |columns| {
                let last = columns.len() - 1;
                let (first, second, third) = (0, last.min(1), last);
                type_scale(&mut columns[first]);
                colors(&mut columns[first], theme);
                radii(&mut columns[first]);
                section(&mut columns[first], "Mark");
                let (rect, _) =
                    columns[first].allocate_exact_size(Vec2::splat(super::LOGO), Sense::hover());
                logo::mark(
                    columns[first].painter(),
                    rect,
                    theme.watermark(),
                    theme.background,
                );
                buttons(&mut columns[second], theme);
                small_controls(&mut columns[second]);
                extra::states(&mut columns[second]);
                counts(&mut columns[second]);
                extra::menus(&mut columns[second]);
                rows_and_tabs(&mut columns[third], theme);
                surfaces(&mut columns[third], theme);
                extra::overlay(&mut columns[third], theme);
                loaders(&mut columns[third]);
                status::specimens(&mut columns[third], theme);
            });
            section(ui, "Glyphs");
            glyphs::gallery_specimens(ui);
            section(ui, "Icons");
            ui.horizontal_wrapped(|ui| {
                for icon in icons::ALL {
                    ui.add(IconButton::new(icon, ""));
                }
            });
        });
    });
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(3.0 * super::UNIT);
    ui.label(
        RichText::new(title.to_uppercase())
            .size(super::SMALL)
            .color(ui.visuals().weak_text_color()),
    );
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), super::HAIRLINE),
        Sense::hover(),
    );
    ui.painter()
        .hline(rect.x_range(), rect.center().y, super::soft_line(ui));
    ui.add_space(super::UNIT);
}

fn type_scale(ui: &mut Ui) {
    section(ui, "Type");
    for (name, size) in [
        ("Hero", super::HERO),
        ("Title", super::TITLE),
        ("Text", super::TEXT),
        ("Status", super::STATUS_TEXT),
        ("Small", super::SMALL),
        ("Badge", super::BADGE),
    ] {
        ui.label(RichText::new(format!("{name} {size} · Aa 0123")).size(size));
    }
    ui.label(RichText::new("Code · fn main() { 0O 1lI }").monospace());
}

fn colors(ui: &mut Ui, theme: &Theme) {
    section(ui, "Colors");
    ui.horizontal_wrapped(|ui| {
        for (name, color) in [
            ("background", theme.background),
            ("panel", theme.panel),
            ("raised", super::raised_fill(ui)),
            ("hover", super::hover_fill(ui)),
            ("chosen", super::chosen_fill(ui)),
            ("selected", super::selected_fill(ui)),
            ("border", super::line_color(ui)),
            ("text", theme.text),
            ("weak", theme.weak_text),
            ("accent", theme.accent),
            ("link", theme.link),
            ("added", theme.added),
            ("removed", theme.removed),
            ("modified", theme.modified),
            ("ai", theme.ai),
        ] {
            swatch(ui, name, |ui, rect| {
                ui.painter().rect_filled(rect, super::RADIUS, color);
                ui.painter()
                    .rect_stroke(rect, super::RADIUS, super::line(ui), StrokeKind::Inside);
            });
        }
    });
}

fn radii(ui: &mut Ui) {
    section(ui, "Radii");
    ui.horizontal_wrapped(|ui| {
        for (name, radius) in [
            ("control", super::RADIUS),
            ("bar", super::RADIUS_LARGE),
            ("card", super::RADIUS_CARD),
            ("bubble", super::RADIUS_BUBBLE),
        ] {
            swatch(ui, name, |ui, rect| {
                ui.painter()
                    .rect_filled(rect, radius, super::raised_fill(ui));
                ui.painter()
                    .rect_stroke(rect, radius, super::line(ui), StrokeKind::Inside);
            });
        }
    });
}

/// A square specimen with its name under it, the name centered on the square.
fn swatch(ui: &mut Ui, name: &str, paint: impl FnOnce(&Ui, Rect)) {
    let size = Vec2::new(SWATCH + 2.0 * super::UNIT, SWATCH + super::ROW);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let square = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + SWATCH / 2.0),
        Vec2::splat(SWATCH),
    );
    paint(ui, square);
    // The names of a row share a baseline: a word is placed by its line, where
    // `paint_centered` would place it by its ink and lift every name with a descender.
    let ink = ui.visuals().weak_text_color();
    let label = super::label_galley(ui, name, super::BADGE, ink, rect.width());
    let line = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - super::ROW), rect.max);
    let pos = line.center() - label.size() / 2.0;
    ui.painter().galley(pos, label, ink);
}

fn buttons(ui: &mut Ui, theme: &Theme) {
    section(ui, "Buttons");
    ui.horizontal(|ui| {
        super::primary_button(ui, "Primary", theme.on_accent(), 0.0);
        super::danger_button(ui, "Danger", 0.0);
        super::button(ui, "Secondary");
    });
    ui.add_enabled_ui(false, |ui| {
        ui.horizontal(|ui| {
            super::primary_button(ui, "Primary", theme.on_accent(), 0.0);
            super::danger_button(ui, "Danger", 0.0);
            super::button(ui, "Secondary");
        });
    });
    ui.horizontal(|ui| {
        super::segment(ui, "Unified", "", true);
        super::segment(ui, "Split", "", false);
    });
}

fn small_controls(ui: &mut Ui) {
    section(ui, "Icon buttons and toolbar");
    ui.horizontal(|ui| {
        ui.add(IconButton::new(icons::RELOAD, ""));
        ui.add(IconButton::new(icons::MORE, ""));
        ui.add(IconButton::toggle("Aa", "", true));
        ui.add(IconButton::toggle("Aa", "", false));
        ui.add_enabled(false, IconButton::new(icons::CLOSE, ""));
    });
    toolbar::row(ui, |ui| {
        toolbar::icon(ui, icons::NEW, "New");
        toolbar::control(ui, "Profile", "Profile", true, f32::INFINITY);
        toolbar::control(ui, "Model", "Model", false, f32::INFINITY);
        toolbar::remaining(ui, |ui| {
            toolbar::icon(ui, icons::CLOSE, "Close");
            toolbar::icon(ui, icons::SETTINGS, "Settings");
        });
    });
    super::title_bar(ui, "Title bar", |ui| {
        ui.add(IconButton::new(icons::MORE, ""));
        ui.add(IconButton::new(icons::RELOAD, ""));
    });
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
    super::tight(ui, |ui| {
        for (name, detail, selected, open) in [
            ("Selected row", "detail", true, true),
            ("Plain row", "src/design", false, false),
            ("Another row", "", false, true),
        ] {
            let (rect, _) = super::list_row(ui, selected);
            let left = rect.left() + f32::from(super::PAD);
            let center = Pos2::new(left + super::ICON / 2.0, rect.center().y);
            super::chevron(ui, center, open, theme.weak_text);
            let text = super::row_text(ui, &[(name, theme.text), (detail, theme.weak_text)]);
            let galley = super::one_line(ui, text, rect.width());
            super::paint_left(ui, rect, left + super::ICON + super::UNIT, galley);
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let editor = |preview| TabKind::Editor {
            active_fill: theme.background,
            deleted: false,
            preview,
        };
        super::tab(ui, editor(false), "active.rs", true, false, "");
        super::tab(ui, editor(false), "unsaved.rs", false, true, "");
        super::tab(ui, editor(true), "preview.rs", false, false, "");
    });
    ui.horizontal(|ui| {
        super::tab(ui, TabKind::Panel, "Terminal", true, false, "");
        super::tab(ui, TabKind::View, "Problems", false, false, "");
    });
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
    use egui::{RawInput, vec2};

    use super::*;

    /// The page draws at dock width and at window width without a shape leaving its column.
    #[test]
    fn every_specimen_stays_inside_the_page_at_any_width() {
        let ctx = crate::typeface::test_context();
        ctx.set_visuals(Theme::dark().visuals());
        super::super::apply(&ctx, 13.0);
        for width in [360.0, 900.0, 1600.0] {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 4000.0));
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| show(ui, &Theme::dark()),
            );
            output.textures_delta.clear();
            assert!(
                output.shapes.len() > 100,
                "the page drew {}",
                output.shapes.len()
            );
            for shape in &output.shapes {
                let bounds = shape.shape.visual_bounding_rect();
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
}
