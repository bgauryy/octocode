use egui::Ui;

use crate::{design, icons, theme::Theme};

use super::{section, state};
use design::{IconButton, TabKind, toolbar};

pub(super) fn buttons(ui: &mut Ui, theme: &Theme) {
    section(ui, "Buttons");
    state(ui, "sample-buttons", ("", false), |ui, (pressed, split)| {
        ui.horizontal_wrapped(|ui| {
            for (label, response) in [
                (
                    "Primary",
                    design::primary_button(ui, "Primary", theme.on_accent(), 0.0),
                ),
                ("Danger", design::danger_button(ui, "Danger", 0.0)),
                ("Secondary", design::button(ui, "Secondary")),
            ] {
                if response.clicked() {
                    *pressed = label;
                }
            }
        });
        ui.add_enabled_ui(false, |ui| {
            ui.horizontal_wrapped(|ui| {
                design::primary_button(ui, "Primary", theme.on_accent(), 0.0);
                design::danger_button(ui, "Danger", 0.0);
                design::button(ui, "Secondary");
            });
        });
        ui.horizontal_wrapped(|ui| {
            for (label, selected) in [("Unified", false), ("Split", true)] {
                if design::segment(ui, label, label, *split == selected).clicked() {
                    *split = selected;
                }
            }
            if !pressed.is_empty() {
                design::panel::note(ui, &format!("{pressed} pressed"));
            }
        });
    });
}

pub(super) fn small_controls(ui: &mut Ui) {
    section(ui, "Icon buttons and toolbar");
    state(ui, "sample-toolbar", Bar::default(), |ui, bar| bar.show(ui));
}

#[derive(Clone, Default)]
struct Bar {
    case_sensitive: bool,
    details: bool,
    model: bool,
    added: usize,
}

impl Bar {
    fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(IconButton::new(icons::RELOAD, "Reset toolbar"))
                .clicked()
            {
                *self = Self::default();
            }
            if ui
                .add(IconButton::toggle(
                    icons::MORE,
                    "Show toolbar details",
                    self.details,
                ))
                .clicked()
            {
                self.details = !self.details;
            }
            if ui
                .add(IconButton::toggle("Aa", "Match case", self.case_sensitive))
                .clicked()
            {
                self.case_sensitive = !self.case_sensitive;
            }
            ui.add_enabled(false, IconButton::new(icons::CLOSE, "Disabled close"));
        });
        toolbar::row(ui, |ui| {
            if toolbar::icon(ui, icons::NEW, "Add sample item").clicked() {
                self.added = self.added.saturating_add(1);
            }
            for (label, model) in [("Profile", false), ("Model", true)] {
                if toolbar::control(ui, label, label, self.model == model, f32::INFINITY).clicked()
                {
                    self.model = model;
                }
            }
            toolbar::remaining(ui, |ui| {
                if toolbar::icon(ui, icons::CLOSE, "Remove sample item").clicked() {
                    self.added = self.added.saturating_sub(1);
                }
                if toolbar::icon(ui, icons::SETTINGS, "Show toolbar details").clicked() {
                    self.details = !self.details;
                }
            });
        });
        design::title_bar(ui, "Title bar", |ui| {
            if ui
                .add(IconButton::new(icons::RELOAD, "Reset toolbar"))
                .clicked()
            {
                *self = Self::default();
            }
            if ui
                .add(IconButton::toggle(
                    icons::MORE,
                    "Show toolbar details",
                    self.details,
                ))
                .clicked()
            {
                self.details = !self.details;
            }
        });
        if self.details || self.added > 0 {
            let mode = if self.case_sensitive {
                " · case-sensitive"
            } else {
                ""
            };
            design::panel::note(ui, &format!("{} sample items{mode}", self.added));
        }
    }
}

pub(super) fn editor_tabs(ui: &mut Ui, theme: &Theme) {
    state(
        ui,
        "sample-editor-tabs",
        (0_usize, [true; 3]),
        |ui, (active, open)| {
            let mut row = toolbar::tab_row(ui, |ui| {
                if ui
                    .add(IconButton::new(icons::RELOAD, "Restore sample tabs"))
                    .clicked()
                {
                    *open = [true; 3];
                    *active = 0;
                }
            });
            toolbar::tabs(&mut row, "gallery-editor-tabs", |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (index, title) in ["active.rs", "unsaved.rs", "preview.rs"]
                    .into_iter()
                    .enumerate()
                {
                    if !open[index] {
                        continue;
                    }
                    let kind = TabKind::Editor {
                        active_fill: theme.background,
                        deleted: false,
                        preview: index == 2,
                    };
                    let result = design::tab(ui, kind, title, index == *active, index == 1, title);
                    if result.close {
                        open[index] = false;
                        if *active == index {
                            *active = open.iter().position(|visible| *visible).unwrap_or_default();
                        }
                    } else if result.response.clicked() {
                        *active = index;
                    }
                }
            });
        },
    );
}
