//! Clickable `folder › file › symbol` editor breadcrumbs and virtualized `Problems` list.

use std::path::Path;

use eframe::egui::{self, Id, Pos2, ScrollArea, Sense, Ui, Vec2};

use super::{facts, note};
use crate::app::{Action, App, Tab};
use crate::shell::commands::Keymap;
use crate::shell::overlay::OverlayKind;
use tiny_ui::design;
use tiny_ui::icons;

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
            ui.add_space(2.5 * design::UNIT - CRUMB_PAD);
            let widths = BreadcrumbWidths::new(ui, &crumbs, symbol.as_deref(), weak);
            if widths.first_visible > 0 {
                let more = crumb(ui, "…", weak, "Show parent folders", widths.more);
                egui::Popup::menu(&more).show(|ui| {
                    ScrollArea::vertical()
                        .max_height(ui.ctx().content_rect().height() * 0.6)
                        .show(ui, |ui| {
                            for (at, name) in crumbs.iter().take(widths.first_visible).enumerate() {
                                if ui
                                    .add(egui::Button::new(name.as_ref()).truncate())
                                    .clicked()
                                {
                                    clicked = Some(Crumb::Path(at));
                                    ui.close();
                                }
                            }
                        });
                });
                chevron(ui, weak);
            }
            let last = crumbs.len().saturating_sub(1);
            let open_tip = Keymap::hint(ui.ctx(), "Quick Open file", "Go to File…");
            for (at, name) in crumbs.iter().enumerate().skip(widths.first_visible) {
                if at > widths.first_visible {
                    chevron(ui, weak);
                }
                let (color, tip, width) = if at == last {
                    (text, open_tip.as_str(), widths.file)
                } else {
                    (weak, "Reveal in Files view", f32::INFINITY)
                };
                if crumb(ui, name, color, tip, width).clicked() {
                    clicked = Some(Crumb::Path(at));
                }
            }
            if let Some(symbol) = &symbol {
                chevron(ui, weak);
                let tip = Keymap::hint(
                    ui.ctx(),
                    "Go to Symbol in Editor",
                    "Go to Symbol in Editor…",
                );
                if crumb(ui, symbol, text, &tip, widths.symbol).clicked() {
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
        if ui.button("Edit problem excerpts").clicked() {
            let rows = self
                .diagnostics
                .iter()
                .flat_map(|(p, items)| {
                    items
                        .iter()
                        .map(|d| crate::app::excerpts::Row::new(p.clone(), d.line))
                })
                .collect();
            self.edit_excerpts(rows);
        }
        let focused = self.problems_keyboard_focus(ui);
        let flat: Vec<(&Path, &tiny_core::lsp::Diagnostic)> = self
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
        let step = focused
            .then(|| {
                crate::shell::list_nav::consume_list_keys(
                    ui.ctx(),
                    flat.len(),
                    &mut self.ui_state.problems_cursor,
                )
            })
            .flatten();
        let mut open_at = step.filter(|step| step.activated).map(|_| {
            let (path, diagnostic) = flat[self.ui_state.problems_cursor];
            (path.to_path_buf(), diagnostic.line)
        });
        let reveal = step.is_some_and(|step| step.moved);
        let cur = self.ui_state.problems_cursor;
        let mut clicked_idx = None;
        ui.add_space(design::UNIT);
        tiny_ui::list::virtual_list(
            ui,
            Id::unique("bottom-problems"),
            design::ROW,
            flat.len(),
            reveal.then_some(cur),
            None,
            |ui, range| {
                design::tight(ui, |ui| {
                    for idx in range {
                        let (path, item) = flat[idx];
                        let rel = path.strip_prefix(&self.root).unwrap_or(path);
                        if problem_row(ui, &self.theme, rel, item, idx == cur, focused) {
                            clicked_idx = Some(idx);
                            open_at = Some((path.to_path_buf(), item.line));
                        }
                    }
                });
            },
        );
        if let Some(idx) = clicked_idx {
            self.ui_state.problems_cursor = idx;
        }
        if let Some((path, line)) = open_at {
            self.actions.push(Action::OpenFileAt(path, line));
        }
    }

    fn problems_keyboard_focus(&mut self, ui: &mut Ui) -> bool {
        let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        let id = ui.make_persistent_id("problems-list-focus");
        let response = ui.interact(rect, id, Sense::focusable_noninteractive());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::List, true, "Problems list"));
        let pressed = ui.input(|input| input.pointer.any_pressed());
        if std::mem::take(&mut self.ui_state.focus_problems)
            || (pressed && ui.rect_contains_pointer(rect))
        {
            response.request_focus();
        } else if pressed {
            response.surrender_focus();
        }
        if response.has_focus() {
            ui.memory_mut(|mem| {
                mem.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            });
        }
        response.has_focus() && !self.has_active_overlay() && !self.question_open()
    }
}

fn problem_row(
    ui: &mut Ui,
    theme: &tiny_ui::theme::Theme,
    rel: &Path,
    item: &tiny_core::lsp::Diagnostic,
    selected: bool,
    focused: bool,
) -> bool {
    let (rect, resp) = design::list_row(ui, selected);
    let dot_col = match item.severity {
        tiny_core::lsp::Severity::Error => ui.visuals().error_fg_color,
        tiny_core::lsp::Severity::Warning => ui.visuals().warn_fg_color,
        tiny_core::lsp::Severity::Information | tiny_core::lsp::Severity::Hint => theme.accent,
    };
    ui.painter().circle_filled(
        Pos2::new(rect.left() + 3.0 * design::UNIT, rect.center().y),
        3.2,
        dot_col,
    );
    let loc = format!("{}:{}:{}", rel.display(), item.line, item.column);
    let clean_msg = item.message.replace('\n', " ");
    let job = design::row_text(ui, &[(&clean_msg, theme.text), (&loc, theme.weak_text)]);
    let x = rect.left() + 5.5 * design::UNIT;
    design::paint_left(
        ui,
        rect,
        x,
        design::one_line(ui, job, (rect.right() - x - 8.0).max(20.0)),
    );
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::ListItem,
            true,
            selected,
            format!("{clean_msg}, {loc}"),
        )
    });
    if selected && focused {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            design::RADIUS,
            design::focus_stroke(ui),
            egui::StrokeKind::Inside,
        );
    } else {
        design::focus_ring(ui, &resp);
    }
    resp.on_hover_text(&clean_msg).clicked()
}

/// The padding at each side of a crumb's name, inside its hover fill.
const CRUMB_PAD: f32 = design::UNIT;

/// Which crumb was clicked: a segment of the path (a folder, or the file last), or the symbol.
enum Crumb {
    Path(usize),
    Symbol,
}

/// Keeps the file and symbol visible, fitting the nearest parent folders into the rest of the row.
struct BreadcrumbWidths {
    file: f32,
    symbol: f32,
    more: f32,
    first_visible: usize,
}

impl BreadcrumbWidths {
    fn new(
        ui: &Ui,
        crumbs: &[std::sync::Arc<str>],
        symbol: Option<&str>,
        color: egui::Color32,
    ) -> Self {
        let name_width = |name: &str| {
            design::label_galley(ui, name, design::TEXT, color, f32::INFINITY)
                .size()
                .x
                + 2.0 * CRUMB_PAD
        };
        let gap = design::label_galley(ui, icons::COLLAPSED, design::SMALL, color, f32::INFINITY)
            .size()
            .x;
        let parent_count = crumbs.len().saturating_sub(1);
        let file_natural = crumbs.last().map_or(0.0, |name| name_width(name));
        let symbol_natural = symbol.map_or(0.0, name_width);
        let available = ui.available_width() - symbol.map_or(0.0, |_| gap);
        let all_parents: f32 = crumbs
            .iter()
            .take(parent_count)
            .map(|name| name_width(name) + gap)
            .sum();
        let overflow = parent_count > 0 && all_parents + file_natural + symbol_natural > available;
        let more = if overflow { name_width("…") } else { 0.0 };
        let tail = (available - if overflow { more + gap } else { 0.0 }).max(2.0 * CRUMB_PAD);
        let file = file_natural.min(tail - symbol_natural.min(tail * 0.45));
        let symbol = symbol_natural.min(tail - file);
        let mut first_visible = parent_count;
        let mut remaining = tail - file - symbol;
        for name in crumbs.iter().take(parent_count).rev() {
            remaining -= name_width(name) + gap;
            if remaining < 0.0 {
                break;
            }
            first_visible -= 1;
        }
        if !overflow {
            first_visible = 0;
        }
        Self {
            file,
            symbol,
            more,
            first_visible,
        }
    }
}

/// One crumb: its name, filled under the pointer.
fn crumb(ui: &mut Ui, name: &str, color: egui::Color32, tip: &str, width: f32) -> egui::Response {
    let galley = design::label_galley(ui, name, design::TEXT, color, width - 2.0 * CRUMB_PAD);
    let elided = galley.elided;
    let size = Vec2::new((galley.size().x + 2.0 * CRUMB_PAD).min(width), design::ROW);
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
    design::focus_ring(ui, &response);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            true,
            if name == "…" { tip } else { name },
        )
    });
    design::paint_left(ui, rect, rect.left() + CRUMB_PAD, galley);
    if elided {
        response.on_hover_text(format!("{name}\n{tip}"))
    } else {
        response.on_hover_text(tip)
    }
}

/// The chevron between two crumbs.
fn chevron(ui: &mut Ui, color: egui::Color32) {
    let galley = design::label_galley(ui, icons::COLLAPSED, design::SMALL, color, f32::INFINITY);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x, design::ROW), Sense::hover());
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
}
