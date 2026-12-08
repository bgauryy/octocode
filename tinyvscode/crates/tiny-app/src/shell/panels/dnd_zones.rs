//! Sidebar, Multi-Root Explorer, and Tab Strip Drag-and-Drop drop zones.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, DragAndDrop, FontId, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::app::{Action, App};
use crate::look::design;
use crate::look::icons;
use crate::shell::dnd::{self, DragSource, UiDrag};

impl App {
    /// Top drop banner shown inside `FILES` whenever external OS folders or `.code-workspace`
    /// files are dragged, so tall trees always expose an explicit `"Add & Open Folder"` target.
    pub(super) fn files_add_folder_drop_bar(&mut self, ui: &mut Ui) {
        let has_ext_dir = matches!(
            dnd::active_drag(ui.ctx()),
            Some(DragSource::External(ref paths))
                if paths.iter().any(|p| p.is_dir() || tiny_config::is_workspace_file(p))
        ) || !dnd::pending_os_drops(ui.ctx()).is_empty();
        if !has_ext_dir {
            return;
        }
        let h = design::ROW + design::UNIT;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        let inner = rect.shrink2(Vec2::new(f32::from(design::PAD), 1.0));
        let hovered = ui.rect_contains_pointer(rect);
        let accent = self.theme.accent;
        let fill = Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            if hovered { 42 } else { 18 },
        );
        ui.painter().rect(
            inner,
            CornerRadius::same(design::RADIUS),
            fill,
            Stroke::new(if hovered { 1.5 } else { 1.0 }, accent),
            StrokeKind::Inside,
        );
        let label = if self.workspace_spec.is_empty() {
            format!("{}  Drop folder here to open", icons::FOLDER_OPEN)
        } else {
            format!("{}  Add folder to workspace & open", icons::NEW)
        };
        ui.painter().text(
            inner.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(design::SMALL),
            if hovered { self.theme.text } else { accent },
        );
        if hovered {
            dnd::set_badge(ui.ctx(), "+ Add Folder to Workspace", true);
            let dropped = dnd::pending_os_drops(ui.ctx());
            if !dropped.is_empty() {
                dnd::mark_os_drop_consumed(ui.ctx());
                self.actions.push(Action::AddDroppedFolders(dropped));
            }
        }
    }

    /// Empty-workspace sidebar drop zone (`"No folder is open in this window"`).
    pub(super) fn empty_files_drop_zone(&mut self, ui: &mut Ui, rect: Rect) {
        if !ui.rect_contains_pointer(rect) {
            return;
        }
        if matches!(dnd::active_drag(ui.ctx()), Some(DragSource::External(_))) {
            paint_zone_border(ui, rect.shrink(1.0), self.theme.accent);
            dnd::set_badge(ui.ctx(), "Open in Workspace", true);
        }
        let dropped = dnd::pending_os_drops(ui.ctx());
        if !dropped.is_empty() {
            dnd::mark_os_drop_consumed(ui.ctx());
            self.actions.push(Action::AddDroppedFolders(dropped));
        }
    }

    /// Renders all roots inside the multi-root `FILES` view with header reorder, drop, and
    /// vertical edge auto-scroll.
    pub(super) fn multi_root_files_view(
        &mut self,
        ui: &mut Ui,
        shown: Option<&Path>,
    ) -> Option<crate::editor::files::TreeAsk> {
        let mut multi_ask = None;
        let out = egui::ScrollArea::vertical()
            .id_salt("multi-root-files")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                dnd::edge_auto_scroll(ui);
                let primary_name = self.workspace_spec.roots().first().map_or_else(
                    || "Folder 1".to_owned(),
                    tiny_config::WorkspaceFolderSpec::display_name,
                );
                let primary_path = self.root.clone();
                let p_resp = super::heading_row(ui, &primary_name);
                self.workspace_root_dnd(ui, 0, &primary_path, &primary_name, &p_resp);
                crate::shell::menu::attach(
                    ui,
                    &p_resp,
                    crate::shell::menu::key::workspace_root(&primary_path),
                    {
                        let path = primary_path.clone();
                        move || crate::shell::menu::Target::WorkspaceRoot {
                            path,
                            can_remove: true,
                        }
                    },
                );
                self.tree.follow(ui.ctx(), &primary_path, shown);
                let mut ask = self.tree.show_inline(ui);
                let extra_count = self.extra_roots.len();
                for extra_idx in 0..extra_count {
                    ui.add_space(design::UNIT);
                    let (r_path, r_name) = {
                        let extra = &self.extra_roots[extra_idx];
                        (extra.path.clone(), extra.name.clone())
                    };
                    let r_resp = super::heading_row(ui, &r_name);
                    self.workspace_root_dnd(ui, extra_idx + 1, &r_path, &r_name, &r_resp);
                    crate::shell::menu::attach(
                        ui,
                        &r_resp,
                        crate::shell::menu::key::workspace_root(&r_path),
                        {
                            let path = r_path.clone();
                            move || crate::shell::menu::Target::WorkspaceRoot {
                                path,
                                can_remove: true,
                            }
                        },
                    );
                    let extra = &mut self.extra_roots[extra_idx];
                    extra.tree.follow(ui.ctx(), &extra.path, shown);
                    ask = ask.or_else(|| extra.tree.show_inline(ui));
                }
                multi_ask = ask;
            });
        crate::editor::files::note_tree_viewport_focus(ui, out.inner_rect);
        multi_ask
    }

    /// Drag-and-drop reorder & drop target on a multi-root folder section header.
    pub(super) fn workspace_root_dnd(
        &mut self,
        ui: &Ui,
        index: usize,
        root_path: &Path,
        root_name: &str,
        resp: &Response,
    ) {
        let ctx = ui.ctx();
        let p_buf = root_path.to_path_buf();
        let n_str = root_name.to_owned();
        dnd::maybe_start_drag(ctx, resp, || UiDrag::WorkspaceRoot {
            path: p_buf,
            name: n_str,
            index,
        });
        if !ui.rect_contains_pointer(resp.rect) {
            return;
        }
        let Some(drag) = dnd::active_drag(ctx) else {
            return;
        };
        let accent = self.theme.accent;
        match drag {
            DragSource::Internal(UiDrag::WorkspaceRoot { index: from, .. }) if from != index => {
                let before = ctx
                    .input(|i| i.pointer.latest_pos())
                    .is_none_or(|p| p.y < resp.rect.center().y);
                let y = if before {
                    resp.rect.top() + 1.0
                } else {
                    resp.rect.bottom() - 1.0
                };
                ui.painter()
                    .hline(resp.rect.x_range(), y, Stroke::new(2.0, accent));
                let dir_glyph = if before { icons::PREVIOUS } else { icons::NEXT };
                dnd::set_badge(ctx, format!("{dir_glyph} Reorder Folder"), true);
                if ctx.input(|i| i.pointer.any_released()) {
                    let mut to = if before { index } else { index + 1 };
                    if from < to {
                        to = to.saturating_sub(1);
                    }
                    if from != to {
                        self.actions.push(Action::ReorderWorkspaceRoot { from, to });
                    }
                    DragAndDrop::clear_payload(ctx);
                }
            }
            DragSource::Internal(UiDrag::TreeItem { path: src, .. }) => {
                let copy_mod = dnd::is_copy_modifier(ctx);
                let valid = src != root_path
                    && !root_path.starts_with(&src)
                    && (copy_mod || src.parent() != Some(root_path));
                if valid {
                    paint_zone_border(ui, resp.rect, accent);
                    let verb = if copy_mod {
                        format!("{} Copy to", icons::NEW)
                    } else {
                        format!("{} Move to", icons::FORWARD)
                    };
                    dnd::set_badge(ctx, format!("{verb} {root_name}/"), true);
                    if ctx.input(|i| i.pointer.any_released()) {
                        self.actions.push(if copy_mod {
                            Action::CopyEntry {
                                from: src,
                                dest_dir: root_path.to_path_buf(),
                            }
                        } else {
                            Action::MoveEntry {
                                from: src,
                                dest_dir: root_path.to_path_buf(),
                            }
                        });
                        DragAndDrop::clear_payload(ctx);
                    }
                }
            }
            DragSource::External(_) => {
                paint_zone_border(ui, resp.rect, accent);
                dnd::set_badge(ctx, format!("+ Copy into {root_name}/"), true);
                let dropped: Vec<PathBuf> = dnd::pending_os_drops(ctx)
                    .into_iter()
                    .filter(|p| p != root_path && !root_path.starts_with(p))
                    .collect();
                if !dropped.is_empty() {
                    dnd::mark_os_drop_consumed(ctx);
                    self.actions.push(Action::ImportExternal {
                        sources: dropped,
                        dest_dir: root_path.to_path_buf(),
                    });
                }
            }
            DragSource::Internal(_) => {}
        }
    }

    /// Drag-and-drop reordering on an individual editor tab.
    pub(super) fn tab_dnd(
        &mut self,
        ui: &Ui,
        index: usize,
        title: &str,
        tab_path: Option<&Path>,
        resp: &Response,
    ) {
        let ctx = ui.ctx();
        let t_str = title.to_owned();
        let p_opt = tab_path.map(Path::to_owned);
        dnd::maybe_start_drag(ctx, resp, || UiDrag::EditorTab {
            index,
            title: t_str,
            path: p_opt,
        });
        if !ui.rect_contains_pointer(resp.rect) {
            return;
        }
        if let Some(DragSource::Internal(UiDrag::EditorTab { index: from, .. })) =
            dnd::active_drag(ctx)
            && from != index
        {
            let before = ctx
                .input(|i| i.pointer.latest_pos())
                .is_none_or(|p| p.x < resp.rect.center().x);
            let x = if before {
                resp.rect.left() + 1.0
            } else {
                resp.rect.right() - 1.0
            };
            ui.painter()
                .vline(x, resp.rect.y_range(), Stroke::new(2.0, self.theme.accent));
            let dir_glyph = if before { icons::BACK } else { icons::FORWARD };
            dnd::set_badge(ctx, format!("{dir_glyph} Reorder Tab"), true);
            if ctx.input(|i| i.pointer.any_released()) {
                let mut to = if before { index } else { index + 1 };
                if from < to {
                    to = to.saturating_sub(1);
                }
                if from != to {
                    self.actions.push(Action::ReorderTab { from, to });
                }
                DragAndDrop::clear_payload(ctx);
            }
        }
    }

    /// Dropping files onto the tab strip opens them as tabs.
    pub(super) fn tab_strip_drop(&mut self, ui: &Ui, strip: Rect) {
        let ctx = ui.ctx();
        if !ui.rect_contains_pointer(strip) {
            return;
        }
        match dnd::active_drag(ctx) {
            Some(DragSource::Internal(UiDrag::TreeItem {
                path,
                is_dir: false,
                ..
            })) => {
                paint_zone_border(ui, strip, self.theme.accent);
                dnd::set_badge(ctx, "Open Tab", true);
                if ctx.input(|i| i.pointer.any_released()) {
                    self.actions.push(Action::OpenFile(path));
                    DragAndDrop::clear_payload(ctx);
                }
            }
            Some(DragSource::External(_)) => {
                paint_zone_border(ui, strip, self.theme.accent);
                dnd::set_badge(ctx, "Open Tab", true);
                let dropped = dnd::pending_os_drops(ctx);
                if !dropped.is_empty() {
                    dnd::mark_os_drop_consumed(ctx);
                    self.actions.push(Action::AddDroppedFolders(dropped));
                }
            }
            _ => {}
        }
    }
}

pub(super) fn paint_zone_border(ui: &Ui, rect: Rect, accent: Color32) {
    ui.painter().rect(
        rect.shrink(1.0),
        CornerRadius::same(design::RADIUS),
        Color32::TRANSPARENT,
        Stroke::new(1.5, accent),
        StrokeKind::Inside,
    );
}
