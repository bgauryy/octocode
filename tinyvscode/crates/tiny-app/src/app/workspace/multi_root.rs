//! Multi-root workspace support: secondary `FolderRoot` state, per-root confinement and trust,
//! multi-root Quick Open / Search, and `.code-workspace` save / add / remove operations.

use std::path::{Path, PathBuf};

use tiny_core::config::WorkspaceSpec;
use tiny_core::git::Repo;

use crate::editor::files::Node;

use super::FolderRoot;
use crate::app::App;
use crate::app::msg::Msg;

impl App {
    /// Rebuilds `self.extra_roots` for roots `[1..]` of a `MultiRoot` workspace.
    pub(crate) fn rebuild_extra_roots(&mut self) {
        let specs = self.workspace_spec.roots();
        if specs.len() <= 1 {
            self.extra_roots.clear();
            return;
        }
        let mut extras = Vec::with_capacity(specs.len().saturating_sub(1));
        for spec in specs.into_iter().skip(1) {
            let path = spec.path.canonicalize().unwrap_or(spec.path);
            let trusted = super::trusted_in(self.store.as_deref(), &path);
            let repo = Repo::discover_as(&path, !trusted).ok();
            let name = spec.name.unwrap_or_else(|| {
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |s| s.to_string_lossy().into_owned(),
                )
            });
            let tree = Node::root_lazy(&path);
            extras.push(FolderRoot {
                path,
                name,
                restricted: !trusted,
                repo,
                tree,
            });
        }
        self.extra_roots = extras;
    }

    /// Returns `(path, display_name, restricted)` for every root in the active workspace.
    pub(crate) fn all_workspace_roots(&self) -> Vec<(PathBuf, String, bool)> {
        if self.workspace_spec.is_empty() {
            return Vec::new();
        }
        let primary_name = self.workspace_spec.roots().first().map_or_else(
            || self.workspace_spec.display_name(),
            tiny_core::config::WorkspaceFolderSpec::display_name,
        );
        let mut out = vec![(self.root.clone(), primary_name, self.restricted)];
        for extra in &self.extra_roots {
            out.push((extra.path.clone(), extra.name.clone(), extra.restricted));
        }
        out
    }

    /// Finds the deepest workspace root containing `full`, returning `(root_path, is_restricted)`.
    /// Ensures per-root confinement and per-root trust in multi-root workspaces.
    pub(crate) fn owning_root(&self, full: &Path) -> Option<(&Path, bool)> {
        let mut best: Option<(&Path, bool)> = None;
        if !self.root.as_os_str().is_empty() && full.starts_with(&self.root) {
            best = Some((self.root.as_path(), self.restricted));
        }
        for extra in &self.extra_roots {
            if full.starts_with(&extra.path)
                && best
                    .is_none_or(|(prev, _)| extra.path.as_os_str().len() > prev.as_os_str().len())
            {
                best = Some((extra.path.as_path(), extra.restricted));
            }
        }
        best
    }

    /// Resolves a relative path from Quick Open (`<root_name>/rel` in multi-root, or `rel`) to a full path.
    pub(crate) fn resolve_workspace_path(&self, path: &Path) -> PathBuf {
        if path.is_absolute() || self.extra_roots.is_empty() {
            return if path.is_absolute() {
                path.to_path_buf()
            } else {
                self.root.join(path)
            };
        }
        let mut comps = path.components();
        if let Some(first) = comps.next() {
            let prefix = first.as_os_str().to_string_lossy();
            let rest: PathBuf = comps.collect();
            let primary_name = self
                .workspace_spec
                .roots()
                .first()
                .map(tiny_core::config::WorkspaceFolderSpec::display_name);
            if primary_name.as_deref() == Some(prefix.as_ref()) {
                return self.root.join(rest);
            }
            if let Some(extra) = self.extra_roots.iter().find(|r| r.name == prefix) {
                return extra.path.join(rest);
            }
        }
        self.root.join(path)
    }

    /// Lists Quick Open files across all roots (`<root_name>/...` when multi-root).
    pub(crate) fn request_workspace_files(&self) {
        if self.workspace_spec.is_empty() {
            return;
        }
        if self.extra_roots.is_empty() {
            if self.repo.is_some() {
                self.with_repo(|repo| Msg::Files(repo.files()));
            } else {
                let root = self.root.clone();
                let excludes = self.config.exclude_globs.clone();
                self.spawn(move || Msg::Files(tiny_core::search::files_filtered(&root, &excludes)));
            }
            return;
        }
        let excludes = self.config.exclude_globs.clone();
        let roots: Vec<(String, PathBuf, Option<Repo>)> = std::iter::once((
            self.workspace_spec.roots().first().map_or_else(
                || "root".to_owned(),
                tiny_core::config::WorkspaceFolderSpec::display_name,
            ),
            self.root.clone(),
            self.repo.clone(),
        ))
        .chain(
            self.extra_roots
                .iter()
                .map(|r| (r.name.clone(), r.path.clone(), r.repo.clone())),
        )
        .collect();
        self.spawn(move || {
            let mut combined = Vec::new();
            for (name, root_path, repo) in roots {
                let list = match repo {
                    Some(r) => r
                        .files()
                        .or_else(|_| tiny_core::search::files_filtered(&root_path, &excludes)),
                    None => tiny_core::search::files_filtered(&root_path, &excludes),
                };
                if let Ok(paths) = list {
                    for rel in paths {
                        combined.push(PathBuf::from(&name).join(rel));
                    }
                }
            }
            Msg::Files(Ok(combined))
        });
    }

    pub(crate) fn add_folder_to_workspace(&mut self, folder: &Path) {
        if !folder.is_dir() {
            self.notify(format!("{} is not a folder", folder.display()), true);
            return;
        }
        let canon = folder
            .canonicalize()
            .unwrap_or_else(|_| folder.to_path_buf());
        if self.workspace_spec.is_empty() {
            self.switch_workspace(WorkspaceSpec::SingleFolder(canon.clone()));
            self.show_sidebar = true;
            self.side_view = crate::app::SideView::Files;
            self.tree.ensure_loaded();
            self.tree.reveal_and_expand(&self.ctx, &canon);
            return;
        }
        match self.workspace_spec.with_added_folder(&canon) {
            Ok(next) => {
                self.workspace_spec = next;
                self.rebuild_extra_roots();
                self.show_sidebar = true;
                self.side_view = crate::app::SideView::Files;
                if let Some(extra) = self.extra_roots.iter_mut().find(|r| r.path == canon) {
                    extra.tree.ensure_loaded();
                    extra.tree.reveal_and_expand(&self.ctx, &canon);
                }
                let roots = self.build_workspace_roots();
                self.agent.update_roots(roots);
                if let Some(store) = &self.store {
                    let _ = store.record_recent(&self.workspace_spec);
                }
                self.update_viewport_title();
                self.notify(format!("Added {} to workspace", canon.display()), false);
            }
            Err(err) => self.fail(err),
        }
    }

    pub(crate) fn remove_folder_from_workspace(&mut self, folder: &Path) {
        let next = self.workspace_spec.with_removed_folder(folder);
        if next.is_empty() {
            self.close_workspace_to_welcome();
            return;
        }
        if crate::editor::fileops::same_file(folder, &self.root) {
            self.switch_workspace(next);
        } else {
            self.workspace_spec = next;
            self.rebuild_extra_roots();
            let roots = self.build_workspace_roots();
            self.agent.update_roots(roots);
            self.update_viewport_title();
        }
    }

    pub(crate) fn save_workspace_as(&mut self, dest: &Path) {
        let target = if tiny_core::config::is_workspace_file(dest) {
            dest.to_path_buf()
        } else {
            dest.with_extension("code-workspace")
        };
        match self.workspace_spec.save_workspace_file(&target) {
            Ok(saved) => {
                self.workspace_spec = saved;
                if let Some(store) = &self.store {
                    let _ = store.record_recent(&self.workspace_spec);
                }
                self.update_viewport_title();
                self.notify(format!("Saved workspace to {}", target.display()), false);
            }
            Err(err) => self.fail(err),
        }
    }

    pub(crate) fn duplicate_workspace_in_new_window(&mut self) {
        let target = self
            .workspace_spec
            .workspace_file()
            .or_else(|| self.workspace_spec.primary_root())
            .map(Path::to_path_buf);
        self.spawn_new_window(target.as_deref());
    }

    pub(crate) fn spawn_new_window(&mut self, target: Option<&Path>) {
        let Ok(exe) = std::env::current_exe() else {
            self.notify("Could not locate tinyeditor executable", true);
            return;
        };
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--new-window");
        if let Some(path) = target {
            cmd.arg(path);
        } else {
            cmd.arg("--welcome");
        }
        match cmd
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(err) => self.notify(format!("Could not open new window: {err}"), true),
        }
    }
}
