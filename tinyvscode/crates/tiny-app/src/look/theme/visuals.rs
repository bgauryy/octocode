//! How a theme looks in egui: panels, pop-ups, widgets and their states.

use eframe::egui::{self, Color32, Visuals};

use super::{Theme, mix};

impl Theme {
    /// The egui look of this theme.
    pub fn visuals(&self) -> Visuals {
        let mut visuals = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        // Every state is a step from the panel color toward the text color, so hover, press
        // and selection read the same way on dark and light themes and on any palette.
        let lift = |amount: f32| mix(self.panel, self.text, amount);
        let radius = egui::CornerRadius::same(crate::look::design::RADIUS);
        // Borders: the theme's own, unless it is too close to the panel to see (the mean
        // channel difference, 0 to 1).
        let distance = |a: Color32, b: Color32| {
            let channel = |x: u8, y: u8| f32::from(x.abs_diff(y));
            (channel(a.r(), b.r()) + channel(a.g(), b.g()) + channel(a.b(), b.b())) / 765.0
        };
        let border = if distance(self.border, self.panel) < 0.04 {
            lift(0.14)
        } else {
            self.border
        };
        visuals.panel_fill = self.panel;
        // Pop-ups and dialogs sit a step above the panels.
        visuals.window_fill = if self.dark {
            lift(0.05)
        } else {
            self.background
        };
        visuals.window_stroke = egui::Stroke::new(1.0, border);
        visuals.window_corner_radius = egui::CornerRadius::same(2 * crate::look::design::RADIUS);
        visuals.menu_corner_radius = radius;
        let shadow = Color32::from_black_alpha(if self.dark { 110 } else { 40 });
        visuals.window_shadow = egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: shadow,
        };
        visuals.popup_shadow = egui::epaint::Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: shadow,
        };
        visuals.extreme_bg_color = self.background;
        visuals.text_edit_bg_color = Some(self.background);
        visuals.faint_bg_color = lift(0.04);
        visuals.hyperlink_color = self.accent;
        visuals.weak_text_color = Some(self.weak_text);
        visuals.error_fg_color = self.removed;
        // The selected row: a tint of the accent that the theme's text still reads on.
        visuals.selection.bg_fill =
            mix(self.panel, self.accent, if self.dark { 0.32 } else { 0.18 });
        // The selection stroke is the focus ring of text boxes.
        visuals.selection.stroke = egui::Stroke::new(1.0, self.accent);

        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_fill = self.panel;
        widgets.noninteractive.weak_bg_fill = self.panel;
        widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, border);
        widgets.noninteractive.fg_stroke.color = self.text;
        widgets.noninteractive.corner_radius = radius;
        for (state, amount) in [
            (&mut widgets.inactive, 0.08),
            (&mut widgets.hovered, 0.13),
            (&mut widgets.active, 0.19),
            (&mut widgets.open, 0.13),
        ] {
            state.bg_fill = lift(amount + 0.04);
            state.weak_bg_fill = lift(amount);
            state.fg_stroke = egui::Stroke::new(1.0, self.text);
            state.corner_radius = radius;
            state.expansion = 0.0;
        }
        // Text boxes and buttons have a quiet outline that firms up under the pointer.
        widgets.inactive.bg_stroke = egui::Stroke::new(1.0, border);
        widgets.hovered.bg_stroke = egui::Stroke::new(1.0, lift(0.25));
        widgets.active.bg_stroke = egui::Stroke::new(1.0, self.accent);
        widgets.open.bg_stroke = egui::Stroke::new(1.0, lift(0.25));
        visuals
    }
}
