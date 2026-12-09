//! Unsaved text that nothing is about to save, kept where a crash can still write it out
//! ([`tiny_core::crash`]). With saving after a pause on, that save is the protection and
//! nothing is kept here; this is for edits made with it off, and for edits a save could not
//! write.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;

use super::App;
use super::tabs::Tab;
use crate::editor::files::Editor;

/// How long after the last edit a text is kept: the pause a save waits for by default.
const PAUSE: Duration = Duration::from_secs(1);

impl App {
    /// Every editor of this window, those of its parked workspaces included.
    fn editors(&self) -> impl Iterator<Item = &Editor> {
        let parked = self
            .parked_workspaces
            .iter()
            .flat_map(|parked| parked.tabs.iter());
        self.tabs.iter().chain(parked).filter_map(|tab| match tab {
            Tab::Editor(editor) => Some(editor),
            _ => None,
        })
    }

    /// Keeps the text of each editor whose unsaved edits nothing is about to save, once per
    /// pause in the typing, and drops it when the edits are saved or the tab is gone. The
    /// text is copied once per pause, never per frame or per keystroke.
    pub(super) fn keep_drafts(&mut self, ctx: &Context) {
        let (now, autosave) = (Instant::now(), self.autosave_on());
        let mut next: Option<Duration> = None;
        for editor in self.editors() {
            match editor.draft_due_in(now, PAUSE, autosave) {
                Some(Duration::ZERO) => {
                    if !self.drafts.has(&editor.path, editor.revision) {
                        let text = Arc::from(editor.text.as_str());
                        self.drafts.keep(&editor.path, editor.revision, text);
                    }
                }
                Some(wait) => next = Some(next.map_or(wait, |next| next.min(wait))),
                None => {}
            }
        }
        if !self.drafts.is_empty() {
            self.drafts.retain(|path| {
                self.editors().any(|editor| {
                    editor.path == path && editor.draft_due_in(now, PAUSE, autosave).is_some()
                })
            });
        }
        if let Some(wait) = next {
            ctx.request_repaint_after(wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(app: &mut App, text: &str, ago: Duration) {
        let Some(Tab::Editor(editor)) = app.tabs.get_mut(app.active_tab) else {
            unreachable!("the file is open in the active tab")
        };
        editor.text.push_str(text);
        editor.typed(Instant::now().checked_sub(ago).unwrap());
    }

    /// With saving after a pause off, a panic took every unsaved edit. The text is now kept
    /// after each pause, follows the edits, and goes once they are saved.
    #[test]
    fn unsaved_text_is_kept_after_a_pause_when_nothing_else_will_save_it() {
        let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = folder.path().join("notes.rs");
        std::fs::write(&path, "one\n").unwrap();
        let mut app = App::for_test(home.path().into(), folder.path().into(), true);
        app.open_file_at(&path, None, true);
        // The file is read on a worker: its tab is there once that message is taken.
        let deadline = Instant::now() + Duration::from_secs(20);
        while app.tabs.is_empty() {
            app.receive();
            assert!(Instant::now() < deadline, "the file never opened");
            std::thread::yield_now();
        }
        let path = app.tabs[app.active_tab].path().unwrap().to_path_buf();
        let ctx = app.ctx.clone();
        let kept = |app: &App| {
            let Some(Tab::Editor(editor)) = app.tabs.get(app.active_tab) else {
                unreachable!("the file is open in the active tab")
            };
            app.drafts.has(&path, editor.revision)
        };

        // Saving after a pause is on: that save covers the edit, so nothing is kept.
        edit(&mut app, "two\n", 2 * PAUSE);
        app.keep_drafts(&ctx);
        assert!(app.drafts.is_empty());

        // It is off: the text is kept once the typing has paused, not while it goes on.
        app.config.autosave_ms = 0;
        app.keep_drafts(&ctx);
        assert!(kept(&app));
        edit(&mut app, "three\n", Duration::ZERO);
        app.keep_drafts(&ctx);
        assert!(
            !kept(&app),
            "typing goes on: the new text is not copied yet"
        );
        assert!(
            !app.drafts.is_empty(),
            "and the text of the last pause stays"
        );
        edit(&mut app, "four\n", 2 * PAUSE);
        app.keep_drafts(&ctx);
        assert!(kept(&app));

        // Saved: there is nothing left to lose.
        assert!(app.save_tab(app.active_tab, true));
        app.keep_drafts(&ctx);
        assert!(app.drafts.is_empty());
    }
}
