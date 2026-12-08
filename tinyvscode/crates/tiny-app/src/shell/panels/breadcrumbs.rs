//! Clickable `folder ▸ file ▸ symbol` editor breadcrumbs and virtualized `Problems` list.

use std::path::Path;

use eframe::egui::{self, Pos2, RichText, ScrollArea, Sense, Ui, Vec2};

use super::note;
use crate::app::{Action, App, Tab};
use crate::look::design;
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

    pub(super) fn editor_breadcrumb(&mut self, ui: &mut Ui, tab_index: usize) {
        let (full_path, active_symbol) = match self.tabs.get(tab_index) {
            Some(Tab::Editor(ed)) => (ed.path.clone(), active_breadcrumb_symbol(ed)),
            Some(Tab::Viewer(viewer)) => (viewer.path.clone(), None),
            _ => return,
        };
        let rel = full_path.strip_prefix(&self.root).unwrap_or(&full_path);
        let folder = rel
            .parent()
            .map(|p| p.display().to_string())
            .filter(|s| !s.is_empty());
        let file_name = rel
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.set_height(design::ROW);
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(dir) = folder {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(dir)
                                .size(design::SMALL)
                                .color(self.theme.weak_text),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Reveal in Files view")
                    .clicked()
                {
                    self.actions.push(Action::RevealInTree(full_path.clone()));
                }
                ui.label(
                    RichText::new("▸")
                        .size(design::SMALL)
                        .color(self.theme.weak_text),
                );
            }
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(file_name)
                            .size(design::SMALL)
                            .color(self.theme.text),
                    )
                    .frame(false),
                )
                .on_hover_text("Quick Open file (Cmd/Ctrl+P)")
                .clicked()
            {
                self.actions.push(Action::Open(OverlayKind::Files));
            }
            if let Some(sym) = active_symbol {
                ui.label(
                    RichText::new("▸")
                        .size(design::SMALL)
                        .color(self.theme.weak_text),
                );
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(sym)
                                .size(design::SMALL)
                                .color(self.theme.accent),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Go to Symbol in Editor (Cmd/Ctrl+Shift+O)")
                    .clicked()
                {
                    if self.ui_state.split_tab == Some(tab_index) {
                        self.ui_state.focused_pane = 1;
                    } else {
                        self.ui_state.focused_pane = 0;
                        self.active_tab = tab_index;
                    }
                    self.actions.push(Action::Open(OverlayKind::FileSymbols));
                }
            }
        });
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

fn active_breadcrumb_symbol(editor: &crate::editor::files::Editor) -> Option<String> {
    let caret = editor.cursor?;
    let caret_line = u32::try_from(
        editor
            .text
            .chars()
            .take(caret)
            .filter(|&c| c == '\n')
            .count()
            + 1,
    )
    .unwrap_or(1);
    if let Some(best) = editor
        .view
        .lsp
        .document_symbols()
        .iter()
        .filter(|s| s.line <= caret_line)
        .max_by_key(|s| s.line)
    {
        return Some(best.name.clone());
    }
    let ext = editor
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_md = matches!(ext.as_str(), "md" | "markdown" | "mdx");
    let start_line = usize::try_from(caret_line).unwrap_or(1);
    let mut last_sym = None;
    for line in editor.text.lines().take(start_line) {
        if let Some((_, name)) = crate::app::symbols::extract_line_symbol(line.trim(), is_md) {
            last_sym = Some(name);
        }
    }
    last_sym
}
