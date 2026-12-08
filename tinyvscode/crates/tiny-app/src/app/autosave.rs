//! Saves after a pause: the checks on the UI thread, the write and its flush on a worker
//! ([`crate::editor::files::Editor::begin_background_save`]).

use std::path::Path;

use super::App;
use super::msg::Msg;
use super::tabs::Tab;

impl App {
    /// Saves a tab after a pause or on leaving it: the write runs on a worker.
    pub(super) fn autosave_tab(&mut self, index: usize) {
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(index) else {
            return;
        };
        if !editor.dirty {
            return;
        }
        let before = editor.save_error.clone();
        match editor.begin_background_save() {
            Ok(Some(job)) => {
                let (path, revision) = (job.path.clone(), job.revision);
                self.spawn(move || Msg::Saved {
                    path,
                    revision,
                    result: job.run(),
                });
            }
            Ok(None) => {}
            Err(err) => {
                if before.as_deref() != Some(format!("{err:#}").as_str()) {
                    self.fail(err);
                }
            }
        }
    }

    /// A background save finished: what follows a save runs when the tab still holds the
    /// text that was written.
    pub(super) fn on_saved(&mut self, path: &Path, revision: u64, result: anyhow::Result<()>) {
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
                if before.as_deref() != Some(format!("{err:#}").as_str()) {
                    self.fail(err);
                }
            }
        }
    }
}
