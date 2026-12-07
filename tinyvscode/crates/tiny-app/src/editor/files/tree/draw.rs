//! Drawing the tree: the rows in view, their guides, icons and marks, and the clicks on them.

use std::path::PathBuf;

use eframe::egui::{self, Align2, Color32, FontId, Rect, Response, ScrollArea, Sense, Ui};

use super::state::{double_click_id, focused_id, followed_id, scroll_to_id, selected_id};
use super::{Node, TreeAsk, selected};
use crate::editor::highlight::CodeColors;
use crate::look::design;
use crate::look::icons;

/// A count of rows or levels as a length in points.
#[expect(
    clippy::cast_precision_loss,
    reason = "a count past 2^24 rounds to a nearby point; no row is drawn that far out"
)]
fn points(count: usize) -> f32 {
    count as f32
}

/// What every row of one frame is drawn with.
struct Look {
    text: Color32,
    weak: Color32,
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
        self.collapse_if_asked(ui);
        let mut rows = Vec::new();
        self.visible(0, &mut rows);
        let look = Look {
            text: ui.visuals().text_color(),
            weak: ui.visuals().weak_text_color(),
            guide: design::line_color(ui),
            colors: CodeColors::current(ui),
            revealed: selected(ui.ctx()),
            open: ui.data(|data| data.get_temp(followed_id())).flatten(),
            scripted: ui
                .data_mut(|data| data.remove_temp::<Option<PathBuf>>(double_click_id()))
                .flatten(),
        };
        let mut area = ScrollArea::vertical().auto_shrink(false);
        if ui.data_mut(|data| data.remove_temp::<bool>(scroll_to_id())) == Some(true)
            && let Some(at) = rows
                .iter()
                .position(|(_, node)| Some(&node.path) == look.revealed.as_ref())
        {
            // A few rows of what is around it stay in view above.
            area = area.vertical_scroll_offset(points(at.saturating_sub(3)) * design::ROW);
        }
        let mut clicked: Clicked = None;
        design::tight(ui, |ui| {
            let output = area.show_rows(ui, design::ROW, rows.len(), |ui, range| {
                for (depth, node) in &rows[range] {
                    if let Some(click) = draw_row(ui, &look, *depth, node) {
                        clicked = Some(click);
                    }
                }
            });
            note_focus(ui, output.inner_rect);
            blank_menu(ui, rows.len(), &output);
        });
        self.apply_clicked(ui, clicked)
    }

    /// Draws the tree inline inside an outer multi-root `ScrollArea` without a nested scroll box.
    pub fn show_inline(&mut self, ui: &mut Ui) -> Option<TreeAsk> {
        self.collapse_if_asked(ui);
        let mut rows = Vec::new();
        self.visible(0, &mut rows);
        let look = Look {
            text: ui.visuals().text_color(),
            weak: ui.visuals().weak_text_color(),
            guide: design::line_color(ui),
            colors: CodeColors::current(ui),
            revealed: selected(ui.ctx()),
            open: ui.data(|data| data.get_temp(followed_id())).flatten(),
            scripted: ui
                .data_mut(|data| data.remove_temp::<Option<PathBuf>>(double_click_id()))
                .flatten(),
        };
        let mut clicked: Clicked = None;
        design::tight(ui, |ui| {
            for (depth, node) in &rows {
                if let Some(click) = draw_row(ui, &look, *depth, node) {
                    clicked = Some(click);
                }
            }
        });
        self.apply_clicked(ui, clicked)
    }

    fn apply_clicked(&mut self, ui: &mut Ui, clicked: Clicked) -> Option<TreeAsk> {
        let (path, is_dir, double) = clicked?;
        ui.data_mut(|data| data.insert_temp(selected_id(), Some(path.clone())));
        match (is_dir, double) {
            (_, true) => Some(TreeAsk::Rename(path)),
            (true, false) => {
                self.toggle(&path);
                None
            }
            (false, false) => Some(TreeAsk::Open(path)),
        }
    }

    /// "Collapse folders" in the view's title bar asks through egui's memory.
    fn collapse_if_asked(&mut self, ui: &Ui) {
        fn collapse(node: &mut Node) {
            for child in node.children.iter_mut().flatten() {
                child.expanded = false;
                collapse(child);
            }
        }
        let collapse_id = egui::Id::unique(crate::shell::panels::COLLAPSE_TREE);
        if ui.data_mut(|data| data.remove_temp::<bool>(collapse_id)) == Some(true) {
            collapse(self);
        }
    }
}

/// Draws one row and returns its click, if it had one.
fn draw_row(ui: &mut Ui, look: &Look, depth: usize, node: &Node) -> Clicked {
    let marked = look.revealed.as_ref() == Some(&node.path);
    let (rect, response) = design::list_row(ui, marked);
    crate::shell::smoke::publish_button(ui.ctx(), &format!("tree:{}", node.name), rect);
    attach_menu(ui, &response, node);
    let indent = points(depth) * design::INDENT;
    // A thin guide per level, so deep trees stay readable.
    for level in 0..depth {
        let x = rect.left() + 2.5 * design::UNIT + design::UNIT + points(level) * design::INDENT;
        ui.painter()
            .vline(x, rect.y_range(), egui::Stroke::new(1.0, look.guide));
    }
    let chevron_x = rect.left() + 2.5 * design::UNIT + design::UNIT + indent;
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
    let icon_x = chevron_x + design::INDENT;
    paint_icon(ui, look, node, egui::pos2(icon_x, rect.center().y));
    // The file in the tab on show keeps a mark while another row is selected.
    if look.open.as_ref() == Some(&node.path) && !marked {
        let bar = Rect::from_min_size(rect.min, egui::vec2(design::MARK, rect.height()));
        ui.painter()
            .rect_filled(bar, 0.0, ui.visuals().selection.stroke.color);
    }
    let left = icon_x + design::ICON / 2.0 + 1.5 * design::UNIT;
    let galley = design::label_galley(
        ui,
        &node.name,
        design::TEXT,
        look.text,
        rect.right() - left - f32::from(design::PAD),
    );
    design::paint_left(ui, rect, left, galley);
    // The second click of a double-click is a click too: it renames, and does not open or
    // fold again.
    let double = response.double_clicked() || look.scripted.as_ref() == Some(&node.path);
    (double || response.clicked()).then(|| (node.path.clone(), node.is_dir, double))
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
        let (glyph, tint) = crate::look::file_icons::file_icon(&node.path);
        (
            glyph,
            tint.ansi()
                .map_or(look.weak, |ansi| look.colors.ansi[ansi - 1]),
        )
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

/// Below the last row: the menu of the folder itself.
fn blank_menu(ui: &mut Ui, rows: usize, output: &egui::scroll_area::ScrollAreaOutput<()>) {
    let used = points(rows) * design::ROW - output.state.clamped_offset().y;
    let mut blank = output.inner_rect;
    blank.min.y += used.max(0.0);
    if blank.height() > 0.0 {
        let response = ui.interact(blank, ui.scope_id().with("tree-blank"), Sense::click());
        crate::shell::menu::attach(ui, &response, crate::shell::menu::key::tree_blank(), || {
            crate::shell::menu::Target::TreeBlank
        });
    }
}
