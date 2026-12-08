//! Clickable `folder › file › symbol` editor breadcrumbs and virtualized `Problems` list.

use std::path::Path;

use eframe::egui::{self, Pos2, ScrollArea, Sense, Ui, Vec2};

use super::{facts, note};
use crate::app::{Action, App, Tab};
use crate::look::design;
use crate::look::icons;
use crate::shell::overlay::OverlayKind;

impl App {
    pub(super) fn breadcrumb(&self, ui: &mut Ui, path: &Path) -> egui::Rect {
        let size = Vec2::new(ui.available_width(), design::ROW + design::UNIT);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let folder = path
            .parent()
            .map(|parent| parent.display().to_string())
            .filter(|folder| !folder.is_empty())
            .map(|folder| format!("{folder}{}", std::path::MAIN_SEPARATOR))
            .unwrap_or_default();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut job = design::row_text(ui, &[(&folder, self.theme.weak_text)]);
        job.append(
            &name,
            0.0,
            egui::TextFormat::simple(egui::TextStyle::Body.resolve(ui.style()), self.theme.text),
        );
        let galley = design::one_line(ui, job, rect.width() - 3.0 * design::ICON_BUTTON);
        design::paint_left(ui, rect, rect.left(), galley);
        rect
    }

    /// The path of the file on show as one crumb per folder, a chevron between them and the
    /// file name last and brighter, then the symbol the caret is in: as VS Code's breadcrumbs.
    /// A folder reveals itself in the Files view, the file opens Quick Open, the symbol Go to
    /// Symbol.
    pub(super) fn editor_breadcrumb(&mut self, ui: &mut Ui, tab_index: usize) {
        let (full_path, symbol) = match self.tabs.get(tab_index) {
            Some(Tab::Editor(ed)) => (ed.path.clone(), facts::caret(ui.ctx(), ed).symbol),
            Some(Tab::Viewer(viewer)) => (viewer.path.clone(), None),
            _ => return,
        };
        let rel = full_path.strip_prefix(&self.root).unwrap_or(&full_path);
        let crumbs = facts::crumbs(ui.ctx(), rel);
        let (text, weak) = (self.theme.text, self.theme.weak_text);
        let mut clicked = None;
        ui.horizontal(|ui| {
            ui.set_height(design::ROW);
            ui.spacing_mut().item_spacing.x = 0.0;
            // The first name starts where the tab titles start.
            ui.add_space(2.5 * design::UNIT - CRUMB_PAD);
            let last = crumbs.len().saturating_sub(1);
            for (at, name) in crumbs.iter().enumerate() {
                if at > 0 {
                    chevron(ui, weak);
                }
                let (color, tip) = if at == last {
                    (text, "Quick Open file (Cmd/Ctrl+P)")
                } else {
                    (weak, "Reveal in Files view")
                };
                if crumb(ui, name, color, tip).clicked() {
                    clicked = Some(Crumb::Path(at));
                }
            }
            if let Some(symbol) = &symbol {
                chevron(ui, weak);
                let tip = "Go to Symbol in Editor (Cmd/Ctrl+Shift+O)";
                if crumb(ui, symbol, text, tip).clicked() {
                    clicked = Some(Crumb::Symbol);
                }
            }
        });
        match clicked {
            Some(Crumb::Path(at)) if at + 1 == crumbs.len() => {
                self.actions.push(Action::Open(OverlayKind::Files));
            }
            Some(Crumb::Path(at)) => {
                // The folder is the path up to and including segment `at`.
                let base = full_path.ancestors().nth(crumbs.len() - 1 - at);
                if let Some(folder) = base {
                    self.actions
                        .push(Action::RevealInTree(folder.to_path_buf()));
                }
            }
            Some(Crumb::Symbol) => {
                if self.ui_state.split_tab == Some(tab_index) {
                    self.ui_state.focused_pane = 1;
                } else {
                    self.ui_state.focused_pane = 0;
                    self.active_tab = tab_index;
                }
                self.actions.push(Action::Open(OverlayKind::FileSymbols));
            }
            None => {}
        }
    }

    pub(super) fn problems_panel_view(&mut self, ui: &mut Ui) {
        self.terminal_focused = false;
        let flat: Vec<(&Path, &tiny_lsp::Diagnostic)> = self
            .diagnostics
            .iter()
            .flat_map(|(p, list)| list.iter().map(move |item| (p.as_path(), item)))
            .collect();
        if flat.is_empty() {
            ui.add_space(4.0 * design::UNIT);
            ui.vertical_centered(|ui| {
                note(
                    ui,
                    if self.has_running_lsp() {
                        "No problems have been detected in the workspace."
                    } else {
                        "No language server is running. Configure one under [lsp] in settings."
                    },
                );
            });
            return;
        }
        self.ui_state.problems_cursor = self.ui_state.problems_cursor.min(flat.len() - 1);
        let mut open_at = None;
        if ui.ui_contains_pointer()
            && let Some(step) = crate::shell::list_nav::consume_vertical_nav(
                ui.ctx(),
                flat.len(),
                &mut self.ui_state.problems_cursor,
            )
            && step.activated
        {
            let (p, d) = flat[self.ui_state.problems_cursor];
            open_at = Some((p.to_path_buf(), d.line));
        }
        let cur = self.ui_state.problems_cursor;
        let mut clicked_idx = None;
        ui.add_space(design::UNIT);
        ScrollArea::vertical()
            .id_salt("bottom-problems")
            .auto_shrink(false)
            .show_rows(ui, design::ROW, flat.len(), |ui, range| {
                design::tight(ui, |ui| {
                    for idx in range {
                        let (path, item) = flat[idx];
                        let rel = path.strip_prefix(&self.root).unwrap_or(path);
                        let (rect, resp) = design::list_row(ui, idx == cur);
                        let dot_col = match item.severity {
                            tiny_lsp::Severity::Error => ui.visuals().error_fg_color,
                            tiny_lsp::Severity::Warning => ui.visuals().warn_fg_color,
                            tiny_lsp::Severity::Information | tiny_lsp::Severity::Hint => {
                                self.theme.accent
                            }
                        };
                        ui.painter().circle_filled(
                            Pos2::new(rect.left() + 3.0 * design::UNIT, rect.center().y),
                            3.2,
                            dot_col,
                        );
                        let loc = format!("{}:{}:{}", rel.display(), item.line, item.column);
                        let clean_msg = item.message.replace('\n', " ");
                        let job = design::row_text(
                            ui,
                            &[(&clean_msg, self.theme.text), (&loc, self.theme.weak_text)],
                        );
                        let x = rect.left() + 5.5 * design::UNIT;
                        design::paint_left(
                            ui,
                            rect,
                            x,
                            design::one_line(ui, job, (rect.right() - x - 8.0).max(20.0)),
                        );
                        if resp.on_hover_text(&clean_msg).clicked() {
                            clicked_idx = Some(idx);
                            open_at = Some((path.to_path_buf(), item.line));
                        }
                    }
                });
            });
        if let Some(idx) = clicked_idx {
            self.ui_state.problems_cursor = idx;
        }
        if let Some((path, line)) = open_at {
            self.actions.push(Action::OpenFileAt(path, line));
        }
    }
}

/// The padding at each side of a crumb's name, inside its hover fill.
const CRUMB_PAD: f32 = design::UNIT;

/// Which crumb was clicked: a segment of the path (a folder, or the file last), or the symbol.
enum Crumb {
    Path(usize),
    Symbol,
}

/// One crumb: its name, filled under the pointer.
fn crumb(ui: &mut Ui, name: &str, color: egui::Color32, tip: &str) -> egui::Response {
    let galley = design::label_galley(ui, name, design::TEXT, color, f32::INFINITY);
    let size = Vec2::new(galley.size().x + 2.0 * CRUMB_PAD, design::ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        let fill = egui::Rect::from_center_size(
            rect.center(),
            Vec2::new(rect.width(), design::ICON_BUTTON),
        );
        ui.painter().rect_filled(
            fill,
            egui::CornerRadius::same(design::RADIUS),
            design::hover_fill(ui),
        );
    }
    design::paint_left(ui, rect, rect.left() + CRUMB_PAD, galley);
    response.on_hover_text(tip)
}

/// The chevron between two crumbs.
fn chevron(ui: &mut Ui, color: egui::Color32) {
    let galley = design::label_galley(ui, icons::COLLAPSED, design::SMALL, color, f32::INFINITY);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x, design::ROW), Sense::hover());
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
}
