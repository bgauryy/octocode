//! Layer 2 Top Workspace & Command Center Bar:
//! - Left: inline application menu (`File..Help`) or compact `☰`, plus `⬅` `➡` Jump Back/Forward
//! - Center: `[ 🗀 <Workspace> ⏷ | 🔍 Go to File or > Command ]` split pill
//! - Right: `● N active` Background Process Manager popover + Left/Bottom/Right layout toggles

mod chat;

use eframe::egui::{
    self, Align, CornerRadius, Frame, Layout, Margin, Popup, RichText, Sense, Stroke, Ui, Vec2,
};

use crate::app::{Action, App};
use crate::shell::commands::Keymap;
use crate::shell::overlay::OverlayKind;
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;
use tiny_ui::theme::mix;

/// Height of the unified top bar (`32 pt`, matching VS Code's custom command-center title bar).
pub(crate) const TOP_BAR_HEIGHT: f32 = 32.0;

impl App {
    pub(crate) fn top_bar(&mut self, ui: &mut Ui) {
        let total_w = ui.available_width();
        let parked = self.parked_summaries();
        let warm_width = if parked.is_empty() {
            0.0
        } else {
            let label = format!("{} {} warm", icons::ACTIVE_DOT, parked.len());
            design::label_galley(ui, &label, design::SMALL, self.theme.text, f32::INFINITY)
                .size()
                .x
                + 2.0 * f32::from(design::PAD)
                + design::UNIT
                + ui.spacing().item_spacing.x
        };
        let provider_count = self.top_chat_icon_count(total_w);
        let fixed_width = (7.0 + design::points(provider_count))
            * (design::ICON_BUTTON + ui.spacing().item_spacing.x)
            + 2.0 * f32::from(design::PAD)
            + warm_width
            + design::UNIT;
        let inline_fits = self.inline_top_menu_width(ui) + fixed_width + 180.0 <= total_w;
        let show_inline = self.show_inline_menu_bar(total_w, inline_fits);
        // The line under the bar is the panel's own separator: a second one here doubled it.

        ui.horizontal_centered(|ui| {
            ui.add_space(f32::from(design::PAD));

            // 1. Left cluster: Menu bar + Back/Forward navigation
            if self.show_compact_menu_button(show_inline) {
                self.draw_compact_top_menu(ui);
            } else if show_inline {
                self.draw_inline_top_menus(ui);
                ui.add_space(design::UNIT);
            }

            let back_btn = ui.add_enabled(
                self.jump_history.can_go_back(),
                IconButton::new(icons::BACK, &Keymap::hint(ui.ctx(), "Go Back", "Go: Back")),
            );
            if back_btn.clicked() {
                self.actions.push(Action::JumpBack);
            }
            let fwd_btn = ui.add_enabled(
                self.jump_history.can_go_forward(),
                IconButton::new(
                    icons::FORWARD,
                    &Keymap::hint(ui.ctx(), "Go Forward", "Go: Forward"),
                ),
            );
            if fwd_btn.clicked() {
                self.actions.push(Action::JumpForward);
            }

            // 2. Right cluster laid out from the right edge, leaving the middle for the Command Pill
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(f32::from(design::PAD));
                self.draw_top_bar_right(ui, &parked);
                self.top_chat_actions(ui, provider_count);

                // 3. Center Workspace + Command Search Pill inside remaining width
                let rem = ui.available_width();
                if rem >= 180.0 {
                    let pill_w = (rem - 2.0 * design::UNIT).min(460.0);
                    ui.add_space((rem - pill_w) * 0.5);
                    self.draw_center_command_pill(ui, pill_w);
                }
            });
        });
    }

    fn draw_center_command_pill(&mut self, ui: &mut Ui, width: f32) {
        let height = design::ROW + 2.0;
        let (pill_rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        // A text box's fill: the hint reaches the text floor on it, as it does not on a tint.
        let bg = self.theme.background;
        let border = design::line_color(ui);
        ui.painter().rect(
            pill_rect,
            CornerRadius::same(design::RADIUS_LARGE),
            bg,
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );

        let ws_w = (width * 0.44).clamp(76.0, 210.0);
        let ws_rect = egui::Rect::from_min_max(
            pill_rect.min,
            egui::pos2(pill_rect.left() + ws_w, pill_rect.bottom()),
        );
        let search_rect =
            egui::Rect::from_min_max(egui::pos2(ws_rect.right(), pill_rect.top()), pill_rect.max);

        self.draw_workspace_half(ui, ws_rect);
        ui.painter().vline(
            ws_rect.right(),
            pill_rect.y_range().shrink(4.0),
            design::soft_line(ui),
        );
        self.draw_search_half(ui, search_rect);
    }

    fn draw_workspace_half(&mut self, ui: &mut Ui, ws_rect: egui::Rect) {
        let ws_resp = ui.interact(
            ws_rect,
            ui.scope_id().with("topbar-ws-pill"),
            Sense::click(),
        );
        crate::shell::smoke::publish_button(ui.ctx(), "topbar:workspace", ws_rect);
        if ws_resp.hovered() {
            ui.painter().rect_filled(
                ws_rect,
                CornerRadius::same(design::RADIUS_LARGE),
                design::hover_fill(ui),
            );
        }
        design::focus_ring(ui, &ws_resp);
        let ws_icon = match &self.workspace_spec {
            tiny_core::config::WorkspaceSpec::MultiRoot { .. } => icons::WORKSPACE,
            _ => icons::FOLDER,
        };
        let name = if self.workspace_spec.is_empty() {
            "Open Folder…".to_owned()
        } else {
            self.workspace_spec.display_name()
        };
        let accessible = format!("Switch Project or Workspace: {name}");
        ws_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &accessible));
        let pad = f32::from(design::PAD);
        let arrow = design::label_galley(
            ui,
            icons::EXPANDED,
            design::STATUS_TEXT,
            self.theme.weak_text,
            f32::INFINITY,
        );
        let arrow_x = ws_rect.right() - pad - arrow.size().x;
        design::paint_left(ui, ws_rect, arrow_x, arrow);
        let label = format!("{ws_icon} {name}");
        let ws_gal = design::label_galley(
            ui,
            &label,
            design::STATUS_TEXT,
            self.theme.text,
            arrow_x - ws_rect.left() - pad - design::UNIT,
        );
        design::paint_left(ui, ws_rect, ws_rect.left() + pad, ws_gal);
        if ws_resp
            .on_hover_text(format!(
                "{name}\n{}",
                Keymap::hint(
                    ui.ctx(),
                    "Switch Project or Workspace",
                    "File: Open Recent…"
                )
            ))
            .clicked()
        {
            self.actions.push(Action::Open(OverlayKind::Recent));
        }
    }

    fn draw_search_half(&mut self, ui: &mut Ui, search_rect: egui::Rect) {
        let search_resp = ui.interact(
            search_rect,
            ui.scope_id().with("topbar-search-pill"),
            Sense::click(),
        );
        crate::shell::smoke::publish_button(ui.ctx(), "topbar:search", search_rect);
        if search_resp.hovered() {
            ui.painter().rect_filled(
                search_rect,
                CornerRadius::same(design::RADIUS_LARGE),
                design::hover_fill(ui),
            );
        }
        design::focus_ring(ui, &search_resp);
        let search_text = if self.workspace_spec.is_empty() {
            format!("{}  Run a command…", icons::SEARCH)
        } else {
            format!("{}  Go to file or > command", icons::SEARCH)
        };
        let accessible = if self.workspace_spec.is_empty() {
            "Run a command"
        } else {
            "Go to file or run a command"
        };
        search_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, accessible));
        let s_gal = design::label_galley(
            ui,
            &search_text,
            design::STATUS_TEXT,
            self.theme.weak_text,
            search_rect.width() - 2.0 * f32::from(design::PAD),
        );
        design::paint_left(
            ui,
            search_rect,
            search_rect.left() + f32::from(design::PAD),
            s_gal,
        );
        if search_resp
            .on_hover_text(format!(
                "{} or {}",
                Keymap::hint(ui.ctx(), "Go to File", "Go to File…"),
                Keymap::hint(ui.ctx(), "Commands", "Show All Commands")
            ))
            .clicked()
        {
            let kind = if self.workspace_spec.is_empty() {
                OverlayKind::Commands
            } else {
                OverlayKind::Files
            };
            self.actions.push(Action::Open(kind));
        }
    }

    fn draw_top_bar_right(&mut self, ui: &mut Ui, parked: &[crate::app::workspace::ParkedSummary]) {
        if ui
            .add(IconButton::new(
                icons::PLUGINS,
                "Toggle Secondary Side Bar (Agent, Activity & Panels)",
            ))
            .clicked()
        {
            self.actions.push(Action::ToggleAgentPanel);
        }
        if ui
            .add(IconButton::new(icons::COLLAPSE_ALL, "Toggle Bottom Panel"))
            .clicked()
        {
            if self.show_terminal {
                self.hide_bottom_panel();
            } else {
                self.actions.push(Action::ToggleTerminal);
            }
        }
        if ui
            .add(IconButton::new(
                icons::FILES,
                &Keymap::hint(ui.ctx(), "Toggle Primary Side Bar", "View: Toggle Side Bar"),
            ))
            .clicked()
        {
            self.actions.push(Action::ToggleSidebar);
        }

        if !parked.is_empty() {
            ui.add_space(design::UNIT);
            let has_attn = parked
                .iter()
                .any(|p| p.attention != crate::app::workspace::WorkspaceAttention::None);
            let col = if has_attn {
                self.theme.accent
            } else {
                self.theme.text
            };
            let badge_text = format!("{} {} warm", icons::ACTIVE_DOT, parked.len());
            let gal = design::label_galley(ui, &badge_text, design::SMALL, col, f32::INFINITY);
            let w = gal.size().x + 2.0 * f32::from(design::PAD);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, design::ROW), Sense::click());
            crate::shell::smoke::publish_button(ui.ctx(), "topbar:warm-processes", rect);
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(design::PILL),
                mix(self.theme.panel, self.theme.accent, 0.14),
            );
            design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), gal);
            Popup::menu(&resp).show(|ui| {
                ui.set_min_width(300.0);
                ui.set_max_width(360.0);
                Frame::NONE
                    .inner_margin(Margin::same(design::PAD / 2))
                    .show(ui, |ui| {
                        crate::shell::panels::heading(ui, "Background Workspaces");
                        ui.add_space(design::UNIT);
                        for item in parked {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&item.name).strong());
                                let pill = item.status_pill();
                                if !pill.is_empty() {
                                    ui.label(
                                        RichText::new(pill)
                                            .size(design::SMALL)
                                            .color(self.theme.weak_text),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                if design::button(ui, "Switch").clicked() {
                                    self.actions
                                        .push(Action::SwitchWorkspace(item.spec.clone()));
                                    ui.close();
                                }
                                if item.has_lsp && design::button(ui, "Stop LSP").clicked() {
                                    self.actions.push(Action::StopParkedLsp(item.key.clone()));
                                }
                                if item.shells > 0 && design::button(ui, "Kill Shells").clicked() {
                                    self.actions
                                        .push(Action::KillParkedShells(item.key.clone()));
                                }
                                if design::button(ui, "Close").clicked() {
                                    self.actions
                                        .push(Action::CloseParkedWorkspace(item.key.clone()));
                                }
                            });
                            ui.separator();
                        }
                    });
            });
        }
    }
}
