//! The file tree: folders read when first opened, and what is on show.

mod draw;
mod state;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use eframe::egui;

pub use state::{double_click_scripted, path_moved, selected, tree_focused};
use state::{followed_id, scroll_to_id, selected_id};

/// A directory or file of the tree. Directories read their children when first expanded.
pub struct Node {
    name: String,
    path: PathBuf,
    is_dir: bool,
    expanded: bool,
    children: Option<Vec<Node>>,
}

impl Node {
    pub fn empty() -> Self {
        Self {
            name: String::new(),
            path: PathBuf::new(),
            is_dir: false,
            expanded: false,
            children: Some(Vec::new()),
        }
    }

    pub fn root(path: &Path) -> Self {
        let mut root = Self::root_lazy(path);
        root.load();
        root
    }

    /// Creates an unloaded root node so cold startup never runs synchronous `read_dir` before
    /// Frame 1; populated post-Frame-1 via [`Self::adopt_loaded_root`] or lazily via [`Self::ensure_loaded`].
    pub fn root_lazy(path: &Path) -> Self {
        Self {
            name: String::new(),
            path: path.to_owned(),
            is_dir: true,
            expanded: true,
            children: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.children.is_some()
    }

    pub fn ensure_loaded(&mut self) {
        if self.is_dir && self.children.is_none() {
            self.load();
        }
    }

    pub fn adopt_loaded_root(&mut self, root_path: &Path, loaded: Self) {
        if self.path == root_path && self.children.is_none() {
            self.children = loaded.children;
        }
    }

    fn load(&mut self) {
        let mut children: Vec<Node> = std::fs::read_dir(&self.path)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == ".git" {
                    return None;
                }
                let is_dir = entry.file_type().ok()?.is_dir();
                Some(Node {
                    name,
                    path: entry.path(),
                    is_dir,
                    expanded: false,
                    children: None,
                })
            })
            .collect();
        // Directories first, then by name without regard to case. The key is made once per
        // entry: a folder can hold tens of thousands.
        children.sort_by_cached_key(|node| (!node.is_dir, node.name.to_lowercase()));
        self.children = Some(children);
    }

    /// Re-reads every expanded directory, keeping what is expanded.
    pub fn refresh(&mut self) {
        if !self.is_dir || !self.expanded || self.children.is_none() {
            return;
        }
        // The folders that were open, as a set: a folder can hold tens of thousands of entries.
        let open: std::collections::HashSet<PathBuf> = self
            .children
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|node| node.expanded)
            .map(|node| node.path)
            .collect();
        self.load();
        for child in self.children.iter_mut().flatten() {
            if child.is_dir && open.contains(&child.path) {
                child.expanded = true;
                child.children = Some(Vec::new());
                child.refresh();
            }
        }
    }

    /// The rows on show: every node under an expanded directory, top to bottom.
    fn visible<'a>(&'a self, depth: usize, rows: &mut Vec<(usize, &'a Node)>) {
        for child in self.children.iter().flatten() {
            rows.push((depth, child));
            if child.is_dir && child.expanded {
                child.visible(depth + 1, rows);
            }
        }
    }

    /// Opens or closes the directory at `path`.
    fn toggle(&mut self, path: &Path) {
        for child in self.children.iter_mut().flatten() {
            if child.path == path {
                child.expanded = !child.expanded;
                if child.expanded && child.children.is_none() {
                    child.load();
                }
                return;
            }
            if child.is_dir && path.starts_with(&child.path) {
                return child.toggle(path);
            }
        }
    }

    /// Opens the folders on the way to `path` and marks its row, which the next frame
    /// scrolls into view. Reads each folder on the way that was never opened.
    pub fn reveal(&mut self, ctx: &egui::Context, path: &Path) {
        self.expand_to(path);
        ctx.data_mut(|data| {
            data.insert_temp(selected_id(), Some(path.to_owned()));
            data.insert_temp(scroll_to_id(), true);
        });
    }

    /// Selects the row of the file on show when that file changes, so the selection follows
    /// the tabs. A file the tree itself selected (by a click) is left where it is.
    pub fn follow(&mut self, ctx: &egui::Context, root: &Path, shown: Option<&Path>) {
        let last: Option<PathBuf> = ctx.data(|data| data.get_temp(followed_id())).flatten();
        if last.as_deref() == shown {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(followed_id(), shown.map(Path::to_owned)));
        if let Some(path) = shown.filter(|path| path.starts_with(root) && *path != root)
            && selected(ctx).as_deref() != Some(path)
        {
            self.reveal(ctx, path);
        }
    }

    /// Opens the folders above `path`.
    fn expand_to(&mut self, path: &Path) {
        self.ensure_loaded();
        let mut node = self;
        while let Some(children) = node.children.as_mut() {
            let Some(next) = children
                .iter_mut()
                .find(|child| path.starts_with(&child.path))
            else {
                break;
            };
            if next.path == path {
                break;
            }
            next.expanded = true;
            if next.children.is_none() {
                next.load();
            }
            node = next;
        }
    }
}

/// What a click in the tree asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeAsk {
    Open(PathBuf),
    /// A double-click: the same prompt as the menu's "Rename…".
    Rename(PathBuf),
}
