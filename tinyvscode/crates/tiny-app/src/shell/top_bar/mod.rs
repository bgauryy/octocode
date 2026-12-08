//! Layer 2 Top Workspace & Command Center Bar:
//! - Left: inline application menu (`File..Help`) or compact `☰`, plus `⬅` `➡` Jump Back/Forward
//! - Center: `[ 🗀 <Workspace> ⏷ | 🔍 Go to File or > Command ]` split pill
//! - Right: `● N active` Background Process Manager popover + Left/Bottom/Right layout toggles

use eframe::egui::{
    self, Align, CornerRadius, Frame, Layout, Margin, Popup, RichText, Sense, Stroke, Ui, Vec2,
};

use crate::app::{Action, App};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::look::theme::mix;
use crate::shell::overlay::OverlayKind;

/// Height of the unified top bar (`32 pt`, matching VS Code's custom command-center title bar).
pub(crate) const TOP_BAR_HEIGHT: f32 = 32.0;

impl App {
    pub(crate) fn top_bar(&mut self, ui: &mut Ui) {
        let total_w = ui.available_width();
        let bar_rect = ui.max_rect();
        ui.painter().hline(
            bar_rect.x_range(),
            bar_rect.bottom() - 0.5,
            Stroke::new(1.0, design::line_color(ui)),
        );

        ui.horizontal_centered(|ui| {
            ui.add_space(f32::from(design::PAD));

            // 1. Left cluster: Menu bar + Back/Forward navigation
            if self.show_compact_menu_button(total_w) {
                self.draw_compact_top_menu(ui);
            } else if self.show_inline_menu_bar(total_w) {
                self.draw_inline_top_menus(ui);
                ui.add_space(design::UNIT);
            }

            let back_btn = ui.add_enabled(
                self.jump_history.can_go_back(),
                IconButton::new(icons::BACK, "Go Back (Cmd/Ctrl+Alt+Left)"),
            );
            if back_btn.clicked() {
                self.actions.push(Action::JumpBack);
            }
            let fwd_btn = ui.add_enabled(
                self.jump_history.can_go_forward(),
                IconButton::new(icons::FORWARD, "Go Forward (Cmd/Ctrl+Alt+Right)"),
            );
            if fwd_btn.clicked() {
                self.actions.push(Action::JumpForward);
            }

            // 2. Right cluster laid out from the right edge, leaving the middle for the Command Pill
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(f32::from(design::PAD));
                self.draw_top_bar_right(ui);

                // 3. Center Workspace + Command Search Pill inside remaining width
                let rem = ui.available_width();
                if rem >= 180.0 {
                    let pill_w = rem.min(460.0);
                    let pad_each = ((rem - pill_w) * 0.5).max(4.0);
                    ui.add_space(pad_each);
                    self.draw_center_command_pill(ui, pill_w);
                }
            });
        });
    }

    fn draw_center_command_pill(&mut self, ui: &mut Ui, width: f32) {
        let height = design::ROW + 2.0;
        let (pill_rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let bg = mix(self.theme.panel, self.theme.text, 0.06);
        let border = design::line_color(ui);
        ui.painter().rect(
            pill_rect,
            CornerRadius::same(design::RADIUS + 2),
            bg,
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );

        let ws_w = (width * 0.44).clamp(110.0, 210.0);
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
            Stroke::new(1.0, border),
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
                CornerRadius::same(design::RADIUS + 2),
                design::hover_fill(ui),
            );
        }
        let ws_icon = match &self.workspace_spec {
            tiny_config::WorkspaceSpec::MultiRoot { .. } => icons::WORKSPACE,
            _ => icons::FOLDER,
        };
        let ws_label = if self.workspace_spec.is_empty() {
            format!("{ws_icon} Open Folder… {}", icons::EXPANDED)
        } else {
            format!(
                "{ws_icon} {} {}",
                self.workspace_spec.display_name(),
                icons::EXPANDED
            )
        };
        let ws_gal = design::label_galley(
            ui,
            &ws_label,
            design::STATUS_TEXT,
            self.theme.text,
            ws_rect.width() - 2.0 * f32::from(design::PAD),
        );
        design::paint_left(ui, ws_rect, ws_rect.left() + f32::from(design::PAD), ws_gal);
        if ws_resp
            .on_hover_text("Switch Project or Workspace (Cmd/Ctrl+Alt+P)")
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
                CornerRadius::same(design::RADIUS + 2),
                design::hover_fill(ui),
            );
        }
        let search_text = if self.workspace_spec.is_empty() {
            format!("{}  Run a command…", icons::SEARCH)
        } else {
            format!("{}  Go to file or > command", icons::SEARCH)
        };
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
            .on_hover_text("Go to File (Cmd/Ctrl+P) or Commands (Cmd/Ctrl+Shift+P)")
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

    fn draw_top_bar_right(&mut self, ui: &mut Ui) {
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
            .add(IconButton::new(
                icons::COLLAPSE_ALL,
                "Toggle Bottom Panel (Ctrl+`)",
            ))
            .clicked()
        {
            self.actions.push(Action::ToggleTerminal);
        }
        if ui
            .add(IconButton::new(
                icons::FILES,
                "Toggle Primary Side Bar (Cmd/Ctrl+B)",
            ))
            .clicked()
        {
            self.actions.push(Action::ToggleSidebar);
        }

        let parked = self.parked_summaries();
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
                        for item in &parked {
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
