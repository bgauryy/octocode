//! Saves after a pause: the checks on the UI thread, the write and its flush on a worker
//! ([`crate::editor::files::Editor::begin_background_save`]).

use std::path::Path;

use super::App;
use super::msg::Msg;
use super::tabs::Tab;

impl App {
    /// Saves a tab after a pause or on leaving it: the write runs on a worker.
    pub(super) fn autosave_tab(&mut self, index: usize) {
        if matches!(self.tabs.get(index), Some(Tab::Editor(editor)) if editor.dirty) {
            self.save_on_worker(index, false);
        }
    }

    /// Saves the tab the user asked to save. The write and its flush run on a worker, so a
    /// slow disk does not hold the window; the answer comes back as [`Msg::Saved`]. A file
    /// that was deleted or changed on disk needs its answer first, and a save still writing
    /// has to finish first: those keep the checks of [`App::save_tab`], at once.
    pub(super) fn save_asked(&mut self, index: usize) {
        match self.tabs.get(index) {
            Some(Tab::Editor(editor)) if editor.saves_plainly() => {
                self.save_on_worker(index, true);
            }
            _ => {
                self.save_tab(index, true);
            }
        }
    }

    /// Saves every editor with unsaved edits on a worker: the window lost the keyboard, and
    /// nothing waits for the outcome.
    pub(super) fn autosave_all(&mut self) {
        for index in 0..self.tabs.len() {
            self.autosave_tab(index);
        }
    }

    fn save_on_worker(&mut self, index: usize, explicit: bool) {
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(index) else {
            return;
        };
        let before = editor.save_error.clone();
        match editor.begin_background_save() {
            Ok(Some(job)) => {
                let (path, revision) = (job.path.clone(), job.revision);
                self.spawn(move || Msg::Saved {
                    path,
                    revision,
                    explicit,
                    result: job.run(),
                });
            }
            Ok(None) => {}
            // A failure repeated by a save after a pause is not announced again: the bar
            // above the editor says it. One the user asked for always is.
            Err(err) => {
                if explicit || before.as_deref() != Some(format!("{err:#}").as_str()) {
                    self.fail(err);
                }
            }
        }
    }

    /// A background save finished: what follows a save runs when the tab still holds the
    /// text that was written.
    pub(super) fn on_saved(
        &mut self,
        path: &Path,
        revision: u64,
        explicit: bool,
        result: anyhow::Result<Option<tiny_core::fs::save::Stamp>>,
    ) {
        let Some(editor) = super::tabs::editor_mut(&mut self.tabs, path) else {
            return;
        };
        let before = editor.save_error.clone();
        match editor.finish_background_save(revision, result) {
            Ok(true) => {
                let deltas = editor.take_lsp_deltas();
                let fallback =
                    (!self.lsp.documents.contains_key(&editor.path)).then(|| editor.buf.snapshot());
                let text = editor.text.clone();
                self.saved_with_deltas(path, &text, deltas, fallback);
            }
            Ok(false) => {}
            Err(err) => {
                if explicit || before.as_deref() != Some(format!("{err:#}").as_str()) {
                    self.fail(err);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Takes the window's messages until `done` holds.
    fn pump(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(app) {
            app.receive();
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::yield_now();
        }
    }

    fn editor(app: &mut App) -> &mut crate::editor::files::Editor {
        let Some(Tab::Editor(editor)) = app.tabs.get_mut(0) else {
            unreachable!("the file is open in the first tab")
        };
        editor
    }

    /// Cmd/Ctrl+S once wrote and flushed the file on the UI thread, so a slow disk held the
    /// window. The write now runs on a worker; a file that needs an answer first (deleted
    /// on disk) is still settled at once.
    #[test]
    fn a_save_the_user_asked_for_is_written_on_a_worker() {
        let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = folder.path().join("notes.rs");
        std::fs::write(&path, "one\n").unwrap();
        let mut app = App::for_test(home.path().into(), folder.path().into(), true);
        app.config.autosave_ms = 0;
        app.open_file_at(&path, None, true);
        pump(&mut app, "the file to open", |app| !app.tabs.is_empty());

        editor(&mut app).text.push_str("two\n");
        editor(&mut app).typed(Instant::now());
        app.save_asked(0);
        // Nothing was written on this thread: the tab is unsaved until the worker answers.
        assert!(editor(&mut app).dirty);
        pump(
            &mut app,
            "the save",
            |app| matches!(&app.tabs[0], Tab::Editor(editor) if !editor.dirty),
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");

        // Deleted on disk: asking to save writes it again, at once.
        std::fs::remove_file(&path).unwrap();
        app.save_asked(0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
    }
}
