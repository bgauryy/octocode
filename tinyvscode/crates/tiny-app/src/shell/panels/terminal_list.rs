//! The list of open terminals at the right of the terminal panel (VS Code / Cursor style):
//! a `>_` icon, split group connectors (`┌`/`├`/`└`), the smart disambiguated title, an
//! unread activity dot, and inline hover quick-actions (`Split`, `Kill`).

use eframe::egui::{
    self, CornerRadius, Key, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2,
};

use super::glyphs::{InlineIconBtn, terminal_row_tooltip};
use super::terminal::RenameEnd;
use crate::app::App;
use crate::shell::menu;
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;
use tiny_ui::theme::mix;

/// A terminal row: a list row with a point above and below for its outline.
const ROW_H: f32 = design::ROW + 2.0;
/// A row's split and kill buttons.
const ROW_BUTTON: f32 = 18.0;
/// How far a row's fill and its accent mark sit inside the row.
const ROW_INSET: f32 = 3.0;
/// The room kept at a row's right for its buttons: shown under the pointer, else the status dot.
const ACTIONS_SHOWN: f32 = 42.0;
const ACTIONS_HIDDEN: f32 = 14.0;

/// Where a row sits among its neighbours.
#[derive(Clone, Copy)]
struct Place {
    /// The row above is in the same split group.
    prev_same: bool,
    /// The row below is in the same split group.
    next_same: bool,
    /// Another pane of the group on show, not the active one.
    sibling_visible: bool,
}

/// How a row is drawn on this frame.
#[derive(Clone, Copy)]
struct Look {
    full_row: Rect,
    bg_rect: Rect,
    active: bool,
    hovered: bool,
}

/// What a row of the list was clicked for on this frame. One pointer click lands on one
/// widget, and a row ignores a click its quick actions took, so a frame has at most one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Click {
    Nothing,
    Select,
    Close,
    Split,
    Rename,
}

/// The name box of the row being renamed. Escape cancels; leaving the box keeps the name.
fn rename_row(ui: &mut Ui, text: &mut String, rename: &mut Option<RenameEnd>) {
    let row_w = (ui.available_width() - 2.0 * design::UNIT).max(60.0);
    ui.horizontal(|ui| {
        ui.add_space(design::UNIT);
        let edit = ui.add(egui::TextEdit::singleline(text).desired_width(row_w));
        if !edit.has_focus() && !edit.lost_focus() {
            edit.request_focus();
        }
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            *rename = Some(RenameEnd::Cancelled);
        } else if edit.lost_focus() {
            *rename = Some(RenameEnd::Named(text.trim().to_owned()));
        }
    });
}

/// The `Split` and `Kill` buttons of a hovered row. Returns which was clicked.
fn quick_actions(ui: &mut Ui, index: usize, look: Look) -> (bool, bool) {
    let kill_rect = Rect::from_center_size(
        Pos2::new(look.bg_rect.right() - 11.0, look.full_row.center().y),
        Vec2::splat(ROW_BUTTON),
    );
    let split_rect = Rect::from_center_size(
        Pos2::new(kill_rect.left() - 10.0, look.full_row.center().y),
        Vec2::splat(ROW_BUTTON),
    );
    let split_btn = ui.put(
        split_rect,
        InlineIconBtn {
            id_salt: ("row-split", index),
            tooltip: "Split terminal",
            paint: design::glyphs::split_pane,
        },
    );
    let kill_btn = ui.put(
        kill_rect,
        IconButton::new(icons::KILL, "Kill terminal").size(design::SMALL),
    );
    (split_btn.clicked(), kill_btn.clicked())
}

impl App {
    /// Right-hand vertical list of open terminals (VS Code / Cursor style): `>_` icon, split
    /// group connectors (`┌`/`├`/`└`), smart disambiguated title, unread activity dot, and
    /// inline hover quick-actions (`Split`, `Kill`).
    pub(super) fn terminal_instance_list(&mut self, ui: &mut Ui, list_rect: Rect) {
        ui.painter().rect_filled(list_rect, 0.0, self.theme.panel);

        let active_group = self.terminals.get(self.active_terminal).map(|t| t.group_id);
        let (mut select, mut close, mut split, mut rename) = (None, None, None, None);

        let inner = list_rect.shrink2(Vec2::new(0.0, ROW_INSET));
        let count = self.terminals.len();
        let row_h = ROW_H;
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            if self.renaming.is_none() {
                tiny_ui::list::virtual_list(
                    ui,
                    egui::Id::unique("terminal-tabs"),
                    row_h,
                    count,
                    None,
                    None,
                    |ui, row_range| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for index in row_range {
                            self.render_terminal_list_row(
                                ui,
                                index,
                                count,
                                active_group,
                                &mut select,
                                &mut close,
                                &mut split,
                            );
                        }
                    },
                );
            } else {
                ScrollArea::vertical()
                    .id_salt("terminal-tabs")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for index in 0..count {
                            if let Some((renamed, text)) = &mut self.renaming
                                && *renamed == index
                            {
                                rename_row(ui, text, &mut rename);
                                continue;
                            }
                            self.render_terminal_list_row(
                                ui,
                                index,
                                count,
                                active_group,
                                &mut select,
                                &mut close,
                                &mut split,
                            );
                        }
                    });
            }
        });

        self.apply_terminal_tab_edits(select, close, rename);
        if let Some(index) = split {
            self.split_terminal(index);
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "collects single-frame row action intents across virtualized and non-virtualized loops"
    )]
    fn render_terminal_list_row(
        &mut self,
        ui: &mut Ui,
        index: usize,
        count: usize,
        active_group: Option<u64>,
        select: &mut Option<usize>,
        close: &mut Option<usize>,
        split: &mut Option<usize>,
    ) {
        let prev_same =
            index > 0 && self.terminals[index - 1].group_id == self.terminals[index].group_id;
        let next_same = index + 1 < count
            && self.terminals[index + 1].group_id == self.terminals[index].group_id;
        let active = index == self.active_terminal;
        let place = Place {
            prev_same,
            next_same,
            sibling_visible: !active && Some(self.terminals[index].group_id) == active_group,
        };
        match self.terminal_row(ui, index, count, place) {
            Click::Nothing => {}
            Click::Split => *split = Some(index),
            Click::Close => *close = Some(index),
            Click::Select => *select = Some(index),
            Click::Rename => {
                let tab = &self.terminals[index];
                let seed = tab
                    .custom_title
                    .clone()
                    .unwrap_or_else(|| tab.title.clone());
                self.renaming = Some((index, seed));
            }
        }
    }

    /// One row of the list: its fill, label and actions, its menu and tooltip.
    fn terminal_row(&self, ui: &mut Ui, index: usize, count: usize, place: Place) -> Click {
        let tab = &self.terminals[index];
        let active = index == self.active_terminal;

        let row_h = ROW_H;
        let (full_row, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        let bg_rect = full_row.shrink2(Vec2::new(ROW_INSET, 0.0));
        let ptr_inside = ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| full_row.contains(p));
        let hovered = response.hovered() || ptr_inside;
        let look = Look {
            full_row,
            bg_rect,
            active,
            hovered,
        };
        self.paint_row(ui, index, place, look);

        let mut click = Click::Nothing;
        if hovered {
            let (split, kill) = quick_actions(ui, index, look);
            if split {
                click = Click::Split;
            }
            if kill {
                click = Click::Close;
            }
        } else {
            let (prog_status, _, _) = tab.terminal.program_status_snapshot();
            let badge_color = match prog_status.map(|r| r.state) {
                Some(crate::terminal::image::ProgramState::Blocked) => Some(self.theme.modified),
                Some(crate::terminal::image::ProgramState::Error) => Some(self.theme.removed),
                Some(crate::terminal::image::ProgramState::Working) => Some(self.theme.accent),
                Some(crate::terminal::image::ProgramState::Done) => Some(self.theme.added),
                _ if !active && !place.sibling_visible && tab.terminal.has_unread_output() => {
                    Some(self.theme.accent)
                }
                _ => None,
            };
            if let Some(color) = badge_color {
                ui.painter().circle_filled(
                    Pos2::new(bg_rect.right() - 9.0, full_row.center().y),
                    3.0,
                    color,
                );
            }
        }

        menu::attach(ui, &response, menu::key::terminal_tab(index), || {
            menu::Target::TerminalTab { index, count }
        });

        let tab_ref = &self.terminals[index];
        let response = response.on_hover_ui(|ui| {
            ui.label(terminal_row_tooltip(tab_ref));
        });
        if click == Click::Nothing {
            if response.middle_clicked() {
                click = Click::Close;
            } else if response.double_clicked() {
                click = Click::Rename;
            } else if response.clicked() {
                click = Click::Select;
            }
        }
        click
    }

    /// A row's fill, its split group connector, the `>_` badge and the title (with the
    /// folder when it is not the open one).
    fn paint_row(&self, ui: &Ui, index: usize, place: Place, look: Look) {
        let tab = &self.terminals[index];
        let Look {
            full_row,
            bg_rect,
            active,
            hovered,
        } = look;
        if active {
            ui.painter().rect_filled(
                bg_rect,
                CornerRadius::same(design::RADIUS),
                mix(self.theme.panel, self.theme.text, 0.13),
            );
        } else if hovered {
            ui.painter().rect_filled(
                bg_rect,
                CornerRadius::same(design::RADIUS),
                design::hover_fill(ui),
            );
        } else if place.sibling_visible {
            ui.painter().rect_filled(
                bg_rect,
                CornerRadius::same(design::RADIUS),
                mix(self.theme.panel, self.theme.text, 0.06),
            );
        }

        let mut x = bg_rect.left() + 7.0;
        // Split-group tree connector (`┌`, `├`, `└`).
        if place.prev_same || place.next_same {
            let cx = x + 3.0;
            let cy = full_row.center().y;
            let stroke = Stroke::new(1.0, self.theme.weak_text);
            let top_y = if place.prev_same { full_row.top() } else { cy };
            let bot_y = if place.next_same {
                full_row.bottom()
            } else {
                cy
            };
            ui.painter().vline(cx, top_y..=bot_y, stroke);
            ui.painter().hline(cx..=(cx + 4.5), cy, stroke);
            x += 10.0;
        }

        // Procedural `>_` terminal badge icon.
        let icon_rect = Rect::from_center_size(
            Pos2::new(x + 6.5, full_row.center().y),
            Vec2::new(13.0, 11.0),
        );
        let icon_col = if tab.terminal.has_running_process() {
            self.theme.accent
        } else if active || hovered {
            self.theme.text
        } else {
            self.theme.weak_text
        };
        design::glyphs::terminal_badge(ui.painter(), icon_rect, icon_col);
        x = icon_rect.right() + 6.0;

        // Reserve right space for hover quick-actions or unread activity dot.
        let actions_w = if hovered {
            ACTIONS_SHOWN
        } else {
            ACTIONS_HIDDEN
        };
        let avail_text = (bg_rect.right() - actions_w - x).max(16.0);
        let text_col = if active || hovered {
            self.theme.text
        } else {
            mix(self.theme.text, self.theme.weak_text, 0.25)
        };
        let cwd_sub = (tab.terminal.cwd() != self.root)
            .then(|| {
                tab.terminal
                    .cwd()
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .flatten();
        let job = match cwd_sub.as_deref() {
            Some(dir) => {
                design::row_text(ui, &[(&tab.title, text_col), (dir, self.theme.weak_text)])
            }
            None => design::row_text(ui, &[(&tab.title, text_col)]),
        };
        let galley = design::one_line(ui, job, avail_text);
        design::paint_left(ui, full_row, x, galley);
    }
}
