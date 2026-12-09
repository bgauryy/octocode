//! Execution of Drag-and-Drop actions across Explorer trees, multi-root workspace folders,
//! editor tabs, side-by-side split panes, and integrated terminals.

use std::path::{Path, PathBuf};

use tiny_core::config::WorkspaceSpec;

use crate::editor::fileops;
use crate::shell::dnd::shell_escape_paths;

use super::super::App;
use super::super::actions::{Action, BottomView};
use super::super::msg::{FileDone, Msg};
use super::super::tabs::{SideView, Tab};

impl App {
    pub(super) fn run_dnd_action(&mut self, action: Action) {
        match action {
            Action::MoveEntry { from, dest_dir } => self.move_entry_dnd(from, &dest_dir),
            Action::CopyEntry { from, dest_dir } => self.copy_entry_dnd(from, &dest_dir),
            Action::ImportExternal { sources, dest_dir } => {
                self.import_external_dnd(sources, &dest_dir);
            }
            Action::AddDroppedFolders(paths) => self.open_or_add_dropped_paths(paths),
            Action::OpenInSplit(path) => self.open_path_in_split(&path),
            Action::ReorderTab { from, to } => self.reorder_tab(from, to),
            Action::ReorderWorkspaceRoot { from, to } => self.reorder_workspace_root(from, to),
            Action::PastePathsInTerminal {
                paths,
                target_terminal,
            } => self.paste_paths_in_terminal(&paths, target_terminal),
            _ => {}
        }
    }

    fn move_entry_dnd(&mut self, from: PathBuf, dest_dir: &Path) {
        let Some((src_root, src_rel)) = self.inside_root(&from) else {
            return;
        };
        let Some((dst_root, dst_restricted)) = self
            .owning_root(dest_dir)
            .map(|(r, rest)| (r.to_path_buf(), rest))
        else {
            self.notify(
                format!("{} is not inside the open folder", dest_dir.display()),
                true,
            );
            return;
        };
        if dst_restricted {
            self.notify("Trust this folder before moving files into it", true);
            return;
        }
        let dst_rel = dest_dir
            .strip_prefix(&dst_root)
            .unwrap_or(dest_dir)
            .to_path_buf();
        self.spawn(move || {
            Msg::FileDone(
                fileops::move_entry(&src_root, &src_rel, &dst_root, &dst_rel)
                    .map(|to| FileDone::Renamed { from, to }),
            )
        });
    }

    fn copy_entry_dnd(&mut self, from: PathBuf, dest_dir: &Path) {
        if self.inside(&from).is_none() {
            return;
        }
        let Some((dst_root, dst_restricted)) = self
            .owning_root(dest_dir)
            .map(|(r, rest)| (r.to_path_buf(), rest))
        else {
            self.notify(
                format!("{} is not inside the open folder", dest_dir.display()),
                true,
            );
            return;
        };
        if dst_restricted {
            self.notify("Trust this folder before copying files into it", true);
            return;
        }
        let dst_rel = dest_dir
            .strip_prefix(&dst_root)
            .unwrap_or(dest_dir)
            .to_path_buf();
        self.spawn(move || {
            Msg::FileDone(
                fileops::copy_into_dir(&from, &dst_root, &dst_rel).map(|path| {
                    let is_dir = path.is_dir();
                    FileDone::Copied { path, is_dir }
                }),
            )
        });
    }

    fn import_external_dnd(&mut self, sources: Vec<PathBuf>, dest_dir: &Path) {
        let Some((dst_root, dst_restricted)) = self
            .owning_root(dest_dir)
            .map(|(r, rest)| (r.to_path_buf(), rest))
        else {
            self.notify(
                format!("{} is not inside the open folder", dest_dir.display()),
                true,
            );
            return;
        };
        if dst_restricted {
            self.notify("Trust this folder before importing files into it", true);
            return;
        }
        let dst_rel = dest_dir
            .strip_prefix(&dst_root)
            .unwrap_or(dest_dir)
            .to_path_buf();
        self.spawn(move || {
            let res = (|| -> anyhow::Result<FileDone> {
                let mut items = Vec::with_capacity(sources.len());
                for src in sources {
                    let copied = fileops::copy_into_dir(&src, &dst_root, &dst_rel)?;
                    let is_dir = copied.is_dir();
                    items.push((copied, is_dir));
                }
                Ok(FileDone::BatchImported { items })
            })();
            Msg::FileDone(res)
        });
    }

    fn open_or_add_dropped_paths(&mut self, paths: Vec<PathBuf>) {
        let mut dirs = Vec::new();
        let mut workspace_files = Vec::new();
        let mut files = Vec::new();
        for p in paths {
            if tiny_core::config::is_workspace_file(&p) {
                workspace_files.push(p);
            } else if p.is_dir() {
                dirs.push(p);
            } else if p.is_file() {
                files.push(p);
            }
        }
        if let Some(ws) = workspace_files.first() {
            match WorkspaceSpec::from_open_target(ws) {
                Ok(spec) => {
                    self.switch_workspace(spec);
                    self.show_sidebar = true;
                    self.side_view = SideView::Files;
                    self.tree.ensure_loaded();
                }
                Err(err) => self.fail(err),
            }
        }
        for dir in dirs {
            self.add_folder_to_workspace(&dir);
        }
        for file in files {
            let canon = file.canonicalize().unwrap_or(file);
            if self.workspace_spec.is_empty()
                && let Some(parent) = canon.parent()
            {
                self.add_folder_to_workspace(parent);
            }
            self.open_file_at(&canon, None, true);
        }
    }

    fn open_path_in_split(&mut self, path: &Path) {
        let full = self.resolve_workspace_path(path);
        let existing = self.tabs.iter().position(|tab| {
            matches!(tab, Tab::Editor(_) | Tab::Viewer(_))
                && tab.path().is_some_and(|open| open == full)
        });
        if let Some(idx) = existing {
            if self.tabs.len() == 1 {
                self.active_tab = idx;
                self.ui_state.focused_pane = 0;
            } else if idx == self.active_tab {
                if let Some(other) = (0..self.tabs.len()).find(|&i| i != idx) {
                    self.active_tab = other;
                    self.ui_state.split_tab = Some(idx);
                    self.ui_state.focused_pane = 1;
                }
            } else {
                self.ui_state.split_tab = Some(idx);
                self.ui_state.focused_pane = 1;
            }
            self.ui_state.record_active(idx, self.tabs.len());
            return;
        }
        self.ui_state.pending_split_path = Some(full.clone());
        self.open_file_at(&full, None, false);
    }

    pub(crate) fn reorder_tab(&mut self, from: usize, to: usize) {
        let len = self.tabs.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.ui_state
            .on_tab_reordered(&mut self.active_tab, from, to);
    }

    pub(crate) fn reorder_workspace_root(&mut self, from: usize, to: usize) {
        let roots = self.workspace_spec.roots();
        if from >= roots.len() || to >= roots.len() || from == to {
            return;
        }
        let next = self.workspace_spec.with_reordered_folder(from, to);
        if from == 0 || to == 0 {
            self.switch_workspace(next);
        } else {
            self.workspace_spec = next;
            self.rebuild_extra_roots();
            for extra in &mut self.extra_roots {
                extra.tree.ensure_loaded();
            }
            let ws_roots = self.build_workspace_roots();
            self.agent.update_roots(ws_roots);
            if let Some(store) = &self.store {
                let _ = store.record_recent(&self.workspace_spec);
            }
            self.update_viewport_title();
        }
    }

    fn paste_paths_in_terminal(&mut self, paths: &[PathBuf], target_terminal: Option<usize>) {
        if paths.is_empty() {
            return;
        }
        if self.restricted && !self.shell_allowed {
            self.notify("Trust this folder before pasting into the terminal", true);
            return;
        }
        self.show_terminal = true;
        self.bottom_view = BottomView::Terminal;
        if self.terminals.is_empty() {
            self.new_terminal(None, None);
        }
        if let Some(idx) = target_terminal
            && idx < self.terminals.len()
        {
            self.active_terminal = idx;
        }
        let escaped = shell_escape_paths(paths);
        if let Some(tab) = self.terminals.get(self.active_terminal) {
            tab.terminal.paste(&format!("{escaped} "));
            self.focus_terminal = true;
        }
    }

    pub(in crate::app) fn expand_and_reveal_in_tree(&mut self, path: &Path) {
        self.show_sidebar = true;
        self.side_view = SideView::Files;
        if path.starts_with(&self.root) {
            self.tree.reveal_and_expand(&self.ctx, path);
        } else {
            for extra in &mut self.extra_roots {
                if path.starts_with(&extra.path) {
                    extra.tree.reveal_and_expand(&self.ctx, path);
                }
            }
        }
    }

    pub(in crate::app) fn on_copied_done(&mut self, path: &Path, is_dir: bool) {
        self.record_copied_item(path, is_dir);
        self.files_changed();
        self.expand_and_reveal_in_tree(path);
        if !is_dir {
            self.open_file_at(path, None, true);
        }
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.notify(format!("Copied {label}"), false);
    }

    pub(in crate::app) fn on_batch_imported(&mut self, items: &[(PathBuf, bool)]) {
        for (path, is_dir) in items {
            self.record_copied_item(path, *is_dir);
        }
        self.files_changed();
        for (path, _) in items {
            self.expand_and_reveal_in_tree(path);
        }
        if let [(single_file, false)] = items {
            self.open_file_at(single_file, None, true);
        }
        if !items.is_empty() {
            self.notify(format!("Imported {} item(s)", items.len()), false);
        }
    }

    fn record_copied_item(&mut self, path: &Path, is_dir: bool) {
        if is_dir {
            self.journal(crate::editor::undo::Op::CreatedFolder(path.to_path_buf()));
        } else {
            self.journal(crate::editor::undo::Op::Created {
                stamp: crate::editor::undo::Stamp::of(path),
                path: path.to_path_buf(),
            });
            let rel = self.rel_posix(path);
            self.emit_plugin_event(
                "file:created",
                rel.as_deref(),
                None,
                serde_json::json!({ "path": rel }),
            );
        }
    }
}
