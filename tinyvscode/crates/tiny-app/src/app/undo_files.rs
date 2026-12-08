//! Taking file operations back: the journal, the trash and restoring from it.

use anyhow::Result;

use super::App;
use super::msg::Msg;

fn op_primary_path(op: &crate::editor::undo::Op) -> & std::path::Path {
    use crate::editor::undo::Op;
    match op {
        Op::Created { path, .. } | Op::CreatedFolder(path) => path,
        Op::Renamed { to, .. } => to,
        Op::Duplicated { copy, .. } => copy,
        Op::Deleted { from, .. } => from,
    }
}

impl App {
    /// Keeps the trashed items of this folder and their rows for "File: Restore Deleted…":
    /// the path in the folder and how long ago it was deleted.
    pub(super) fn list_trash(&mut self, mut items: Vec<crate::editor::undo::Trashed>) {
        let roots: Vec<_> = self
            .all_workspace_roots()
            .into_iter()
            .map(|(p, _, _)| p)
            .collect();
        items.retain(|item| roots.iter().any(|r| item.origin.starts_with(r)));
        let now = std::time::SystemTime::now();
        self.trash_labels = items
            .iter()
            .map(|item| {
                let shown = self
                    .owning_root(&item.origin)
                    .and_then(|(r, _)| item.origin.strip_prefix(r).ok())
                    .unwrap_or(&item.origin);
                let minutes = now.duration_since(item.when).unwrap_or_default().as_secs() / 60;
                let ago = match minutes {
                    0 => "just now".to_owned(),
                    1..60 => format!("{minutes} min ago"),
                    60..1440 => format!("{} h ago", minutes / 60),
                    _ => format!("{} days ago", minutes / 1440),
                };
                format!("{} · deleted {ago}", shown.display())
            })
            .collect();
        self.trash_items = items;
    }

    /// Puts a file operation on the journal, dropping the oldest past its length.
    pub(super) fn journal(&mut self, op: crate::editor::undo::Op) {
        self.file_journal.push_back(op);
        if self.file_journal.len() > crate::editor::undo::JOURNAL_LEN {
            self.file_journal.pop_front();
        }
    }

    /// Takes back the newest file operation, off the UI thread.
    pub(super) fn undo_file_operation(&mut self) {
        let Some(op) = self.file_journal.pop_back() else {
            return self.notify("No file operation to undo", false);
        };
        // The files an undo removes or moves are saved first, like for any file operation.
        if self.autosave_on() {
            self.save_all();
        }
        let root = self
            .owning_root(op_primary_path(&op))
            .map_or_else(|| self.root.clone(), |(r, _)| r.to_owned());
        self.spawn(move || {
            let result = crate::editor::undo::undo(&root, &op);
            Msg::FileUndone(op, result)
        });
    }

    /// Follows an undone file operation: tabs move back with a rename and close with a
    /// removed file. One that could not be undone stays on the journal, and the notice says
    /// why.
    pub(super) fn file_undone(
        &mut self,
        op: crate::editor::undo::Op,
        result: Result<crate::editor::undo::Undone>,
    ) {
        use crate::editor::undo::Undone;
        let title = op.undo_title();
        match result {
            Err(err) => {
                self.journal(op);
                return self.notify(format!("Could not {title}: {err:#}"), true);
            }
            Ok(Undone::Renamed { from, to }) => self.tabs_follow(&from, &to),
            Ok(Undone::Removed(path)) => {
                for index in (0..self.tabs.len()).rev() {
                    if self.tabs[index].path().is_some_and(|open| open == path) {
                        self.close_tab(index);
                    }
                }
            }
            Ok(Undone::Restored(path)) => {
                // Also when restored from "File: Restore Deleted…": off the journal.
                self.file_journal.retain(|kept| *kept != op);
                let shown = path
                    .strip_prefix(&self.root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                self.notify(format!("Restored {shown}"), false);
                return self.files_changed();
            }
        }
        self.notify(format!("Undo: {title}"), false);
        self.files_changed();
    }
}
