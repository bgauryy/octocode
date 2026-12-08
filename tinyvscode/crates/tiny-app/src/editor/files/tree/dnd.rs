//! Drag-and-drop gestures inside the Explorer file tree: row drag source with hysteresis,
//! parent-folder bubbling, 450 ms spring-loaded folder auto-expand, target highlights, and
//! internal/external drop resolution.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Color32, CornerRadius, DragAndDrop, Rect, Response, Stroke, StrokeKind, Ui,
};

use super::{Node, TreeAsk};
use crate::look::{design, icons};
use crate::shell::dnd::{self, DragSource, SpringPhase, UiDrag};

pub(super) struct TreeDragFrame {
    pub active: Option<DragSource>,
    pub copy_mod: bool,
    pub target_dir: Option<PathBuf>,
    pub target_valid: bool,
    pub spring_row: Option<(PathBuf, f32)>,
    pub expand_now: Option<PathBuf>,
    pub dropped_ask: Option<TreeAsk>,
}

impl TreeDragFrame {
    pub fn begin(ctx: &egui::Context) -> Self {
        Self {
            active: dnd::active_drag(ctx),
            copy_mod: dnd::is_copy_modifier(ctx),
            target_dir: None,
            target_valid: false,
            spring_row: None,
            expand_now: None,
            dropped_ask: None,
        }
    }
}

/// Registers a tree row as a drag source and inspects pointer hover for drop target resolution.
pub(super) fn inspect_row(
    ui: &Ui,
    root_path: &Path,
    node: &Node,
    rect: Rect,
    response: &Response,
    frame: &mut TreeDragFrame,
) {
    let ctx = ui.ctx();
    dnd::maybe_start_drag(ctx, response, || UiDrag::TreeItem {
        path: node.path.clone(),
        is_dir: node.is_dir,
        name: node.name.clone(),
    });
    if frame.active.is_none() {
        frame.active = dnd::active_drag(ctx);
    }

    if let Some(DragSource::Internal(UiDrag::TreeItem { path, .. })) = &frame.active
        && path == &node.path
    {
        ui.painter().rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(128, 128, 128, 28),
        );
    }

    let Some(drag) = frame.active.clone() else {
        return;
    };
    if !matches!(
        drag,
        DragSource::Internal(UiDrag::TreeItem { .. }) | DragSource::External(_)
    ) {
        return;
    }
    if !ui.rect_contains_pointer(rect) {
        return;
    }

    let dest_dir = if node.is_dir {
        node.path.clone()
    } else {
        node.path.parent().unwrap_or(root_path).to_path_buf()
    };
    let (valid, reason) = validate_tree_drop(&drag, &dest_dir, frame.copy_mod);
    frame.target_dir = Some(dest_dir.clone());
    frame.target_valid = valid;

    if node.is_dir && !node.expanded && valid {
        match dnd::spring_hover_dir(ctx, &node.path) {
            Some(SpringPhase::Charging(progress)) => {
                frame.spring_row = Some((node.path.clone(), progress));
                if progress > 0.15 {
                    dnd::set_badge(
                        ctx,
                        format!("{} Opening {}/...", icons::FOLDER_OPEN, node.name),
                        true,
                    );
                } else {
                    dnd::set_badge(ctx, reason, true);
                }
            }
            Some(SpringPhase::ExpandNow) => {
                frame.expand_now = Some(node.path.clone());
                dnd::set_badge(ctx, reason, true);
            }
            None => dnd::set_badge(ctx, reason, true),
        }
    } else {
        if !node.is_dir || node.expanded {
            dnd::clear_spring(ctx);
        }
        dnd::set_badge(ctx, reason, valid);
    }

    if valid {
        maybe_commit_drop(
            ctx,
            &drag,
            &dest_dir,
            frame.copy_mod,
            &mut frame.dropped_ask,
        );
    }
}

/// Inspects the empty area below tree rows for root-level internal moves/copies or external file
/// imports (external folders dropped on blank space are left to the workspace root handler so
/// dropping a folder onto blank Explorer space adds & opens it in the workspace).
pub(super) fn inspect_blank(ui: &Ui, root_path: &Path, blank: Rect, frame: &mut TreeDragFrame) {
    if blank.height() <= 0.0 || frame.target_dir.is_some() || !ui.rect_contains_pointer(blank) {
        return;
    }
    let Some(drag) = frame.active.clone() else {
        return;
    };
    dnd::clear_spring(ui.ctx());
    match &drag {
        DragSource::Internal(UiDrag::TreeItem { .. }) => {
            let (valid, reason) = validate_tree_drop(&drag, root_path, frame.copy_mod);
            frame.target_dir = Some(root_path.to_path_buf());
            frame.target_valid = valid;
            dnd::set_badge(ui.ctx(), reason, valid);
            if valid {
                maybe_commit_drop(
                    ui.ctx(),
                    &drag,
                    root_path,
                    frame.copy_mod,
                    &mut frame.dropped_ask,
                );
            }
        }
        DragSource::External(paths) if paths.iter().all(|p| !p.is_dir()) => {
            let (valid, reason) = validate_tree_drop(&drag, root_path, true);
            frame.target_dir = Some(root_path.to_path_buf());
            frame.target_valid = valid;
            dnd::set_badge(ui.ctx(), reason, valid);
            if valid {
                maybe_commit_drop(ui.ctx(), &drag, root_path, true, &mut frame.dropped_ask);
            }
        }
        _ => {}
    }
}

/// Paints folder target highlights and spring-load progress bars after rows are drawn.
pub(super) fn paint_highlights(
    ui: &Ui,
    root_path: &Path,
    outer_rect: Rect,
    drawn_rows: &[(PathBuf, Rect)],
    frame: &TreeDragFrame,
) {
    let accent = ui.visuals().selection.stroke.color;
    if let Some(ref target) = frame.target_dir
        && frame.target_valid
    {
        let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 28);
        if target == root_path {
            ui.painter().rect(
                outer_rect.shrink(1.0),
                CornerRadius::same(design::RADIUS),
                Color32::TRANSPARENT,
                Stroke::new(1.5, accent),
                StrokeKind::Inside,
            );
        } else if let Some((_, row_rect)) = drawn_rows.iter().find(|(p, _)| p == target) {
            ui.painter().rect(
                row_rect.shrink2(egui::vec2(1.0, 0.5)),
                CornerRadius::same(design::RADIUS),
                fill,
                Stroke::new(1.25, accent),
                StrokeKind::Inside,
            );
        }
    }
    if let Some((ref spring_path, progress)) = frame.spring_row
        && progress > 0.0
        && let Some((_, row_rect)) = drawn_rows.iter().find(|(p, _)| p == spring_path)
    {
        let bar_w = row_rect.width() * progress.clamp(0.0, 1.0);
        let bar = Rect::from_min_size(
            egui::pos2(row_rect.left(), row_rect.bottom() - 2.0),
            egui::vec2(bar_w, 2.0),
        );
        ui.painter().rect_filled(bar, CornerRadius::ZERO, accent);
    }
}

fn dir_label(dir: &Path) -> String {
    dir.file_name()
        .map_or_else(|| "root".to_owned(), |n| n.to_string_lossy().into_owned())
}

fn validate_tree_drop(drag: &DragSource, dest_dir: &Path, copy_mod: bool) -> (bool, String) {
    let dest_name = dir_label(dest_dir);
    match drag {
        DragSource::Internal(UiDrag::TreeItem { path: src, .. }) => {
            if src == dest_dir {
                return (false, "Same folder".to_owned());
            }
            if dest_dir.starts_with(src) {
                return (false, "Cannot drop into subfolder".to_owned());
            }
            if !copy_mod && src.parent() == Some(dest_dir) {
                return (false, format!("Already in {dest_name}/"));
            }
            if copy_mod {
                (true, format!("{} Copy to {dest_name}/", icons::NEW))
            } else {
                (true, format!("{} Move to {dest_name}/", icons::FORWARD))
            }
        }
        DragSource::External(paths) => {
            let ok = paths
                .iter()
                .any(|p| p != dest_dir && !dest_dir.starts_with(p));
            if ok {
                (true, format!("{} Copy into {dest_name}/", icons::NEW))
            } else {
                (false, "Invalid folder target".to_owned())
            }
        }
        DragSource::Internal(_) => (false, String::new()),
    }
}

fn maybe_commit_drop(
    ctx: &egui::Context,
    drag: &DragSource,
    dest_dir: &Path,
    copy_mod: bool,
    out: &mut Option<TreeAsk>,
) {
    match drag {
        DragSource::Internal(UiDrag::TreeItem { path: src, .. }) => {
            if ctx.input(|i| i.pointer.any_released()) {
                *out = Some(if copy_mod {
                    TreeAsk::Copy {
                        from: src.clone(),
                        dest_dir: dest_dir.to_path_buf(),
                    }
                } else {
                    TreeAsk::Move {
                        from: src.clone(),
                        dest_dir: dest_dir.to_path_buf(),
                    }
                });
                DragAndDrop::clear_payload(ctx);
            }
        }
        DragSource::External(_) => {
            let dropped: Vec<PathBuf> = dnd::pending_os_drops(ctx)
                .into_iter()
                .filter(|p| p != dest_dir && !dest_dir.starts_with(p))
                .collect();
            if !dropped.is_empty() {
                dnd::mark_os_drop_consumed(ctx);
                *out = Some(TreeAsk::ImportExternal {
                    sources: dropped,
                    dest_dir: dest_dir.to_path_buf(),
                });
            }
        }
        DragSource::Internal(_) => {}
    }
}
