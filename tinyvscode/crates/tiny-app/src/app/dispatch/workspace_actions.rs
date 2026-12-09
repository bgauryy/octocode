//! Workspace, Recent, `OpenPath`, Save As, Welcome, `JumpHistory`, and CLI handoff actions.

use std::path::{Path, PathBuf};

use eframe::egui;
use tiny_core::config::WorkspaceSpec;

use crate::shell::overlay::{Overlay, OverlayKind};

use super::super::App;
use super::super::actions::Action;
use super::super::tabs::Tab;
use super::super::workspace::PathPurpose;

impl App {
    pub(super) fn run_workspace_action(&mut self, action: Action) {
        match action {
            Action::SwitchWorkspace(spec) => self.switch_workspace(spec),
            Action::OpenWorkspaceNewWindow(spec) => {
                let target = match &spec {
                    WorkspaceSpec::NoWorkspace => None,
                    WorkspaceSpec::SingleFolder(p) => Some(p.as_path()),
                    WorkspaceSpec::MultiRoot { file: Some(f), .. } => Some(f.as_path()),
                    WorkspaceSpec::MultiRoot {
                        file: None,
                        folders,
                        ..
                    } => folders.first().map(|f| f.path.as_path()),
                };
                self.spawn_new_window(target);
            }
            Action::NewWindow => self.spawn_new_window(None),
            Action::CloseWorkspace => self.close_workspace_to_welcome(),
            Action::CloseWindow => {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Action::PromptOpenFileOrFolder => {
                self.open_path_overlay(PathPurpose::OpenFileOrFolder);
            }
            Action::PromptOpenFolder => {
                self.open_path_overlay(PathPurpose::OpenFolder);
            }
            Action::PromptOpenWorkspaceFile => {
                self.open_path_overlay(PathPurpose::OpenWorkspaceFile);
            }
            Action::PromptAddFolderToWorkspace => {
                self.open_path_overlay(PathPurpose::AddFolderToWorkspace);
            }
            Action::PromptSaveAs => {
                let initial = self
                    .tabs
                    .get(self.active_tab)
                    .and_then(Tab::path)
                    .map_or_else(
                        || format!("{}/untitled.txt", self.root.display()),
                        |p| p.display().to_string(),
                    );
                self.replace_overlay(Overlay::with_query(
                    OverlayKind::OpenPath(PathPurpose::SaveAs),
                    initial,
                ));
            }
            Action::PromptSaveWorkspaceAs => {
                let default_file = self.root.parent().unwrap_or(&self.root).join(format!(
                    "{}.code-workspace",
                    self.workspace_spec.display_name()
                ));
                self.replace_overlay(Overlay::with_query(
                    OverlayKind::OpenPath(PathPurpose::SaveWorkspaceAs),
                    default_file.display().to_string(),
                ));
            }
            Action::RemoveFolderFromWorkspace(path) => self.remove_folder_from_workspace(&path),
            Action::DuplicateWorkspace => self.duplicate_workspace_in_new_window(),
            Action::PickedPath { purpose, path } => self.apply_picked_path(purpose, path),
            Action::SetRecentPinned { key, pinned } => {
                if let Some(store) = self.store.clone() {
                    self.spawn(move || {
                        super::super::msg::Msg::Quiet(
                            store.set_recent_pinned(&key, pinned).map(drop),
                        )
                    });
                }
            }
            Action::RemoveRecent(key) => {
                if let Some(store) = &self.store
                    && let Err(err) = store.remove_recent(&key)
                {
                    self.fail(err);
                }
            }
            Action::ClearRecent => {
                if let Some(store) = &self.store
                    && let Err(err) = store.clear_unpinned_recent()
                {
                    self.fail(err);
                }
            }
            Action::SaveAll => {
                self.save_all();
            }
            Action::ToggleAutoSave => self.toggle_auto_save(),
            Action::RevertFile => self.revert_active_tab(),
            Action::OpenWelcome => self.open_welcome_tab(),
            Action::JumpBack => self.jump_back(),
            Action::JumpForward => self.jump_forward(),
            Action::StopParkedLsp(key) => self.stop_parked_lsp(&key),
            Action::KillParkedShells(key) => self.kill_parked_shells(&key),
            Action::CloseParkedWorkspace(key) => self.close_parked_workspace(&key),
            other => self.run_lean_action(other),
        }
    }

    fn open_path_overlay(&mut self, purpose: PathPurpose) {
        let seed = if self.root.as_os_str().is_empty() {
            std::env::current_dir()
                .ok()
                .map(|p| format!("{}/", p.display()))
                .unwrap_or_default()
        } else {
            format!("{}/", self.root.display())
        };
        self.replace_overlay(Overlay::with_query(OverlayKind::OpenPath(purpose), seed));
    }

    fn open_welcome_tab(&mut self) {
        if let Some(idx) = self.tabs.iter().position(|t| matches!(t, Tab::Welcome)) {
            self.active_tab = idx;
        } else {
            self.open_tab(Tab::Welcome);
        }
    }

    fn apply_picked_path(&mut self, purpose: PathPurpose, path: PathBuf) {
        match purpose {
            PathPurpose::OpenFileOrFolder => self.open_user_target(&path),
            PathPurpose::OpenFolder | PathPurpose::OpenFolderNewWindow => {
                if !path.is_dir() {
                    return self.notify(format!("{} is not a folder", path.display()), true);
                }
                let canon = path.canonicalize().unwrap_or(path);
                if purpose == PathPurpose::OpenFolderNewWindow {
                    self.spawn_new_window(Some(&canon));
                } else {
                    self.switch_workspace(WorkspaceSpec::SingleFolder(canon));
                }
            }
            PathPurpose::OpenWorkspaceFile => match WorkspaceSpec::from_open_target(&path) {
                Ok(spec) => self.switch_workspace(spec),
                Err(err) => self.fail(err),
            },
            PathPurpose::AddFolderToWorkspace => self.add_folder_to_workspace(&path),
            PathPurpose::SaveAs => self.save_tab_as(&path),
            PathPurpose::SaveWorkspaceAs => self.save_workspace_as(&path),
        }
    }

    fn save_tab_as(&mut self, dest: &Path) {
        let Some(Tab::Editor(editor)) = self.tabs.get(self.active_tab) else {
            return self.notify("Open an editable file to Save As…", true);
        };
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            return self.notify(
                format!("could not create {}: {err}", parent.display()),
                true,
            );
        }
        let text = editor.text.clone();
        if let Err(err) = crate::editor::files::write_file(dest, text.as_bytes()) {
            return self.fail(err);
        }
        let old = editor.path.clone();
        let lang = self.languages.shared(dest);
        if old != dest {
            self.lsp_close(&old);
        }
        if let Some(Tab::Editor(ed)) = self.tabs.get_mut(self.active_tab) {
            ed.adopt_saved_path(dest.to_owned());
            ed.language = lang;
            ed.view = crate::editor::view::Cache::default();
        }
        self.saved(dest, &text);
        self.files_changed();
        self.notify(format!("Saved as {}", dest.display()), false);
    }

    fn revert_active_tab(&mut self) {
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) else {
            return self.notify("Open an editable file to revert it", true);
        };
        match editor.reload() {
            Ok(()) => {
                let (path, text) = (editor.path.clone(), editor.text.clone());
                self.lsp_sync(&path, text, true);
                self.notify(format!("Reverted {}", path.display()), false);
            }
            Err(err) => self.fail(err),
        }
    }

    fn toggle_auto_save(&mut self) {
        if self.config.autosave_ms > 0 {
            self.config.autosave_ms = 0;
            self.notify("Auto Save turned off (save with Cmd/Ctrl+S)", false);
        } else {
            self.config.autosave_ms = 1000;
            self.save_all();
            self.notify("Auto Save turned on", false);
        }
    }

    fn open_user_target(&mut self, path: &Path) {
        if tiny_core::config::is_workspace_file(path) || path.is_dir() {
            match WorkspaceSpec::from_open_target(path) {
                Ok(spec) => self.switch_workspace(spec),
                Err(err) => self.fail(err),
            }
            return;
        }
        let raw = path.to_string_lossy();
        let (target_path, line) = if path.is_file() {
            (path.to_owned(), None)
        } else if let (file_part, Some(line)) = crate::editor::files::split_line(&raw)
            && Path::new(file_part).is_file()
        {
            (PathBuf::from(file_part), Some(line))
        } else {
            self.notify(format!("{} does not exist", path.display()), true);
            return;
        };
        let canon = target_path.canonicalize().unwrap_or(target_path);
        if self.owning_root(&canon).is_none()
            && let Some(parent) = canon.parent()
        {
            self.switch_workspace(WorkspaceSpec::SingleFolder(parent.to_owned()));
        }
        self.open_file_at(&canon, line, true);
    }

    pub(in crate::app) fn on_handoff_open(&mut self, target: Option<PathBuf>, trust: bool) {
        let Some(path) = target else {
            self.open_welcome_tab();
            return;
        };
        if trust && let Some(store) = &self.store {
            let trust_dir = if path.is_dir() {
                path.clone()
            } else {
                path.parent().unwrap_or(&path).to_owned()
            };
            let _ = store.trust(&trust_dir);
        }
        self.open_user_target(&path);
    }
}
