//! File operations of the Files view and the palette: names, duplicates, deletes and their questions.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::editor::fileops;
use crate::shell::overlay::{NameFor, Overlay, OverlayKind};

use super::App;
use super::actions::Action;
use super::msg::{FileDone, Msg};
use super::tabs::{SideView, Tab};

/// What the "unsaved changes" question is about.
#[derive(Clone)]
pub(crate) enum Unsaved {
    /// Closing the tab that shows this file.
    Tab(PathBuf),
    /// Closing the window.
    Quit,
}

/// A delete waiting for the user's answer.
pub(crate) struct DeleteAsk {
    pub(crate) path: PathBuf,
    /// How many files the folder holds; `None` for a file.
    pub(crate) files: Option<usize>,
    /// A tab of it holds unsaved edits.
    pub(crate) unsaved: bool,
}

impl App {
    /// `(owning_root, relative_path)` for a file or folder inside any root of this workspace.
    pub(super) fn inside_root(&mut self, full: &Path) -> Option<(PathBuf, PathBuf)> {
        let found = self.owning_root(full).and_then(|(root, _)| {
            let rel = fileops::relative_to(root, full)?.to_owned();
            Some((root.to_owned(), rel))
        });
        if found.is_none() {
            self.notify(
                format!("{} is not inside the open folder", full.display()),
                true,
            );
        }
        found
    }

    /// `full` relative to its owning workspace root, for a file operation.
    pub(super) fn inside(&mut self, full: &Path) -> Option<PathBuf> {
        self.inside_root(full).map(|(_, rel)| rel)
    }

    /// Runs a file operation confined to `root` on a background thread.
    pub(super) fn file_op_in(
        &self,
        root: PathBuf,
        work: impl FnOnce(&Path) -> Result<FileDone> + Send + 'static,
    ) {
        self.spawn(move || Msg::FileDone(work(&root)));
    }

    /// Asks for a name in the prompt at the top of the window.
    pub(super) fn ask_name(&mut self, what: NameFor) {
        self.replace_overlay(Overlay::new(OverlayKind::Prompt(what)));
    }

    /// Opens `overlay` in place of the one on show. A theme picker that goes this way chose
    /// nothing, as with Escape: the theme it was previewing gives way to the one in effect.
    pub(crate) fn replace_overlay(&mut self, overlay: Overlay) {
        if self
            .overlay
            .as_ref()
            .is_some_and(|open| *open.kind() == OverlayKind::Themes)
        {
            self.choose_theme(None);
        }
        self.overlay = Some(overlay);
    }

    /// Creates or renames with the name typed into a prompt.
    pub(super) fn apply_name(&mut self, what: NameFor, name: &str) {
        let name = name.to_owned();
        match what {
            NameFor::NewFile(dir) => {
                let Some((root, _)) = self.owning_root(&dir).map(|(r, t)| (r.to_owned(), t)) else {
                    self.notify(
                        format!("{} is not inside the open folder", dir.display()),
                        true,
                    );
                    self.overlay = None;
                    return;
                };
                let relative = dir.strip_prefix(&root).unwrap_or(&dir).join(name);
                self.file_op_in(root, move |root| {
                    fileops::create_file(root, &relative).map(FileDone::Created)
                });
            }
            NameFor::NewFolder(dir) => {
                let Some((root, _)) = self.owning_root(&dir).map(|(r, t)| (r.to_owned(), t)) else {
                    self.notify(
                        format!("{} is not inside the open folder", dir.display()),
                        true,
                    );
                    self.overlay = None;
                    return;
                };
                let parent = dir.strip_prefix(&root).unwrap_or(&dir).to_owned();
                self.file_op_in(root, move |root| {
                    fileops::create_folder(root, &parent, &name).map(FileDone::CreatedFolder)
                });
            }
            NameFor::Rename(from) => match self.inside_root(&from) {
                Some((root, relative)) => self.file_op_in(root, move |root| {
                    let to = fileops::rename(root, &relative, &name)?;
                    Ok(FileDone::Renamed { from, to })
                }),
                None => self.overlay = None,
            },
            NameFor::NewProfile => {
                self.overlay = None;
                self.switch_stack_profile(&name);
            }
            NameFor::RenameSymbol { path, at, .. } => {
                self.overlay = None;
                self.lsp_submit_rename(&path, at, name);
            }
        }
    }

    /// Whether a tab of this file, or of a file in this folder, holds unsaved edits.
    pub(super) fn has_unsaved_under(&self, path: &Path) -> bool {
        self.tabs
            .iter()
            .any(|tab| matches!(tab, Tab::Editor(editor) if editor.dirty && editor.path.starts_with(path)))
    }

    /// Deletes to the Trash at once; asks first where the delete cannot be undone, or when
    /// it would lose unsaved edits.
    pub(super) fn ask_delete(&mut self, path: PathBuf) {
        if self.inside(&path).is_none() {
            return;
        }
        if !self.has_unsaved_under(&path) {
            self.actions.push(Action::Delete(path));
            self.ctx.request_repaint();
            return;
        }
        // Counting a folder's files reads the disk.
        self.spawn(move || Msg::AskDelete {
            files: path.is_dir().then(|| fileops::count_files(&path)),
            path,
        });
    }

    /// Brings the window up to date after a file operation: tabs follow a rename and close
    /// with a delete, a new file opens, and the tree and the changes are read again.
    pub(super) fn file_done(&mut self, done: FileDone) {
        let name = |path: &Path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        // Each operation goes on the journal for Undo, as it is now: a made file is removed
        // by Undo only while it still is.
        match done {
            FileDone::Created(path) => {
                self.journal(crate::editor::undo::Op::Created {
                    stamp: crate::editor::undo::Stamp::of(&path),
                    path: path.clone(),
                });
                let rel = self.rel_posix(&path);
                self.emit_plugin_event(
                    "file:created",
                    rel.as_deref(),
                    None,
                    serde_json::json!({ "path": rel }),
                );
                self.open_file_at(&path, None, true);
            }
            FileDone::CreatedFolder(path) => {
                self.journal(crate::editor::undo::Op::CreatedFolder(path.clone()));
                self.files_changed();
                self.expand_and_reveal_in_tree(&path);
                self.notify(format!("Created the folder {}", name(&path)), false);
                return;
            }
            FileDone::Renamed { from, to } => {
                self.on_renamed_done(&from, &to);
                self.files_changed();
                self.expand_and_reveal_in_tree(&to);
                return;
            }
            FileDone::Copied { path, is_dir } => {
                self.on_copied_done(&path, is_dir);
                return;
            }
            FileDone::BatchImported { items } => {
                self.on_batch_imported(&items);
                return;
            }
            FileDone::Duplicated(path) => {
                self.journal(crate::editor::undo::Op::Duplicated {
                    stamp: crate::editor::undo::Stamp::of(&path),
                    copy: path.clone(),
                });
                let rel = self.rel_posix(&path);
                self.emit_plugin_event(
                    "file:created",
                    rel.as_deref(),
                    None,
                    serde_json::json!({ "path": rel }),
                );
                self.notify(format!("Duplicated as {}", name(&path)), false);
            }
            FileDone::Deleted { path, trashed } => {
                crate::editor::files::path_moved(&self.ctx, &path, None);
                self.journal(crate::editor::undo::Op::Deleted {
                    from: path.clone(),
                    trashed,
                });
                for index in (0..self.tabs.len()).rev() {
                    if self.tabs[index]
                        .path()
                        .is_some_and(|open| open.starts_with(&path))
                    {
                        self.close_tab(index);
                    }
                }
                self.diagnostics.retain(|file, _| !file.starts_with(&path));
                self.lsp_diagnostics
                    .retain(|file, _| !file.starts_with(&path));
                self.plugin_diagnostics
                    .retain(|(_, file), _| !file.starts_with(&path));
                self.symbol_index.remove_path(&path);
                let rel = self.rel_posix(&path);
                self.emit_plugin_event(
                    "file:deleted",
                    rel.as_deref(),
                    None,
                    serde_json::json!({ "path": rel }),
                );
                self.notify(
                    format!(
                        "Deleted {}. Undo in the Files view, or “File: Undo File Operation”, \
                         brings it back.",
                        name(&path)
                    ),
                    false,
                );
            }
        }
        self.files_changed();
    }

    fn on_renamed_done(&mut self, from: &Path, to: &Path) {
        let name = |path: &Path| {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        crate::editor::files::path_moved(&self.ctx, from, Some(to));
        self.journal(crate::editor::undo::Op::Renamed {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
        });
        self.tabs_follow(from, to);
        let updated_imports = self.rewrite_imports_after_rename(from, to);
        let (rel_from, rel_to) = (self.rel_posix(from), self.rel_posix(to));
        self.symbol_index.rename_path(from, to, rel_to.as_deref());
        self.emit_plugin_event(
            "file:renamed",
            rel_to.as_deref(),
            None,
            serde_json::json!({ "from": rel_from, "to": rel_to }),
        );
        let msg = if updated_imports > 0 {
            format!(
                "Renamed {} to {} (updated imports in {updated_imports} file{})",
                name(from),
                name(to),
                if updated_imports == 1 { "" } else { "s" }
            )
        } else {
            format!("Renamed {} to {}", name(from), name(to))
        };
        self.notify(msg, false);
    }

    /// Reads the tree and the changes again after files were made, moved or removed here.
    pub(crate) fn files_changed(&mut self) {
        // A hidden tree is brought up to date when it is shown.
        if self.show_sidebar && self.side_view == SideView::Files {
            self.tree.refresh();
            for extra in &mut self.extra_roots {
                extra.tree.refresh();
            }
        } else {
            self.tree_stale = true;
        }
        self.own_action = true;
        self.refresh_status();
    }

    /// A file operation's end. A name that was refused stays in its prompt, with the reason
    /// under it.
    pub(super) fn on_file_done(&mut self, result: Result<FileDone>) {
        let prompt = self.overlay.as_mut().filter(|overlay| overlay.is_prompt());
        match (result, prompt) {
            (Ok(done), prompt) => {
                if prompt.is_some() {
                    self.overlay = None;
                }
                self.file_done(done);
            }
            (Err(err), Some(prompt)) => prompt.refuse(format!("{err:#}")),
            (Err(err), None) => self.fail(err),
        }
    }

    /// Brings back an item of the trash (`File: Restore Deleted…`).
    pub(super) fn restore_deleted(&mut self, item: crate::editor::undo::Trashed) {
        let root = self
            .owning_root(&item.origin)
            .map_or_else(|| self.root.clone(), |(r, _)| r.to_path_buf());
        let op = crate::editor::undo::Op::Deleted {
            from: item.origin.clone(),
            trashed: item.path.clone(),
        };
        self.spawn(
            move || match crate::editor::undo::restore_trashed(&root, &item) {
                Ok(path) => Msg::FileUndone(op, Ok(crate::editor::undo::Undone::Restored(path))),
                Err(err) => Msg::FileDone(Err(err)),
            },
        );
    }

    /// Copies a file beside itself.
    pub(super) fn duplicate(&mut self, path: &Path) {
        if let Some((root, relative)) = self.inside_root(path) {
            self.file_op_in(root, move |root| {
                fileops::duplicate(root, &relative).map(FileDone::Duplicated)
            });
        }
    }

    /// Deletes into the app's trash, from where Undo brings it back. Where there is no Trash
    /// the user was asked, and it goes for good.
    pub(super) fn delete(&mut self, path: &Path) {
        if let Some((root, relative)) = self.inside_root(path) {
            let trash = self.trash_dir();
            self.file_op_in(root, move |root| {
                let (path, trashed) = crate::editor::undo::trash(root, &relative, &trash)?;
                Ok(FileDone::Deleted { path, trashed })
            });
        }
    }
}

/// Shows a file or folder in the system's file manager, selected where that can be asked
/// for. The path is handed over as one argument, never through a shell.
pub(super) fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg("-R").arg(path);
        command
    } else if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("explorer");
        command.arg("/select,").arg(path);
        command
    } else {
        // No common way to select a file: its folder is opened.
        let mut command = std::process::Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
        command
    };
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // The launcher exits at once; waiting for it keeps it from lingering as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
