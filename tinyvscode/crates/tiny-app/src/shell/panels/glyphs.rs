//! Small painted icons and the buttons that hold them, for the terminal panel; and the
//! tooltip of a terminal row.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::look::design;
use crate::look::theme::mix;

pub(super) fn terminal_row_tooltip(tab: &crate::app::TermTab) -> String {
    let cwd = tab.terminal.cwd().display();
    let (prog_status, exit_code, _) = tab.terminal.program_status_snapshot();
    let mut parts = Vec::new();
    if let Some(rec) = prog_status {
        use std::fmt::Write as _;
        let mut s = format!("Status: {}", rec.state.as_str());
        if let Some(msg) = rec.msg.as_deref() {
            let _ = write!(s, " ({msg})");
        }
        parts.push(s);
    }
    if let Some(proc_name) = tab.terminal.foreground_process() {
        parts.push(format!("Running: {proc_name}"));
    }
    if let Some(code) = exit_code.filter(|&c| c != 0) {
        parts.push(format!("Last exit: {code}"));
    }
    parts.push(format!("{cwd} (Double-click to rename)"));
    parts.join(" · ")
}

pub(super) fn procedural_icon_button(
    ui: &mut Ui,
    tooltip: &str,
    active: bool,
    paint: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(design::ICON_BUTTON), Sense::click());
    let visuals = ui.visuals().clone();
    let radius = CornerRadius::same(design::RADIUS);
    if active {
        let tint = mix(visuals.panel_fill, visuals.hyperlink_color, 0.22);
        ui.painter().rect_filled(rect, radius, tint);
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, visuals.hyperlink_color),
            egui::StrokeKind::Inside,
        );
    } else if response.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(rect, radius, visuals.widgets.active.weak_bg_fill);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, radius, design::hover_fill(ui));
    }
    let col = visuals.text_color();
    paint(ui.painter(), rect, col);
    design::focus_ring(ui, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    response.on_hover_text(tooltip)
}

pub(super) struct InlineIconBtn<'a> {
    pub(super) id_salt: (&'static str, usize),
    pub(super) tooltip: &'a str,
    pub(super) paint: fn(&egui::Painter, Rect, Color32),
}

impl egui::Widget for InlineIconBtn<'_> {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
        let response = ui.interact(rect, egui::Id::unique(self.id_salt), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), design::hover_fill(ui));
        }
        let col = if response.hovered() {
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        (self.paint)(ui.painter(), rect, col);
        response.on_hover_text(self.tooltip)
    }
}

/// Paints a crisp `[|]` side-by-side split-pane icon inside `rect` (matches VS Code/Cursor).
pub(super) fn paint_split_glyph(painter: &egui::Painter, rect: Rect, color: Color32) {
    let box_rect = Rect::from_center_size(rect.center(), Vec2::new(12.5, 10.5));
    let stroke = Stroke::new(1.2, color);
    painter.rect_stroke(
        box_rect,
        CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.vline(box_rect.center().x, box_rect.y_range(), stroke);
}

/// Paints a crisp `^` (maximize) or `v` (restore) chevron inside `rect`.
pub(super) fn paint_chevron_glyph(painter: &egui::Painter, rect: Rect, color: Color32, up: bool) {
    let c = rect.center();
    let dx = 4.2;
    let dy = 2.4;
    let (y_tip, y_wings) = if up {
        (c.y - dy, c.y + dy)
    } else {
        (c.y + dy, c.y - dy)
    };
    let stroke = Stroke::new(1.4, color);
    painter.line_segment(
        [Pos2::new(c.x - dx, y_wings), Pos2::new(c.x, y_tip)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(c.x, y_tip), Pos2::new(c.x + dx, y_wings)],
        stroke,
    );
}

/// Paints a crisp `>_` terminal badge inside `icon_rect` (matches VS Code/Cursor's terminal row icon).
pub(super) fn paint_terminal_badge(painter: &egui::Painter, icon_rect: Rect, color: Color32) {
    let stroke = Stroke::new(1.1, color);
    painter.rect_stroke(
        icon_rect,
        CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    let cy = icon_rect.center().y;
    let lx = icon_rect.left() + 2.8;
    painter.line_segment([Pos2::new(lx, cy - 2.3), Pos2::new(lx + 2.5, cy)], stroke);
    painter.line_segment([Pos2::new(lx + 2.5, cy), Pos2::new(lx, cy + 2.3)], stroke);
    painter.hline((lx + 3.8)..=(icon_rect.right() - 2.6), cy + 2.3, stroke);
}
