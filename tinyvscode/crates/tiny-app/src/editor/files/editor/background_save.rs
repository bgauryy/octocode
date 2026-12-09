//! Saves after a pause, written on a worker: the checks (deleted, changed on disk) run on the UI
//! thread, the write and its flush off it. A per-file gate keeps the newest text on disk when a
//! save the user asked for runs while a background one is still writing.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;

use super::{Editor, Stamp, gone, stamp, write_file};

/// A background save: the text of one revision, for its file.
pub struct SaveJob {
    pub path: PathBuf,
    pub revision: u64,
    text: String,
    gate: Arc<Mutex<Option<u64>>>,
}

impl SaveJob {
    /// Writes the text unless a newer revision is already on disk. Returns the file's stamp
    /// as this write left it, taken here, right after the write: read later, on the UI
    /// thread, it could be the stamp of a write another program made in between, and that
    /// write would then be taken for ours and overwritten by the next save.
    pub fn run(self) -> Result<Option<Stamp>> {
        let mut written = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        if written.is_some_and(|newer| newer >= self.revision) {
            return Ok(None);
        }
        write_file(&self.path, self.text.as_bytes())?;
        *written = Some(self.revision);
        Ok(stamp(&self.path))
    }
}

impl Editor {
    /// Whether a save the user asked for has nothing to settle first, so it can be written
    /// on a worker: the file is where it was, as it was read, and no save is writing.
    pub fn saves_plainly(&self) -> bool {
        !self.saving && !gone(&self.path) && !self.changed_on_disk()
    }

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
    pub fn finish_background_save(
        &mut self,
        revision: u64,
        result: Result<Option<Stamp>>,
    ) -> Result<bool> {
        self.saving = false;
        let written = match result {
            Ok(written) => written,
            Err(err) => return Err(self.failed(err)),
        };
        // The file as the worker's write left it is ours, whichever revision it holds. A
        // job that wrote nothing (a newer save was already on disk) leaves the stamp alone.
        if let Some(stamp) = written {
            self.stamp = Some(stamp);
        }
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
        let written = job.run();
        assert!(editor.finish_background_save(revision, written).unwrap());
        assert!(!editor.dirty);

        // An old job still queued when the user saves newer text writes nothing.
        editor.text = "three\n".to_owned();
        editor.changed(Instant::now());
        let old = editor.begin_background_save().unwrap().unwrap();
        let old_revision = old.revision;
        editor.text = "four\n".to_owned();
        editor.changed(Instant::now());
        editor.save(true).unwrap();
        let skipped = old.run();
        assert!(matches!(skipped, Ok(None)), "the old job writes nothing");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "four\n");
        assert!(
            !editor
                .finish_background_save(old_revision, skipped)
                .unwrap(),
            "edited since"
        );
    }

    /// Another program wrote the file after the worker's write and before the window took
    /// the result. The window once read the stamp at that later moment, took the other
    /// program's write for its own, and the next save overwrote it.
    #[test]
    fn a_write_by_another_program_right_after_ours_is_not_taken_for_ours() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "one\n").unwrap();
        let mut editor = Editor::open(&path).unwrap();
        editor.text = "two\n".to_owned();
        editor.changed(Instant::now());
        let job = editor.begin_background_save().unwrap().unwrap();
        let revision = job.revision;
        let written = job.run();
        std::fs::write(&path, "theirs, and longer\n").unwrap();
        assert!(editor.finish_background_save(revision, written).unwrap());

        editor.text = "three\n".to_owned();
        editor.changed(Instant::now());
        let Err(refused) = editor.begin_background_save() else {
            unreachable!("their write must stop our next save")
        };
        assert!(
            format!("{refused:#}").contains("changed on disk"),
            "{refused:#}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "theirs, and longer\n"
        );
    }
}
