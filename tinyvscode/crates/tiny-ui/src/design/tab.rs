//! Editor and panel tabs.

use egui::text::LayoutJob;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, TextFormat, Ui,
    Vec2,
};

use super::{
    ICON_BUTTON, IconButton, MARK, RADIUS, ROW, TAB, TAB_MAX, TAB_MIN, TEXT, TITLE, UNIT,
    hover_fill, label_galley, line_color, paint_left,
};

/// How a tab marks that it is the active one.
#[derive(Clone, Copy)]
pub enum TabKind {
    /// An editor tab: the active one takes the editor's background, with the accent line
    /// along its top. `deleted` dims & strikes through; `preview` renders italic title text.
    Editor {
        active_fill: Color32,
        deleted: bool,
        preview: bool,
    },
    /// A tab in a panel's title row: the active one is underlined with the accent.
    Panel,
    /// A view of a panel that is always there (Activity, a plugin's view): as
    /// [`Self::Panel`], without a close button or the room for one.
    View,
}

/// What happened to a tab this frame.
pub struct TabOutput {
    pub response: Response,
    /// The close button was pressed, or the tab was middle-clicked.
    pub close: bool,
}

/// A tab: its title cut to [`TAB_MAX`] with the full text in `tooltip`, and at its right a
/// close button that shows on the active tab and under the pointer. `dirty` shows a dot in
/// the close button's place while it is hidden.
pub fn tab(
    ui: &mut Ui,
    kind: TabKind,
    title: &str,
    active: bool,
    dirty: bool,
    tooltip: &str,
) -> TabOutput {
    tab_with(ui, kind, (title, 0), (active, dirty), tooltip, TAB_MAX)
}

/// A panel tab no wider than `max` (kept within [`TAB_MIN`]..[`TAB_MAX`]), so a row of them
/// shares its width as a browser's tabs do; the title is cut to fit, whole in `tooltip`.
pub fn fitted_tab(
    ui: &mut Ui,
    title: &str,
    (active, dirty): (bool, bool),
    tooltip: &str,
    max: f32,
) -> TabOutput {
    let max = max.clamp(TAB_MIN, max);
    tab_with(
        ui,
        TabKind::Panel,
        (title, 0),
        (active, dirty),
        tooltip,
        max,
    )
}

/// A view tab with a count after its title in a [`super::count_badge`] (`Activity  4`); no
/// badge while the count is `0`.
pub fn counted_tab(
    ui: &mut Ui,
    title: &str,
    count: usize,
    active: bool,
    tooltip: &str,
) -> Response {
    tab_with(
        ui,
        TabKind::View,
        (title, count),
        (active, false),
        tooltip,
        TAB_MAX,
    )
    .response
}

fn tab_with(
    ui: &mut Ui,
    kind: TabKind,
    (title, count): (&str, usize),
    (active, dirty): (bool, bool),
    tooltip: &str,
    max: f32,
) -> TabOutput {
    let visuals = ui.visuals().clone();
    let pad = 2.5 * UNIT;
    let closable = !matches!(kind, TabKind::View);
    let close_w = if closable { ICON_BUTTON } else { 0.0 };
    let deleted = matches!(kind, TabKind::Editor { deleted: true, .. });
    let preview = matches!(kind, TabKind::Editor { preview: true, .. });
    let color = if active && !deleted {
        visuals.text_color()
    } else {
        visuals.weak_text_color()
    };
    let max_text = max - 2.0 * pad - close_w;
    let galley = if preview {
        let mut job = LayoutJob::default();
        let fmt = TextFormat {
            font_id: FontId::proportional(TEXT),
            color,
            italics: true,
            ..Default::default()
        };
        job.append(title, 0.0, fmt);
        super::one_line(ui, job, max_text)
    } else {
        label_galley(ui, title, TEXT, color, max_text)
    };
    let count_text = if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    };
    let badge_w = if count > 0 {
        let digits = label_galley(ui, &count_text, super::BADGE, color, f32::INFINITY);
        (digits.size().x + 2.0 * UNIT).max(super::BADGE_HEIGHT) + 1.5 * UNIT
    } else {
        0.0
    };
    let width = (galley.size().x + 2.0 * pad + close_w + badge_w).clamp(TAB_MIN, TAB_MAX);
    let height = TAB;
    let sense = match kind {
        TabKind::Editor { .. } => Sense::click_and_drag(),
        TabKind::Panel | TabKind::View => Sense::click(),
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Tab, ui.is_enabled(), active, title)
    });

    let hovered = response.hovered() || ui.rect_contains_pointer(rect);
    draw_surface(ui, rect, kind, active, hovered, pad);
    super::focus_ring(ui, &response);
    let text = Rect::from_center_size(
        Pos2::new(rect.left() + pad + galley.size().x / 2.0, rect.center().y),
        galley.size(),
    );
    let title_right = rect.left() + pad + galley.size().x;
    paint_left(ui, rect, rect.left() + pad, galley);
    if count > 0 {
        let fill = crate::theme::mix(visuals.panel_fill, visuals.text_color(), 0.12);
        super::count_badge(
            ui,
            title_right + badge_w,
            rect.center().y,
            (&count_text, super::BADGE),
            (fill, color),
            None,
        );
    }
    if deleted {
        ui.painter()
            .hline(text.x_range(), text.center().y, Stroke::new(1.0, color));
    }

    let close_rect = Rect::from_center_size(
        Pos2::new(rect.right() - pad / 2.0 - close_w / 2.0, rect.center().y),
        Vec2::splat(close_w),
    );
    let mut close = response.middle_clicked();
    // An unsaved tab keeps its dot until the pointer comes to close it.
    if !closable {
        // Nothing to close.
    } else if hovered || (active && !dirty) {
        let button = ui.put(
            close_rect,
            IconButton::new(crate::icons::CLOSE, "Close").size(TEXT),
        );
        close |= button.clicked();
    } else if dirty {
        ui.painter().text(
            close_rect.center(),
            Align2::CENTER_CENTER,
            crate::icons::UNSAVED,
            FontId::proportional(TITLE),
            visuals.text_color(),
        );
    }
    let response = if tooltip.is_empty() || egui::DragAndDrop::has_any_payload(ui.ctx()) {
        response
    } else {
        response.on_hover_text(tooltip)
    };
    TabOutput { response, close }
}

fn draw_surface(ui: &Ui, rect: Rect, kind: TabKind, active: bool, hovered: bool, pad: f32) {
    match kind {
        TabKind::Editor { active_fill, .. } => {
            if active {
                ui.painter().rect_filled(rect, 0.0, active_fill);
                let mark = Rect::from_min_size(rect.min, Vec2::new(rect.width(), MARK));
                ui.painter()
                    .rect_filled(mark, 0.0, ui.visuals().hyperlink_color);
            } else if hovered {
                ui.painter().rect_filled(rect, 0.0, hover_fill(ui));
            }
            // A thin line between tabs, as editor tab strips have.
            ui.painter().vline(
                rect.right() - 0.5,
                rect.y_range(),
                Stroke::new(1.0, line_color(ui)),
            );
        }
        TabKind::Panel | TabKind::View => {
            if active {
                let mark = Rect::from_min_max(
                    Pos2::new(rect.left() + pad / 2.0, rect.bottom() - MARK),
                    Pos2::new(rect.right() - pad / 2.0, rect.bottom()),
                );
                ui.painter()
                    .rect_filled(mark, 0.0, ui.visuals().hyperlink_color);
            } else if hovered {
                let fill = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), ROW));
                ui.painter()
                    .rect_filled(fill, CornerRadius::same(RADIUS), hover_fill(ui));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Id, RawInput, Shape};

    use super::*;

    #[test]
    fn keyboard_focus_is_visible_on_top_of_the_active_editor_tab() {
        let ctx = crate::typeface::test_context();
        let surface = Color32::from_rgb(21, 47, 83);
        let mut tab_id = Id::NULL;
        let draw = |ui: &mut Ui| {
            tab(
                ui,
                TabKind::Editor {
                    active_fill: surface,
                    deleted: false,
                    preview: false,
                },
                "Tiny Agent",
                true,
                false,
                "Chat",
            )
            .response
            .id
        };
        ctx.run_ui(RawInput::default(), |ui| tab_id = draw(ui))
            .drop_without_applying_deltas();
        ctx.memory_mut(|memory| memory.request_focus(tab_id));
        let output = ctx.run_ui(RawInput::default(), |ui| {
            draw(ui);
        });
        let shapes = &output.shapes;
        let bg = shapes
            .iter()
            .position(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == surface))
            .unwrap();
        let focus_color = ctx.global_style().visuals.selection.stroke.color;
        let focus = shapes
            .iter()
            .position(|shape| match &shape.shape {
                Shape::Rect(rect) => {
                    rect.stroke.width > 0.0
                        && rect.stroke.color == focus_color
                        && rect.fill == Color32::TRANSPARENT
                }
                _ => false,
            })
            .unwrap();
        assert!(focus > bg, "the active surface covers keyboard focus");
        output.drop_without_applying_deltas();
    }
}
