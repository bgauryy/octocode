//! Tests of the window's language servers, against `recorder.py`: a server that writes what
//! it is told to a log, one line per message, prefixed by its process id and a tag.

mod diagnostics;
mod processes;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

use crate::app::App;
use crate::app::tabs::Tab;

const RECORDER: &str = include_str!("recorder.py");

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|program| {
        Command::new(program)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// A trusted scratch folder, a home, the recorder and its log.
struct Lab {
    _dir: TempDir,
    root: PathBuf,
    home: PathBuf,
    log: PathBuf,
    script: PathBuf,
    python: &'static str,
}

/// `None` (with a note) when there is no python to play the server.
fn lab() -> Option<Lab> {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return None;
    };
    let dir = TempDir::new().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (root, home) = (base.join("ws"), base.join("home"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let script = base.join("recorder.py");
    std::fs::write(&script, RECORDER).unwrap();
    std::fs::write(root.join("def.ts"), "export const x = 1;\n").unwrap();
    Some(Lab {
        _dir: dir,
        root,
        home,
        log: base.join("log"),
        script,
        python,
    })
}

impl Lab {
    /// The recorder's command line; `tag` marks its lines (and makes another identity).
    fn command(&self, tag: &str) -> String {
        tiny_core::lsp::join_command(&[
            self.python.to_owned(),
            self.script.display().to_string(),
            self.log.display().to_string(),
            tag.to_owned(),
        ])
    }

    /// A trusted window on the folder with `[lsp]` set to `servers`.
    fn app(&self, servers: &[(&str, String)]) -> App {
        let mut app = App::for_test(self.home.clone(), self.root.clone(), true);
        app.config.agent.mcp = false;
        app.config.lsp = servers
            .iter()
            .map(|(key, command)| ((*key).to_owned(), command.clone()))
            .collect();
        app
    }

    /// Writes `name` and opens it in a tab.
    fn open(&self, app: &mut App, name: &str, text: &str) -> PathBuf {
        let path = self.root.join(name);
        std::fs::write(&path, text).unwrap();
        app.open_file_at(&path, None, true);
        path
    }

    /// The log's lines as words: pid, tag, event, details.
    fn records(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(|line| line.split(' ').map(str::to_owned).collect())
            .collect()
    }

    /// The records of one event, as (pid, tag, the rest).
    fn events(&self, event: &str) -> Vec<(String, String, Vec<String>)> {
        self.records()
            .into_iter()
            .filter(|words| words.get(2).is_some_and(|got| got == event))
            .map(|words| (words[0].clone(), words[1].clone(), words[3..].to_vec()))
            .collect()
    }

    /// How many `event` records name the file `name`.
    fn count(&self, event: &str, name: &str) -> usize {
        self.events(event)
            .iter()
            .filter(|(_, _, rest)| {
                rest.first()
                    .is_some_and(|uri| uri.ends_with(&format!("/{name}")))
            })
            .count()
    }
}

/// Takes the window's messages until `done` holds; panics after 20 s (a server start may take
/// that long under load).
fn pump(app: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        app.receive();
        if done(app) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The index of the editor tab of `path`.
fn tab_of(app: &App, path: &Path) -> usize {
    app.tabs
        .iter()
        .position(|tab| matches!(tab, Tab::Editor(editor) if editor.path == path))
        .unwrap()
}
