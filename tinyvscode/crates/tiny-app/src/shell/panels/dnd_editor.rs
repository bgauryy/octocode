//! Panel-level Drag-and-Drop drop zones for Central Editor, Right-Side Split, Terminal PTYs,
//! and end-of-frame Ghost Pill rendering.

use eframe::egui::{Color32, CornerRadius, DragAndDrop, Pos2, Rect, Stroke, StrokeKind, Ui};

use crate::app::{Action, App};
use crate::editor::highlight::CodeColors;
use crate::look::{design, icons};
use crate::shell::dnd::{self, DragSource, UiDrag};

use super::dnd_zones::paint_zone_border;

impl App {
    /// Central editor and right-hand 28% side-by-side split drop zones.
    pub(super) fn central_drop_zones(&mut self, ui: &Ui, central_rect: Rect) {
        let ctx = ui.ctx();
        dnd::update_zones(ctx, |z| z.editor_rect = Some(central_rect));
        if !ui.rect_contains_pointer(central_rect) {
            return;
        }
        let in_right_split = central_rect.width() >= 320.0
            && ctx
                .input(|i| i.pointer.latest_pos())
                .is_some_and(|p| p.x >= central_rect.right() - central_rect.width() * 0.28);
        let right_preview = Rect::from_min_max(
            Pos2::new(central_rect.center().x, central_rect.top()),
            central_rect.max,
        );
        let accent = self.theme.accent;

        match dnd::active_drag(ctx) {
            Some(DragSource::Internal(UiDrag::TreeItem { path, is_dir, .. })) => {
                if !is_dir && in_right_split && !self.tabs.is_empty() {
                    paint_split_preview(ui, right_preview, accent);
                    dnd::set_badge(ctx, format!("{} Open to the Side", icons::FORWARD), true);
                    if ctx.input(|i| i.pointer.any_released()) {
                        self.actions.push(Action::OpenInSplit(path));
                        DragAndDrop::clear_payload(ctx);
                    }
                } else {
                    paint_zone_border(ui, central_rect, accent);
                    let label = if is_dir {
                        format!("{} Add Folder to Workspace", icons::NEW)
                    } else {
                        format!("{} Open", icons::OPEN)
                    };
                    dnd::set_badge(ctx, label, true);
                    if ctx.input(|i| i.pointer.any_released()) {
                        self.actions.push(if is_dir {
                            Action::AddDroppedFolders(vec![path])
                        } else {
                            Action::OpenFile(path)
                        });
                        DragAndDrop::clear_payload(ctx);
                    }
                }
            }
            Some(DragSource::Internal(UiDrag::EditorTab { index, .. }))
                if in_right_split && self.tabs.len() >= 2 =>
            {
                paint_split_preview(ui, right_preview, accent);
                dnd::set_badge(ctx, format!("{} Split Right", icons::FORWARD), true);
                if ctx.input(|i| i.pointer.any_released()) {
                    if index == self.active_tab
                        && let Some(other) = (0..self.tabs.len()).find(|&i| i != index)
                    {
                        self.active_tab = other;
                    }
                    self.ui_state.split_tab = Some(index);
                    self.ui_state.focused_pane = 1;
                    DragAndDrop::clear_payload(ctx);
                }
            }
            Some(DragSource::External(paths)) => {
                let single_file_split = in_right_split
                    && !self.tabs.is_empty()
                    && paths.len() == 1
                    && paths[0].is_file()
                    && !tiny_config::is_workspace_file(&paths[0]);
                if single_file_split {
                    paint_split_preview(ui, right_preview, accent);
                    dnd::set_badge(ctx, format!("{} Open to the Side", icons::FORWARD), true);
                } else {
                    paint_zone_border(ui, central_rect, accent);
                    let any_dir = paths
                        .iter()
                        .any(|p| p.is_dir() || tiny_config::is_workspace_file(p));
                    let label = if any_dir {
                        if self.workspace_spec.is_empty() {
                            format!("{} Open Folder", icons::FOLDER_OPEN)
                        } else {
                            format!("{} Add Folder to Workspace", icons::NEW)
                        }
                    } else {
                        format!("{} Open", icons::OPEN)
                    };
                    dnd::set_badge(ctx, label, true);
                }
            }
            _ => {}
        }

        let dropped = dnd::pending_os_drops(ctx);
        if !dropped.is_empty() {
            dnd::mark_os_drop_consumed(ctx);
            if in_right_split
                && !self.tabs.is_empty()
                && dropped.len() == 1
                && dropped[0].is_file()
                && !tiny_config::is_workspace_file(&dropped[0])
            {
                self.actions.push(Action::OpenInSplit(dropped[0].clone()));
            } else {
                self.actions.push(Action::AddDroppedFolders(dropped));
            }
        }
    }

    /// Dropping files or folders onto a terminal pane pastes shell-escaped paths into that PTY.
    pub(super) fn terminal_pane_drop_zone(&mut self, ui: &Ui, pane_rect: Rect, term_idx: usize) {
        let ctx = ui.ctx();
        dnd::update_zones(ctx, |z| z.terminal_rect = Some(pane_rect));
        if !ui.rect_contains_pointer(pane_rect) {
            return;
        }
        let accent = self.theme.accent;
        match dnd::active_drag(ctx) {
            Some(DragSource::Internal(
                UiDrag::TreeItem { path, .. } | UiDrag::WorkspaceRoot { path, .. },
            )) => {
                paint_zone_border(ui, pane_rect, accent);
                dnd::set_badge(ctx, ">_ Paste Path in Terminal", true);
                if ctx.input(|i| i.pointer.any_released()) {
                    self.actions.push(Action::PastePathsInTerminal {
                        paths: vec![path],
                        target_terminal: Some(term_idx),
                    });
                    DragAndDrop::clear_payload(ctx);
                }
            }
            Some(DragSource::External(_)) => {
                paint_zone_border(ui, pane_rect, accent);
                dnd::set_badge(ctx, ">_ Paste Path in Terminal", true);
            }
            _ => {}
        }
        let dropped = dnd::pending_os_drops(ctx);
        if !dropped.is_empty() {
            dnd::mark_os_drop_consumed(ctx);
            self.actions.push(Action::PastePathsInTerminal {
                paths: dropped,
                target_terminal: Some(term_idx),
            });
        }
    }

    /// End-of-frame fallback OS drop routing + floating Drag Ghost Pill rendering.
    pub(super) fn finish_dnd_frame(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        if let Some(DragSource::External(_)) = dnd::active_drag(ctx)
            && dnd::frame_zones(ctx).badge.is_none()
        {
            dnd::set_badge(ctx, "+ Open / Add to Workspace", true);
        }
        let unconsumed = dnd::pending_os_drops(ctx);
        if !unconsumed.is_empty() {
            dnd::mark_os_drop_consumed(ctx);
            self.actions.push(Action::AddDroppedFolders(unconsumed));
        }
        dnd::paint_drag_ghost(ctx, &self.theme, &CodeColors::current(ui));
    }
}

fn paint_split_preview(ui: &Ui, rect: Rect, accent: Color32) {
    let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 26);
    ui.painter().rect(
        rect.shrink(2.0),
        CornerRadius::same(design::RADIUS),
        fill,
        Stroke::new(1.5, accent),
        StrokeKind::Inside,
    );
}
