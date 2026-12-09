//! Reading the tree's folders: the entries of one folder, which of them an ignore rule
//! hides, and the re-read of every open folder after a change on disk.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::Node;

/// The names an ignore rule does not hide, by folder (`tiny_core::search::kept_in`).
type Kept = HashMap<PathBuf, HashSet<OsString>>;

impl Node {
    /// Reads and sorts the immediate entries of `dir`, skipping `.git`, and marks those an
    /// ignore rule hides. Safe to invoke on a background worker thread.
    pub fn read_children(dir: &Path) -> Vec<Node> {
        Self::read_marked(dir, &tiny_core::search::kept_names(dir))
    }

    /// The entries of `dir`, sorted; one whose name is not in `kept` is marked ignored.
    fn read_marked(dir: &Path, kept: &HashSet<OsString>) -> Vec<Node> {
        let mut children: Vec<Node> = std::fs::read_dir(dir)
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
                    ignored: !kept.contains(&entry.file_name()),
                    name,
                    path: entry.path(),
                    is_dir,
                    expanded: false,
                    loading: false,
                    children: None,
                    requested_loads: Vec::new(),
                })
            })
            .collect();
        // Directories first, then by name without regard to case. The key is made once per
        // entry: a folder can hold tens of thousands.
        children.sort_by_cached_key(|node| (!node.is_dir, node.name.to_lowercase()));
        children
    }

    /// Drains subfolder paths queued for off-UI-thread directory reads.
    pub fn take_requested_loads(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.requested_loads)
    }

    /// Populates the directory node at `folder` with entries loaded off the UI thread.
    /// Returns `None` once adopted, or `Some(children)` if `folder` is not beneath this root.
    pub fn adopt_loaded_folder(&mut self, folder: &Path, children: Vec<Node>) -> Option<Vec<Node>> {
        if self.path == folder {
            if self.is_dir {
                if self.children.is_none() {
                    self.adopt(children);
                }
                self.loading = false;
            }
            return None;
        }
        if !self.is_dir || !folder.starts_with(&self.path) {
            return Some(children);
        }
        let Some(entries) = self.children.as_mut() else {
            return Some(children);
        };
        for child in entries {
            if child.is_dir && folder.starts_with(&child.path) {
                return child.adopt_loaded_folder(folder, children);
            }
        }
        Some(children)
    }

    pub(super) fn load(&mut self) {
        self.adopt(Self::read_children(&self.path));
        self.loading = false;
    }

    /// Takes the entries read for this folder; under an ignored folder all of them are ignored.
    fn adopt(&mut self, mut children: Vec<Node>) {
        for child in &mut children {
            child.ignored |= self.ignored;
        }
        self.children = Some(children);
    }

    /// Re-reads every expanded directory, keeping what is expanded. The ignore rules are
    /// read once for all of them.
    pub fn refresh(&mut self) {
        let mut open = HashSet::new();
        self.open_folders(&mut open);
        if !open.is_empty() {
            let kept = tiny_core::search::kept_in(&self.path, &open);
            self.refresh_marked(&kept);
        }
    }

    /// The folders a refresh re-reads: this one and those under it, each expanded and read.
    fn open_folders(&self, open: &mut HashSet<PathBuf>) {
        if !self.is_dir || !self.expanded || self.children.is_none() {
            return;
        }
        open.insert(self.path.clone());
        for child in self.children.iter().flatten() {
            child.open_folders(open);
        }
    }

    fn refresh_marked(&mut self, kept: &Kept) {
        if !self.is_dir || !self.expanded || self.children.is_none() {
            return;
        }
        // Keep expanded subtrees by path so nested expanded folders and in-flight loads survive.
        let mut old: HashMap<PathBuf, Node> = self
            .children
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|node| node.is_dir && node.expanded)
            .map(|node| (node.path.clone(), node))
            .collect();
        let none = HashSet::new();
        self.adopt(Self::read_marked(
            &self.path,
            kept.get(&self.path).unwrap_or(&none),
        ));
        self.loading = false;
        for child in self.children.iter_mut().flatten() {
            if child.is_dir
                && let Some(prev) = old.remove(&child.path)
            {
                child.expanded = true;
                if prev.children.is_some() {
                    child.children = prev.children;
                    child.refresh_marked(kept);
                } else {
                    child.loading = prev.loading;
                }
            }
        }
    }
}
