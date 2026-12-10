//! Shared virtualized vertical list primitive: fixed-height rows through `ScrollArea::show_rows`,
//! smooth row reveal ([`crate::design::motion::reveal_row`]), and keyboard cursor outline.
//!
//! All heavy layout logic lives in a single non-generic function so adopting this primitive
//! across views adds no monomorphization overhead.

mod navigation;
pub use navigation::{KeyScope, navigate};

use std::ops::Range;

use egui::scroll_area::ScrollAreaOutput;
use egui::{Id, Ui};

/// Options for [`virtual_list_with`].
#[must_use]
#[derive(Debug, Clone, Copy)]
pub struct ListConfig {
    pub id_salt: Id,
    pub row_height: f32,
    pub total_rows: usize,
    /// Optional row index to scroll into view this frame.
    pub reveal: Option<usize>,
    /// Snap immediately when revealing instead of easing over [`crate::design::REVEAL_SECS`].
    pub instant_reveal: bool,
    /// Optional maximum height (e.g. pop-up lists). When `Some`, the list shrinks vertically
    /// to its content up to `max_height`; when `None`, it fills the available height.
    pub max_height: Option<f32>,
    /// Also allow horizontal scrolling (used by code viewers and diff views).
    pub horizontal: bool,
    /// Optional explicit vertical scroll offset (used by popups tracking their own offset).
    pub vertical_scroll_offset: Option<f32>,
}

impl ListConfig {
    pub const fn new(id_salt: Id, row_height: f32, total_rows: usize) -> Self {
        Self {
            id_salt,
            row_height,
            total_rows,
            reveal: None,
            instant_reveal: false,
            max_height: None,
            horizontal: false,
            vertical_scroll_offset: None,
        }
    }

    pub const fn reveal(mut self, row: Option<usize>) -> Self {
        self.reveal = row;
        self
    }

    pub const fn instant_reveal(mut self, instant: bool) -> Self {
        self.instant_reveal = instant;
        self
    }

    pub const fn max_height(mut self, max_height: Option<f32>) -> Self {
        self.max_height = max_height;
        self
    }

    pub const fn horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
        self
    }

    pub const fn vertical_scroll_offset(mut self, offset: Option<f32>) -> Self {
        self.vertical_scroll_offset = offset;
        self
    }
}

fn show_rows_dyn(
    ui: &mut Ui,
    config: ListConfig,
    draw_rows: &mut dyn FnMut(&mut Ui, Range<usize>),
) -> ScrollAreaOutput<()> {
    let mut area = if config.horizontal {
        crate::scroll::both()
    } else {
        crate::scroll::vertical()
    }
    .id_salt(config.id_salt);
    area = if let Some(max_h) = config.max_height {
        area.max_height(max_h).auto_shrink([false, true])
    } else {
        area.auto_shrink(false)
    };
    if let Some(offset) = config.vertical_scroll_offset {
        area = area.vertical_scroll_offset(offset);
    }
    area.show_rows(ui, config.row_height, config.total_rows, |ui, range| {
        if let Some(target) = config.reveal {
            crate::design::motion::reveal_row(
                ui,
                range.start,
                target,
                config.row_height,
                config.instant_reveal,
            );
        }
        draw_rows(ui, range);
    })
}

/// Renders a virtualized vertical list of `total_rows` fixed-height rows, invoking `draw_rows`
/// only for the currently visible row range.
#[inline]
pub fn virtual_list(
    ui: &mut Ui,
    id_salt: Id,
    row_height: f32,
    total_rows: usize,
    reveal: Option<usize>,
    max_height: Option<f32>,
    mut draw_rows: impl FnMut(&mut Ui, Range<usize>),
) -> ScrollAreaOutput<()> {
    let config = ListConfig::new(id_salt, row_height, total_rows)
        .reveal(reveal)
        .max_height(max_height);
    show_rows_dyn(ui, config, &mut draw_rows)
}

/// Renders a virtualized list with full [`ListConfig`] options (e.g. `instant_reveal` or
/// horizontal scrolling).
#[inline]
pub fn virtual_list_with(
    ui: &mut Ui,
    config: ListConfig,
    mut draw_rows: impl FnMut(&mut Ui, Range<usize>),
) -> ScrollAreaOutput<()> {
    show_rows_dyn(ui, config, &mut draw_rows)
}

/// Paints the keyboard focus outline around a list row that started at `row_top` and ended at
/// the current `ui.cursor().top()`.
pub fn cursor_outline(ui: &Ui, row_top: f32) {
    crate::design::focus_outline(ui, row_top..=ui.cursor().top());
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, RawInput, Rect, vec2};

    use super::*;
    use crate::design;

    #[test]
    fn two_thousand_rows_in_220pt_viewport_draws_only_visible_rows_and_few_shapes() {
        let ctx = crate::typeface::test_context();
        let mut drawn: Option<Range<usize>> = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 220.0))),
                ..Default::default()
            },
            |ui| {
                design::tight(ui, |ui| {
                    virtual_list(
                        ui,
                        Id::unique("virtual-list-test"),
                        design::ROW,
                        2_000,
                        None,
                        None,
                        |ui, range| {
                            drawn = Some(range.clone());
                            for row in range {
                                let top = ui.cursor().top();
                                let (rect, _) = design::list_row(ui, row == 0);
                                let galley = design::label_galley(
                                    ui,
                                    &format!("Row {row}"),
                                    design::TEXT,
                                    ui.visuals().text_color(),
                                    rect.width(),
                                );
                                design::paint_left(ui, rect, rect.left() + design::UNIT, galley);
                                if row == 0 {
                                    cursor_outline(ui, top);
                                }
                            }
                        },
                    );
                });
            },
        );
        output.textures_delta.clear();
        let range = drawn.expect("draw_rows should run");
        assert!(
            range.len() >= 8 && range.len() <= 16,
            "expected ~10 visible rows in 220pt viewport, got {range:?}"
        );
        assert!(
            output.shapes.len() < 100,
            "expected < 100 shapes for 2,000-row virtual list, got {}",
            output.shapes.len()
        );
    }

    #[test]
    fn max_height_and_reveal_options_work_headless() {
        let ctx = crate::typeface::test_context();
        let mut drawn_count = 0usize;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 400.0))),
                ..Default::default()
            },
            |ui| {
                let config = ListConfig::new(Id::unique("virtual-list-reveal"), design::ROW, 500)
                    .reveal(Some(250))
                    .instant_reveal(true)
                    .max_height(Some(110.0));
                virtual_list_with(ui, config, |ui, range| {
                    drawn_count = range.len();
                    for _ in range {
                        let _ = design::list_row(ui, false);
                    }
                });
            },
        );
        output.textures_delta.clear();
        assert!(drawn_count > 0 && drawn_count <= 10, "drawn={drawn_count}");
    }

    /// Fingers on a trackpad that keep pulling at the top of a list, or pushing at its end,
    /// leave the rows where they are: nothing slides past the edge and springs back.
    #[test]
    fn a_trackpad_scroll_past_either_edge_stops_at_the_edge() {
        use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase};

        let ctx = crate::typeface::test_context();
        design::apply(&ctx, design::TEXT);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(300.0, 220.0));
        let rows = 2_000;
        let end = design::points(rows) * design::ROW - screen.height();
        let wheel = |delta: f32, phase| Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, delta),
            phase,
            source: MouseWheelSource::Trackpad,
            modifiers: Modifiers::NONE,
        };
        let mut ticks = 0_u16;
        // Toward the start from the start, then all the way to the end and on.
        for (pull, edge) in [(90.0, 0.0), (-design::points(rows) * design::ROW, end)] {
            for frame in 0..12_u8 {
                let phase = if frame == 0 {
                    TouchPhase::Start
                } else {
                    TouchPhase::Move
                };
                let mut offset = vec2(f32::NAN, f32::NAN);
                ticks += 1;
                let mut output = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(screen),
                        time: Some(f64::from(ticks) / 60.0),
                        events: vec![Event::PointerMoved(screen.center()), wheel(pull, phase)],
                        ..Default::default()
                    },
                    |ui| {
                        design::tight(ui, |ui| {
                            let id = Id::unique("virtual-list-edge");
                            let list =
                                virtual_list(ui, id, design::ROW, rows, None, None, |ui, range| {
                                    for _ in range {
                                        let _ = design::list_row(ui, false);
                                    }
                                });
                            offset = list.state.unclamped_offset();
                        });
                    },
                );
                output.textures_delta.clear();
                assert!(
                    (0.0..=end + 0.5).contains(&offset.y),
                    "frame {frame}: the list is at {}, outside 0..={end}",
                    offset.y
                );
                if frame > 6 {
                    assert!(
                        (offset.y - edge).abs() < 0.5,
                        "frame {frame}: the list is at {}, not at its edge {edge}",
                        offset.y
                    );
                }
            }
        }
    }
}
