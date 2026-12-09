//! Drawing the tree: the rows in view, their guides, icons and marks, and the clicks on them.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, Color32, FontId, Rect, Response, Sense, Ui};

use super::dnd::{self, TreeDragFrame};
use super::state::{double_click_id, focused_id, followed_id, scroll_to_id, selected_id};
use super::{Node, TreeAsk, selected};
use crate::editor::highlight::CodeColors;
use tiny_ui::design::{self, points};
use tiny_ui::icons;

/// How far the icon of an ignored row moves toward the panel behind it.
const IGNORED_FADE: f32 = 0.5;

/// What every row of one frame is drawn with.
struct Look {
    text: Color32,
    weak: Color32,
    /// Behind the rows: what an ignored row's icon fades toward.
    panel: Color32,
    guide: Color32,
    colors: CodeColors,
    /// The selected row.
    revealed: Option<PathBuf>,
    /// The file in the tab on show.
    open: Option<PathBuf>,
    /// The row a scripted run double-clicks this frame.
    scripted: Option<PathBuf>,
}

/// A row that was clicked: its path, whether it is a folder, and whether it was a double-click.
type Clicked = Option<(PathBuf, bool, bool)>;

impl Node {
    /// Draws the tree under this node. Only the rows in view are laid out, so a folder with
    /// tens of thousands of entries costs the same to show as a small one. A click selects a
    /// row and opens its file or folds its folder; a double-click asks to rename it. Returns
    /// what the user asked of the app, if anything.
    pub fn show(&mut self, ui: &mut Ui) -> Option<TreeAsk> {
        self.ensure_loaded();
        self.collapse_if_asked(ui);
        let key_ask = self.handle_keys(ui);
        let mut rows = Vec::new();
        self.visible(0, &mut rows);
        let look = Look {
            text: ui.visuals().text_color(),
            weak: ui.visuals().weak_text_color(),
            panel: ui.visuals().panel_fill,
            guide: design::line_color(ui),
            colors: CodeColors::current(ui),
            revealed: selected(ui.ctx()),
            open: ui.data(|data| data.get_temp(followed_id())).flatten(),
            scripted: ui
                .data_mut(|data| data.remove_temp::<Option<PathBuf>>(double_click_id()))
                .flatten(),
        };
        let scroll_id = ui.scope_id().with("files-tree-scroll");
        let reveal = if ui.data_mut(|data| data.remove_temp::<bool>(scroll_to_id())) == Some(true) {
            rows.iter()
                .position(|(_, node)| Some(&node.path) == look.revealed.as_ref())
        } else {
            None
        };
        let root_path = self.path.clone();
        let mut clicked: Clicked = None;
        let mut drag_frame = TreeDragFrame::begin(ui.ctx());
        let mut drawn_rows: Vec<(PathBuf, Rect)> = Vec::new();
        design::tight(ui, |ui| {
            let output = tiny_ui::list::virtual_list(
                ui,
                scroll_id,
                design::ROW,
                rows.len(),
                reveal,
                None,
                |ui, range| {
                    crate::shell::dnd::edge_auto_scroll(ui);
                    for (depth, node) in &rows[range] {
                        let (rect, click) =
                            draw_row(ui, &root_path, &look, *depth, node, &mut drag_frame);
                        drawn_rows.push((node.path.clone(), rect));
                        if let Some(c) = click {
                            clicked = Some(c);
                        }
                    }
                },
            );
            note_focus(ui, output.inner_rect);
            let blank = blank_rect(rows.len(), &output);
            blank_menu(ui, blank);
            dnd::inspect_blank(ui, &root_path, blank, &mut drag_frame);
            dnd::paint_highlights(ui, &root_path, output.inner_rect, &drawn_rows, &drag_frame);
        });
        if let Some(dir) = drag_frame.expand_now {
            self.expand_dir_async(ui.ctx(), &dir);
        }
        drag_frame
            .dropped_ask
            .or(key_ask)
            .or_else(|| self.apply_clicked(ui, clicked))
    }

    /// Draws the tree inline inside an outer multi-root `ScrollArea` without a nested scroll box.
    pub fn show_inline(&mut self, ui: &mut Ui) -> Option<TreeAsk> {
        self.ensure_loaded();
        let key_ask = self.handle_keys(ui);
        let mut rows = Vec::new();
        self.visible(0, &mut rows);
        let look = Look {
            text: ui.visuals().text_color(),
            weak: ui.visuals().weak_text_color(),
            panel: ui.visuals().panel_fill,
            guide: design::line_color(ui),
            colors: CodeColors::current(ui),
            revealed: selected(ui.ctx()),
            open: ui.data(|data| data.get_temp(followed_id())).flatten(),
            scripted: ui
                .data_mut(|data| data.remove_temp::<Option<PathBuf>>(double_click_id()))
                .flatten(),
        };
        let root_path = self.path.clone();
        let mut clicked: Clicked = None;
        let mut drag_frame = TreeDragFrame::begin(ui.ctx());
        let mut drawn_rows: Vec<(PathBuf, Rect)> = Vec::new();
        let mut inline_rect = Rect::NOTHING;
        design::tight(ui, |ui| {
            let start = ui.cursor().min;
            let clip = ui.clip_rect();
            let row_h = design::ROW.max(1.0);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped non-negative scroll distances divided by positive row height fit in usize"
            )]
            let (first_vis, end_vis) = {
                let rel_top = (clip.min.y - start.y).max(0.0);
                let rel_bot = (clip.max.y - start.y).max(0.0);
                let first = ((rel_top / row_h) as usize)
                    .saturating_sub(4)
                    .min(rows.len());
                let end = (((rel_bot / row_h).ceil() as usize) + 4).clamp(first, rows.len());
                (first, end)
            };
            if first_vis > 0 {
                ui.allocate_space(egui::vec2(1.0, points(first_vis) * design::ROW));
            }
            for (depth, node) in &rows[first_vis..end_vis] {
                let (rect, click) = draw_row(ui, &root_path, &look, *depth, node, &mut drag_frame);
                drawn_rows.push((node.path.clone(), rect));
                if let Some(c) = click {
                    clicked = Some(c);
                }
            }
            if end_vis < rows.len() {
                ui.allocate_space(egui::vec2(1.0, points(rows.len() - end_vis) * design::ROW));
            }
            inline_rect = Rect::from_min_max(start, ui.min_rect().max);
        });
        dnd::paint_highlights(ui, &root_path, inline_rect, &drawn_rows, &drag_frame);
        if let Some(dir) = drag_frame.expand_now {
            self.expand_dir_async(ui.ctx(), &dir);
        }
        drag_frame
            .dropped_ask
            .or(key_ask)
            .or_else(|| self.apply_clicked(ui, clicked))
    }

    fn apply_clicked(&mut self, ui: &mut Ui, clicked: Clicked) -> Option<TreeAsk> {
        let (path, is_dir, double) = clicked?;
        ui.data_mut(|data| data.insert_temp(selected_id(), Some(path.clone())));
        match (is_dir, double) {
            (_, true) => Some(TreeAsk::Rename(path)),
            (true, false) => {
                self.toggle_async(ui.ctx(), &path);
                None
            }
            (false, false) => Some(TreeAsk::Open(path)),
        }
    }

    /// "Collapse folders" in the view's title bar asks through egui's memory.
    fn collapse_if_asked(&mut self, ui: &Ui) {
        let collapse_id = egui::Id::unique(crate::shell::panels::COLLAPSE_TREE);
        if ui.data_mut(|data| data.remove_temp::<bool>(collapse_id)) == Some(true) {
            self.collapse_all();
        }
    }
}

/// Marks focus across an outer multi-root `ScrollArea` viewport.
pub fn note_tree_viewport_focus(ui: &Ui, inner: Rect) {
    note_focus(ui, inner);
}

/// Draws one row and returns `(rect, click)`.
fn draw_row(
    ui: &mut Ui,
    root_path: &Path,
    look: &Look,
    depth: usize,
    node: &Node,
    drag_frame: &mut TreeDragFrame,
) -> (Rect, Clicked) {
    let marked = look.revealed.as_ref() == Some(&node.path);
    let (rect, response) = design::list_row_draggable(ui, marked);
    if crate::shell::smoke::is_active() {
        crate::shell::smoke::publish_button(ui.ctx(), &format!("tree:{}", node.name), rect);
    }
    attach_menu(ui, &response, node);
    dnd::inspect_row(ui, root_path, node, rect, &response, drag_frame);
    let chevron_start = rect.left() + 3.5 * design::UNIT;
    let label_offset = 1.5 * design::ICON + 2.0 * design::UNIT;
    let label_space = (rect.width() * 0.45).min(design::TAB_MAX / 2.0);
    let max_indent =
        (rect.right() - chevron_start - label_offset - label_space - f32::from(design::PAD))
            .max(0.0);
    let indent = (points(depth) * design::INDENT).min(max_indent);
    // Keep room for the row's name even after the indentation reaches the sidebar limit.
    for level in 0..depth {
        let offset = points(level) * design::INDENT;
        if offset >= indent {
            break;
        }
        let x = chevron_start + offset;
        ui.painter()
            .vline(x, rect.y_range(), egui::Stroke::new(1.0, look.guide));
    }
    let chevron_x = chevron_start + indent;
    if node.is_dir {
        let chevron = if node.expanded {
            icons::EXPANDED
        } else {
            icons::COLLAPSED
        };
        ui.painter().text(
            egui::pos2(chevron_x, rect.center().y),
            Align2::CENTER_CENTER,
            chevron,
            FontId::proportional(design::SMALL),
            look.weak,
        );
    }
    // Half the chevron, a gap and half the icon: the chevron no longer touches the folder.
    let icon_x = chevron_x + design::ICON + 0.5 * design::UNIT;
    paint_icon(ui, look, node, egui::pos2(icon_x, rect.center().y));
    // The file in the tab on show keeps a quiet fill while another row is selected.
    if look.open.as_ref() == Some(&node.path) && !marked && !response.hovered() {
        ui.painter().rect_filled(rect, 0.0, design::hover_fill(ui));
    }
    let left = chevron_x + label_offset;
    // An ignored file or folder recedes: its name in the weak color, its icon faded.
    let name_color = if node.ignored { look.weak } else { look.text };
    let galley = design::label_galley(
        ui,
        &node.name,
        design::TEXT,
        name_color,
        rect.right() - left - f32::from(design::PAD),
    );
    let elided = galley.elided;
    design::paint_left(ui, rect, left, galley);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, marked, &node.name));
    let response = if elided {
        response.on_hover_text(node.path.display().to_string())
    } else {
        response
    };
    // The second click of a double-click is a click too: it renames, and does not open or
    // fold again.
    let double = response.double_clicked() || look.scripted.as_ref() == Some(&node.path);
    let click = (double || response.clicked()).then(|| (node.path.clone(), node.is_dir, double));
    (rect, click)
}

/// The row's context menu: a file's or a folder's.
fn attach_menu(ui: &Ui, response: &Response, node: &Node) {
    let is_dir = node.is_dir;
    crate::shell::menu::attach_row(
        ui,
        response,
        crate::shell::menu::key::tree(&node.path),
        || {
            let path = node.path.clone();
            if is_dir {
                crate::shell::menu::Target::Folder { path }
            } else {
                crate::shell::menu::Target::File { path }
            }
        },
    );
}

/// The kind of file in the color of its language, or a folder; at icon size, in a column of
/// its own after the folders' chevrons.
fn paint_icon(ui: &Ui, look: &Look, node: &Node, at: egui::Pos2) {
    let (glyph, color) = if node.is_dir {
        let glyph = if node.expanded {
            icons::FOLDER_OPEN
        } else {
            icons::FOLDER
        };
        (glyph, look.weak)
    } else {
        let (glyph, tint) = tiny_ui::file_icons::file_icon(&node.path);
        (
            glyph,
            tint.ansi()
                .map_or(look.weak, |ansi| look.colors.ansi[ansi - 1]),
        )
    };
    let color = if node.ignored {
        tiny_ui::theme::mix(color, look.panel, IGNORED_FADE)
    } else {
        color
    };
    ui.painter().text(
        at,
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(design::ICON),
        color,
    );
}

/// The tree has the keyboard (F2) from a press inside it until a press elsewhere.
fn note_focus(ui: &Ui, inner: Rect) {
    if let Some(pos) = ui.input(|input| {
        input
            .pointer
            .any_pressed()
            .then(|| input.pointer.interact_pos())
            .flatten()
    }) {
        let inside = inner.contains(pos);
        ui.data_mut(|data| data.insert_temp(focused_id(), inside));
    }
}

/// Below the last row: empty area inside the scroll viewport.
fn blank_rect(rows: usize, output: &egui::scroll_area::ScrollAreaOutput<()>) -> Rect {
    let used = points(rows) * design::ROW - output.state.clamped_offset().y;
    let mut blank = output.inner_rect;
    blank.min.y += used.max(0.0);
    blank
}

fn blank_menu(ui: &mut Ui, blank: Rect) {
    if blank.height() > 0.0 {
        let response = ui.interact(blank, ui.scope_id().with("tree-blank"), Sense::click());
        crate::shell::menu::attach(ui, &response, crate::shell::menu::key::tree_blank(), || {
            crate::shell::menu::Target::TreeBlank
        });
    }
}
