//! Small painted icons and the buttons that hold them, for the terminal panel; and the
//! tooltip of a terminal row.

use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Ui, Vec2};

use tiny_ui::design;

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
    design::control_backdrop(ui, rect, &response, active);
    let col = ui.visuals().text_color();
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
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(design::RADIUS),
                design::hover_fill(ui),
            );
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
