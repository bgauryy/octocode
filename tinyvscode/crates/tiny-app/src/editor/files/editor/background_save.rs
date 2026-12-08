//! Saves after a pause, written on a worker: the checks (deleted, changed on disk) run on the UI
//! thread, the write and its flush off it. A per-file gate keeps the newest text on disk when a
//! save the user asked for runs while a background one is still writing.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;

use super::{Editor, gone, stamp, write_file};

/// A background save: the text of one revision, for its file.
pub struct SaveJob {
    pub path: PathBuf,
    pub revision: u64,
    text: String,
    gate: Arc<Mutex<Option<u64>>>,
}

impl SaveJob {
    /// Writes the text unless a newer revision is already on disk.
    pub fn run(self) -> Result<()> {
        let mut written = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        if written.is_some_and(|newer| newer >= self.revision) {
            return Ok(());
        }
        write_file(&self.path, self.text.as_bytes())?;
        *written = Some(self.revision);
        Ok(())
    }
}

impl Editor {
    /// Starts a save after a pause: `None` when one is already writing. The same refusals as
    /// [`Editor::save`] (deleted, changed on disk) come back as errors at once.
    pub fn begin_background_save(&mut self) -> Result<Option<SaveJob>> {
        if self.saving {
            return Ok(None);
        }
        self.deleted = gone(&self.path);
        if self.deleted {
            return Err(self.failed(anyhow::anyhow!(
                "{} was deleted on disk; save it to write it again",
                self.path.display()
            )));
        }
        if self.changed_on_disk() {
            self.disk_changed = true;
            return Err(self.failed(anyhow::anyhow!(
                "{} changed on disk since it was read; your edits are kept and not saved",
                self.path.display()
            )));
        }
        self.saving = true;
        // An edit made while it writes asks for the next save itself.
        self.edited_at = None;
        Ok(Some(SaveJob {
            path: self.path.clone(),
            revision: self.revision,
            text: self.text.clone(),
            gate: Arc::clone(&self.save_gate),
        }))
    }

    /// Takes a background save's result for `revision`: `Ok(true)` when the text on disk is the
    /// text in the tab, `Ok(false)` when it was edited meanwhile (still unsaved).
    pub fn finish_background_save(&mut self, revision: u64, result: Result<()>) -> Result<bool> {
        self.saving = false;
        if let Err(err) = result {
            return Err(self.failed(err));
        }
        // The file on disk is ours now, whichever revision it holds.
        self.stamp = stamp(&self.path);
        if self.revision != revision {
            return Ok(false);
        }
        self.dirty = false;
        self.overwrite = false;
        self.disk_changed = false;
        self.deleted = false;
        self.save_error = None;
        self.edited_at = None;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_background_save_marks_clean_and_an_older_one_never_lands_after_a_newer_save() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "one\n").unwrap();
        let mut editor = Editor::open(&path).unwrap();
        editor.text = "two\n".to_owned();
        editor.changed(Instant::now());
        let job = editor.begin_background_save().unwrap().unwrap();
        assert!(
            editor.begin_background_save().unwrap().is_none(),
            "one at a time"
        );
        let revision = job.revision;
        job.run().unwrap();
        assert!(editor.finish_background_save(revision, Ok(())).unwrap());
        assert!(!editor.dirty);

        // An old job still queued when the user saves newer text writes nothing.
        editor.text = "three\n".to_owned();
        editor.changed(Instant::now());
        let old = editor.begin_background_save().unwrap().unwrap();
        let old_revision = old.revision;
        editor.text = "four\n".to_owned();
        editor.changed(Instant::now());
        editor.save(true).unwrap();
        old.run().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "four\n");
        assert!(
            !editor.finish_background_save(old_revision, Ok(())).unwrap(),
            "edited since"
        );
    }
}
