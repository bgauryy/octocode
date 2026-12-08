//! The bottom panel's header (the view pills, the panel actions and, when the terminal list
//! is hidden, compact terminal tabs) and its Problems view.

use eframe::egui::{
    self, Align, CornerRadius, Key, Layout, Popup, Pos2, Rect, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};

use super::glyphs::{
    paint_chevron_glyph, paint_split_glyph, procedural_icon_button, terminal_row_tooltip,
};
use super::terminal::RenameEnd;
use super::{menu_command, with_shortcut};
use crate::app::{Action, App, BottomView, TerminalDo};
use crate::look::design::{self, IconButton, TabKind};
use crate::look::icons;
use crate::look::theme::mix;
use crate::shell::menu;

impl App {
    /// The header bar of the bottom panel: VS Code / Cursor pill tabs (`Terminal`, `Problems`)
    /// at the left, optional compact horizontal tabs when the right-side list is hidden, and
    /// panel actions (`+`, `Split`, `…`, `Maximize/Restore`, `×`) at the right.
    pub(super) fn bottom_panel_header(
        &mut self,
        ui: &mut Ui,
        can_use_shells: bool,
        show_horiz_tabs: bool,
    ) {
        let size = Vec2::new(ui.available_width(), design::TAB);
        let (rect, bar_resp) = ui.allocate_exact_size(size, Sense::click());
        // The line above is the panel's own separator; only the one under the header is ours.
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, design::line_color(ui)),
        );

        let on_terminal = self.bottom_view == BottomView::Terminal;
        let pills_right = self.view_pills(ui, rect);
        let tools = self.header_tools(ui, rect, on_terminal && can_use_shells);

        // Double-clicking empty space in the header toggles Maximize/Restore.
        let blank_rect = Rect::from_min_max(
            Pos2::new(pills_right, rect.top()),
            Pos2::new(tools.left() - design::UNIT, rect.bottom()),
        );
        if bar_resp.double_clicked()
            && ui
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| blank_rect.contains(p))
        {
            self.actions.push(Action::ToggleMaximizeTerminal);
        }

        if !on_terminal || !can_use_shells || !show_horiz_tabs {
            return;
        }
        self.horizontal_terminal_tabs(ui, blank_rect);
    }

    /// The rounded view pills at the left (`Terminal`, `Problems`). Returns where the empty
    /// space after them starts.
    fn view_pills(&mut self, ui: &mut Ui, rect: Rect) -> f32 {
        let (errors, warnings) = self.problem_counts();
        let total_problems = errors + warnings;
        let mut cursor_x = rect.left() + 2.0 * design::UNIT;
        let pill_h = design::ROW + design::MARK;
        let pill_y = rect.center().y;

        for (view, label, count) in [
            (BottomView::Terminal, "Terminal", 0usize),
            (BottomView::Problems, "Problems", total_problems),
        ] {
            let active = self.bottom_view == view;
            let text_col = if active {
                self.theme.text
            } else {
                self.theme.weak_text
            };
            let galley =
                design::label_galley(ui, label, design::TEXT, text_col, rect.width() * 0.4);
            let badge_txt = (count > 0).then(|| {
                if count > 99 {
                    "99+".to_owned()
                } else {
                    count.to_string()
                }
            });
            let badge_galley = badge_txt.as_deref().map(|b| {
                design::label_galley(ui, b, design::BADGE, self.theme.text, f32::INFINITY)
            });
            let badge_w = badge_galley.as_ref().map_or(0.0, |g| {
                (g.size().x + 2.0 * design::UNIT).max(design::BADGE_HEIGHT) + design::UNIT
            });
            let w = galley.size().x + 4.0 * design::UNIT + badge_w;
            let pill_rect = Rect::from_min_size(
                Pos2::new(cursor_x, pill_y - pill_h * 0.5),
                Vec2::new(w, pill_h),
            );
            let resp = ui.interact(
                pill_rect,
                egui::Id::unique(("bottom-pill", label)),
                Sense::click(),
            );
            if active {
                ui.painter().rect_filled(
                    pill_rect,
                    CornerRadius::same(design::RADIUS),
                    design::chosen_fill(ui),
                );
            } else if resp.hovered() {
                ui.painter().rect_filled(
                    pill_rect,
                    CornerRadius::same(design::RADIUS),
                    design::hover_fill(ui),
                );
            }
            design::paint_left(ui, pill_rect, pill_rect.left() + 2.0 * design::UNIT, galley);
            if let Some(bg) = badge_galley {
                let bw = (bg.size().x + 2.0 * design::UNIT).max(design::BADGE_HEIGHT);
                let brect = Rect::from_center_size(
                    Pos2::new(
                        pill_rect.right() - 2.0 * design::UNIT - bw * 0.5,
                        pill_rect.center().y,
                    ),
                    Vec2::new(bw, design::BADGE_HEIGHT),
                );
                let bfill = if errors > 0 {
                    mix(self.theme.panel, ui.visuals().error_fg_color, 0.28)
                } else {
                    mix(self.theme.panel, self.theme.text, 0.16)
                };
                ui.painter()
                    .rect_filled(brect, CornerRadius::same(design::PILL), bfill);
                design::paint_centered(ui, brect.center(), bg, self.theme.text);
            }
            if resp.clicked() {
                self.bottom_view = view;
                if view == BottomView::Terminal {
                    self.focus_terminal = true;
                } else {
                    self.terminal_focused = false;
                }
            }
            cursor_x = pill_rect.right() + design::UNIT;
        }
        cursor_x + design::UNIT
    }

    /// The action toolbar at the right: `[+]  [Split]  […]  [^/v]  [×]`; the terminal actions
    /// only with `terminal_tools`. Returns the toolbar's rectangle.
    fn header_tools(&mut self, ui: &mut Ui, rect: Rect, terminal_tools: bool) -> Rect {
        let tools_width = 5.5 * (design::ICON_BUTTON + design::UNIT) + 2.0 * design::UNIT;
        let tools = Rect::from_min_max(
            Pos2::new(rect.right() - tools_width, rect.top()),
            Pos2::new(rect.right() - 1.5 * design::UNIT, rect.bottom()),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(tools)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT * 0.5;
                let hide = with_shortcut(ui.ctx(), "Hide panel", "View: Toggle Terminal");
                if ui.add(IconButton::new(icons::CLOSE, &hide)).clicked() {
                    self.actions.push(Action::ToggleTerminal);
                }

                let max_tip = if self.terminal_maximized {
                    "Restore panel size"
                } else {
                    "Maximize panel size"
                };
                let is_max = self.terminal_maximized;
                if procedural_icon_button(ui, max_tip, is_max, |painter, r, col| {
                    paint_chevron_glyph(painter, r, col, !is_max);
                })
                .clicked()
                {
                    self.actions.push(Action::ToggleMaximizeTerminal);
                }

                if terminal_tools {
                    self.terminal_more_menu(ui);

                    let split_tip =
                        with_shortcut(ui.ctx(), "Split terminal", "Terminal: Split Terminal");
                    if procedural_icon_button(ui, &split_tip, false, paint_split_glyph).clicked() {
                        self.actions.push(Action::SplitTerminal);
                    }
                    let new = with_shortcut(ui.ctx(), "New terminal", "Terminal: New Terminal");
                    if ui
                        .add(IconButton::new(icons::NEW, &new).size(design::TITLE))
                        .clicked()
                    {
                        self.actions.push(Action::NewTerminal);
                    }
                }
            },
        );
        tools
    }

    /// The `…` menu of the terminal actions.
    fn terminal_more_menu(&mut self, ui: &mut Ui) {
        let more = ui.add(IconButton::new(icons::MORE, "More terminal actions"));
        let show_list = self.show_terminal_list;
        let mut menu_actions = Vec::new();
        Popup::menu(&more).show(|ui| {
            ui.set_min_width(design::MENU_WIDTH);
            menu_command(
                ui,
                "Terminal: New Terminal",
                "New Terminal",
                true,
                &mut menu_actions,
            );
            menu_command(
                ui,
                "Terminal: Split Terminal",
                "Split Terminal",
                true,
                &mut menu_actions,
            );
            ui.separator();
            let find_shortcut = if cfg!(target_os = "macos") {
                "Cmd+F"
            } else {
                "Ctrl+Shift+H"
            };
            if ui
                .add(design::menu_entry(
                    "Find in Terminal",
                    find_shortcut.into(),
                    false,
                ))
                .clicked()
            {
                menu_actions.push(Action::Terminal(TerminalDo::Find));
            }
            let clear_shortcut = if cfg!(target_os = "macos") {
                "Cmd+K"
            } else {
                "Ctrl+Shift+K"
            };
            if ui
                .add(design::menu_entry(
                    "Clear Terminal",
                    clear_shortcut.into(),
                    false,
                ))
                .clicked()
            {
                menu_actions.push(Action::Terminal(TerminalDo::Clear));
            }
            menu_command(
                ui,
                "Terminal: Rename Terminal…",
                "Rename Terminal…",
                true,
                &mut menu_actions,
            );
            ui.separator();
            let toggle_lbl = if show_list {
                "Hide Terminal List"
            } else {
                "Show Terminal List"
            };
            if design::menu_item(ui, toggle_lbl, String::new(), true).clicked() {
                menu_actions.push(Action::ToggleTerminalList);
            }
            menu_command(
                ui,
                "Terminal: Close Terminal",
                "Kill Terminal",
                true,
                &mut menu_actions,
            );
        });
        self.actions.extend(menu_actions);
    }

    /// Compact fallback horizontal tabs when the right-side terminal list is hidden or narrow.
    fn horizontal_terminal_tabs(&mut self, ui: &mut Ui, blank_rect: Rect) {
        let (mut select, mut close, mut rename) = (None, None, None);
        ui.scope_builder(UiBuilder::new().max_rect(blank_rect), |ui| {
            ScrollArea::horizontal()
                .id_salt("terminal-tabs-horiz")
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for (index, tab) in self.terminals.iter().enumerate() {
                            if let Some((renamed, text)) = &mut self.renaming
                                && *renamed == index
                            {
                                let edit = ui.add(
                                    egui::TextEdit::singleline(text)
                                        .desired_width(design::TAB_MAX / 2.0),
                                );
                                if !edit.has_focus() && !edit.lost_focus() {
                                    edit.request_focus();
                                }
                                if ui.input(|input| input.key_pressed(Key::Escape)) {
                                    rename = Some(RenameEnd::Cancelled);
                                } else if edit.lost_focus() {
                                    rename = Some(RenameEnd::Named(text.trim().to_owned()));
                                }
                                continue;
                            }
                            let active = index == self.active_terminal;
                            let mut tab_ui = design::tab(
                                ui,
                                TabKind::Panel,
                                &tab.title,
                                active,
                                tab.terminal.has_unread_output() && !active,
                                "",
                            );
                            if !egui::DragAndDrop::has_any_payload(ui.ctx()) {
                                tab_ui.response = tab_ui.response.on_hover_ui(|ui| {
                                    ui.label(terminal_row_tooltip(tab));
                                });
                            }
                            let count = self.terminals.len();
                            menu::attach(
                                ui,
                                &tab_ui.response,
                                menu::key::terminal_tab(index),
                                || menu::Target::TerminalTab { index, count },
                            );
                            if tab_ui.close {
                                close = Some(index);
                            } else if tab_ui.response.double_clicked() {
                                let seed = tab
                                    .custom_title
                                    .clone()
                                    .unwrap_or_else(|| tab.title.clone());
                                self.renaming = Some((index, seed));
                            } else if tab_ui.response.clicked() {
                                select = Some(index);
                            }
                        }
                    });
                });
        });
        self.apply_terminal_tab_edits(select, close, rename);
    }
}
