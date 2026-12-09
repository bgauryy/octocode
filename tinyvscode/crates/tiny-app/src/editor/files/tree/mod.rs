//! The file tree: folders read when first opened, and what is on show.

mod dnd;
#[cfg(test)]
mod dnd_tests;
mod draw;
#[cfg(test)]
mod ignored_tests;
mod load;
mod nav;
mod state;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use eframe::egui;

pub use draw::note_tree_viewport_focus;
#[cfg(any(test, feature = "scripted"))]
pub use state::double_click_scripted;
use state::{followed_id, scroll_to_id, selected_id};
pub use state::{path_moved, selected, tree_focused};

/// A directory or file of the tree. Directories read their children when first expanded.
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent facts of a row: its kind, whether a rule hides it, its fold and its load"
)]
pub struct Node {
    name: String,
    path: PathBuf,
    is_dir: bool,
    /// Hidden by an ignore rule (`.gitignore`, …), or under a folder that is: drawn faded.
    ignored: bool,
    expanded: bool,
    loading: bool,
    children: Option<Vec<Node>>,
    requested_loads: Vec<PathBuf>,
}

impl Node {
    pub fn empty() -> Self {
        Self {
            name: String::new(),
            path: PathBuf::new(),
            is_dir: false,
            ignored: false,
            expanded: false,
            loading: false,
            children: Some(Vec::new()),
            requested_loads: Vec::new(),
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
            ignored: false,
            expanded: true,
            loading: false,
            children: None,
            requested_loads: Vec::new(),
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
            self.loading = false;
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

    /// Opens or closes the directory at `path`, queuing an off-thread read when expanding an
    /// unloaded folder so UI frames never block on `std::fs::read_dir`.
    pub(super) fn toggle_async(&mut self, ctx: &egui::Context, path: &Path) {
        if let Some(load_path) = toggle_node_async(self, path) {
            self.requested_loads.push(load_path);
            ctx.request_repaint();
        }
    }

    /// Expands the visible directory at `dir`, queuing an off-thread read when its children
    /// have not yet been loaded.
    pub(super) fn expand_dir_async(&mut self, ctx: &egui::Context, dir: &Path) {
        if let Some(load_path) = expand_node_async(self, dir) {
            self.requested_loads.push(load_path);
            ctx.request_repaint();
        }
    }

    /// Opens or closes the directory at `path` synchronously.
    #[cfg(test)]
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

    /// Expands `dir` (and every ancestor above it) and loads its immediate children so its
    /// contents are visible right away.
    pub fn expand_dir(&mut self, dir: &Path) {
        self.ensure_loaded();
        if dir == self.path {
            self.expanded = true;
            return;
        }
        self.expand_to(dir);
        let mut node = self;
        while let Some(children) = node.children.as_mut() {
            let Some(next) = children
                .iter_mut()
                .find(|child| dir.starts_with(&child.path))
            else {
                break;
            };
            if next.path == dir {
                if next.is_dir {
                    next.expanded = true;
                    next.ensure_loaded();
                }
                break;
            }
            node = next;
        }
    }

    /// Reveals `path` in the Explorer and, when `path` is a folder, expands it open so its
    /// children are shown immediately.
    pub fn reveal_and_expand(&mut self, ctx: &egui::Context, path: &Path) {
        if path.is_dir() {
            self.expand_dir(path);
        } else {
            self.expand_to(path);
        }
        ctx.data_mut(|data| {
            data.insert_temp(selected_id(), Some(path.to_owned()));
            data.insert_temp(scroll_to_id(), true);
        });
    }

    /// Collapses every expanded subfolder beneath this root.
    pub fn collapse_all(&mut self) {
        fn collapse(node: &mut Node) {
            for child in node.children.iter_mut().flatten() {
                child.expanded = false;
                collapse(child);
            }
        }
        collapse(self);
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

fn toggle_node_async(node: &mut Node, path: &Path) -> Option<PathBuf> {
    for child in node.children.iter_mut().flatten() {
        if child.path == path {
            child.expanded = !child.expanded;
            if child.expanded && child.children.is_none() && !child.loading {
                child.loading = true;
                return Some(child.path.clone());
            }
            return None;
        }
        if child.is_dir && path.starts_with(&child.path) {
            return toggle_node_async(child, path);
        }
    }
    None
}

fn expand_node_async(node: &mut Node, dir: &Path) -> Option<PathBuf> {
    if node.path == dir {
        if node.is_dir {
            node.expanded = true;
            if node.children.is_none() && !node.loading {
                node.loading = true;
                return Some(node.path.clone());
            }
        }
        return None;
    }
    for child in node.children.iter_mut().flatten() {
        if child.is_dir && dir.starts_with(&child.path) {
            return expand_node_async(child, dir);
        }
    }
    None
}

/// What a gesture in the tree asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeAsk {
    Open(PathBuf),
    /// A double-click: the same prompt as the menu's "Rename…".
    Rename(PathBuf),
    /// Internal drag-and-drop move of a file or folder into `dest_dir`.
    Move {
        from: PathBuf,
        dest_dir: PathBuf,
    },
    /// Internal modifier-drag (`Option`/`Ctrl`) copy of a file or folder into `dest_dir`.
    Copy {
        from: PathBuf,
        dest_dir: PathBuf,
    },
    /// External OS drop of files/folders onto a specific folder in the tree.
    ImportExternal {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    },
}
