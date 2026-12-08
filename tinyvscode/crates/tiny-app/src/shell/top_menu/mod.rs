//! Layer 1 Application Menu Bar (`File | Edit | Selection | View | Go | Run | Terminal | Window | Help`).
//! Renders inline in the top header or collapses cleanly into `☰` on narrow windows (`MenuBarMode::Auto`).

mod items;

use eframe::egui::{CornerRadius, Popup, Sense, Ui, Vec2};
use tiny_config::MenuBarMode;

use crate::app::App;
use crate::look::design::{self, IconButton};
use crate::look::icons;

pub(crate) const TOP_MENUS: [&str; 9] = [
    "File",
    "Edit",
    "Selection",
    "View",
    "Go",
    "Run",
    "Terminal",
    "Window",
    "Help",
];

/// Window width threshold below which `MenuBarMode::Auto` collapses into `☰`.
const AUTO_COMPACT_BELOW: f32 = 960.0;

impl App {
    /// Whether the inline `File | Edit | … | Help` row should appear on the left of the top bar.
    pub(crate) fn show_inline_menu_bar(&self, available_width: f32, inline_fits: bool) -> bool {
        match self.config.menu_bar {
            MenuBarMode::Top => inline_fits,
            MenuBarMode::Auto => inline_fits && available_width >= AUTO_COMPACT_BELOW,
            MenuBarMode::Compact | MenuBarMode::Off => false,
        }
    }

    /// Whether the compact `☰` button should appear on the left of the top bar.
    pub(crate) fn show_compact_menu_button(&self, show_inline: bool) -> bool {
        self.config.menu_bar != MenuBarMode::Off && !show_inline
    }

    pub(crate) fn inline_top_menu_width(&self, ui: &Ui) -> f32 {
        TOP_MENUS
            .iter()
            .map(|section| {
                design::label_galley(
                    ui,
                    section,
                    design::STATUS_TEXT,
                    self.theme.text,
                    f32::INFINITY,
                )
                .size()
                .x + 2.0 * f32::from(design::PAD)
                    + 2.0
            })
            .sum()
    }

    /// Draws the inline `File | Edit | Selection | View | Go | Run | Terminal | Window | Help` strip.
    pub(crate) fn draw_inline_top_menus(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 2.0;
        for section in TOP_MENUS {
            let galley = design::label_galley(
                ui,
                section,
                design::STATUS_TEXT,
                self.theme.text,
                f32::INFINITY,
            );
            let width = galley.size().x + 2.0 * f32::from(design::PAD);
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(width, design::ROW + 2.0), Sense::click());
            crate::shell::smoke::publish_button(ui.ctx(), &format!("top-menu:{section}"), rect);
            if response.hovered() || Popup::is_id_open(ui.ctx(), response.id) {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(design::RADIUS),
                    design::hover_fill(ui),
                );
            }
            design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), galley);
            Popup::menu(&response).show(|ui| {
                ui.set_min_width(design::MENU_WIDTH + 40.0);
                self.populate_top_menu_section(ui, section);
            });
        }
    }

    /// Draws the compact `☰` button whose popup offers all 9 top-level menu sections.
    pub(crate) fn draw_compact_top_menu(&mut self, ui: &mut Ui) {
        let btn = ui.add(IconButton::new(icons::MENU, "Application Menu"));
        crate::shell::smoke::publish_button(ui.ctx(), "top-menu:compact", btn.rect);
        Popup::menu(&btn).show(|ui| {
            ui.set_min_width(design::MENU_WIDTH + 20.0);
            for section in TOP_MENUS {
                design::submenu(ui, section, |ui| {
                    ui.set_min_width(design::MENU_WIDTH + 40.0);
                    self.populate_top_menu_section(ui, section);
                });
            }
        });
    }
}
