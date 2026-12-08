//! Following the file on disk without blocking the window: [`DiskCheck::look`] runs on a worker
//! (a `stat`, and a read when the file changed), [`Editor::apply_disk`] on the UI thread.

use std::path::PathBuf;

use anyhow::Result;

use super::{Editor, Stamp, gone, read_text, stamp};

/// What an editor knows of its file, to compare on a worker.
pub struct DiskCheck {
    path: PathBuf,
    known: Option<Stamp>,
}

/// What the worker found: the file changed, or went away.
pub struct DiskSeen {
    pub path: PathBuf,
    known: Option<Stamp>,
    now: Option<Stamp>,
    gone: bool,
    /// The new text, read for a change.
    text: Option<Result<String>>,
}

impl DiskCheck {
    /// Looks at the file: `None` when it is as the editor last saw it.
    pub fn look(self) -> Option<DiskSeen> {
        let gone = gone(&self.path);
        let now = stamp(&self.path);
        if !gone && now == self.known {
            return None;
        }
        let text = (!gone).then(|| read_text(&self.path));
        Some(DiskSeen {
            path: self.path,
            known: self.known,
            now,
            gone,
            text,
        })
    }
}

impl Editor {
    /// What a worker needs to tell whether this file changed on disk.
    pub fn disk_check(&self) -> DiskCheck {
        DiskCheck {
            path: self.path.clone(),
            known: self.stamp,
        }
    }

    /// Takes what the worker found, as [`Editor::reload_if_changed`] does: a clean editor takes
    /// the new text (one undo step), one with unsaved edits keeps them and notes the change. A
    /// result about a file this editor saved or reloaded since is dropped.
    pub fn apply_disk(&mut self, seen: DiskSeen) {
        if seen.known != self.stamp {
            return;
        }
        self.deleted = seen.gone;
        if seen.gone {
            return;
        }
        if self.dirty {
            self.disk_changed = true;
            return;
        }
        // A file that grew past the editing limit or stopped being text stays as it was; the
        // next save asks before writing it.
        if let Some(Ok(text)) = seen.text {
            self.take_disk_text(text, seen.now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_on_disk_reloads_a_clean_tab_and_marks_an_edited_one() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "one\n").unwrap();
        let mut editor = Editor::open(&path).unwrap();
        assert!(editor.disk_check().look().is_none(), "unchanged");

        std::fs::write(&path, "two, longer\n").unwrap();
        let seen = editor.disk_check().look().expect("changed");
        editor.apply_disk(seen);
        assert_eq!(editor.text, "two, longer\n");

        editor.text.push_str("mine\n");
        editor.changed(std::time::Instant::now());
        std::fs::write(&path, "three, longer still\n").unwrap();
        let seen = editor.disk_check().look().expect("changed again");
        editor.apply_disk(seen);
        assert!(
            editor.disk_changed && editor.text.ends_with("mine\n"),
            "edits are kept"
        );
    }
}
