//! Behavior tests cross the action/message boundary and assert user-visible outcomes.
mod files;
mod input;
mod search;
use super::{Action, App};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Flow {
    app: App,
    _scratch: tempfile::TempDir,
}
impl Flow {
    fn new() -> Self {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-behavior");
        std::fs::create_dir_all(&base).unwrap();
        let scratch = tempfile::tempdir_in(base).unwrap();
        let home = scratch.path().join("home");
        let root = scratch.path().join("workspace");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(home.join("config.toml"), "autosave_ms = 0\n").unwrap();
        let app = App::for_test(home, root.clone(), true);
        assert_eq!(app.root, root.canonicalize().unwrap());
        Self {
            app,
            _scratch: scratch,
        }
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.app.root.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
    fn act(&mut self, action: Action) {
        self.app.actions.push(action);
        self.app.run_actions();
    }
    fn until(&mut self, reason: &str, done: impl Fn(&App) -> bool) {
        // A deadlock bound, not a speed assertion. No sleeps or guessed frame counts.
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(&self.app) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let message =
                self.app.rx.recv_timeout(remaining).unwrap_or_else(|error| {
                    panic!("{reason}: {error}; {}", self.app.smoke_state())
                });
            self.app.take(message);
            self.app.run_actions();
        }
    }
    fn open(&mut self, path: &Path) {
        self.act(Action::OpenFile(path.to_owned()));
        self.until("source editor opens", |app| {
            super::editor_ref(&app.tabs, path).is_some()
        });
    }
    fn text(&self, path: &Path) -> &str {
        &super::editor_ref(&self.app.tabs, path).unwrap().text
    }
    fn edit(&mut self, path: &Path, text: &str) {
        let editor = super::editor_mut(&mut self.app.tabs, path).unwrap();
        text.clone_into(&mut editor.text);
        editor.changed(Instant::now());
    }
    fn save(&mut self, path: &Path) {
        self.act(Action::Save);
        self.until("save acknowledged", |app| {
            super::editor_ref(&app.tabs, path).is_some_and(|editor| !editor.dirty)
        });
    }
}
