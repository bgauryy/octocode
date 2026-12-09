//! The Settings item at the foot of the rail, where VS Code keeps its gear.

use eframe::egui::{self, Align2, FontId, Sense, Ui, Vec2};

use super::with_shortcut;
use crate::app::{Action, App, Tab};
use tiny_ui::design;
use tiny_ui::icons;

impl App {
    /// Draws the gear at the bottom of the rail; a click opens Settings.
    pub(super) fn rail_settings(&mut self, ui: &mut Ui) {
        // Below the views, at the rail's foot when there is room for the gap.
        ui.add_space((ui.available_height() - design::RAIL).max(0.0));
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(design::RAIL), Sense::click());
        let active = matches!(self.tabs.get(self.active_tab), Some(Tab::Settings(_)));
        design::focus_ring(ui, &response);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, active, "Settings")
        });
        let inks = (self.theme.link, self.theme.text, self.theme.weak_text);
        let color = design::rail_item(ui, rect, &response, active, inks);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            icons::SETTINGS,
            FontId::proportional(design::RAIL_ICON),
            color,
        );
        if response
            .on_hover_text(with_shortcut(
                ui.ctx(),
                "Settings",
                "Preferences: Open Settings",
            ))
            .clicked()
        {
            self.actions.push(Action::OpenSettings);
        }
    }
}
