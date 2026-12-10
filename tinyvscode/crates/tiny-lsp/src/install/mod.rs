//! Installing a catalog server, on a background thread, with progress.
//!
//! [`Installer::start`] runs one recipe and returns a [`Handle`] whose channel carries
//! [`Event`]s: each output line, progress, and finally the launch command or a [`Failure`] with
//! the last lines. After each event is sent the install calls its [`Wake`] callback (the app
//! passes its repaint request), so nothing has to poll. Every program runs with standard input closed, an explicit path found on the
//! installer's search path, the server home as its working folder, and its own process group,
//! so [`Handle::cancel`] stops it and everything it started.
//!
//! Package managers install into the server home (`~/.tinyeditor/servers/<server>/`): npm with
//! `--prefix`, uv with its tool, bin and Python folders there, go with `GOBIN`, cargo with
//! `--root`, gem with `--install-dir`, dotnet with `--tool-path`, Coursier with `--install-dir`.
//! rustup, ghcup and Homebrew manage their own folders ([`Recipe::global`]). Their progress is
//! indeterminate; each output line is an event.
//!
//! A release downloads with `curl` (its size from a first `curl -sIL`, else the lock's) into
//! `<home>/.partial/`, reports a fraction as the file grows, is refused unless its SHA-256
//! matches the catalog (an unpinned asset is never downloaded), unpacks with `gzip`, `unzip` or
//! `tar`, and moves to `<home>/<tag>/` with a [`MARKER`] file recording what was verified.
//! `.partial` is removed on success, failure and cancel. Two installs into one server home at
//! once are the caller's to prevent.

mod files;
mod job;
mod release;
mod step;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use job::Job;

use crate::catalog::{Recipe, ServerEntry, platform_id};
use crate::detect::{command_line, search_path};
use crate::process::kill_group;

/// The completion marker of a release install, inside `<home>/<tag>/`.
pub const MARKER: &str = ".ok";
/// Where downloads and unpacking happen before the install is complete.
pub const PARTIAL: &str = ".partial";
/// How many of the last output lines a failure carries.
pub const TAIL_LINES: usize = 20;
/// Cap on output lines retained in memory per step (`curl -sIL` headers or failure tail).
const MAX_STEP_LINES: usize = 1024;
/// Cap on bytes buffered for one unbroken installer output line before flushing.
const MAX_RAW_LINE_BYTES: usize = 64 << 10;
/// After the installer exits, how long output from processes it left behind is still read.
const AFTER_EXIT: Duration = Duration::from_secs(1);
/// The bound of the toolchain detection that resolves a global install.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);

/// Called after each [`Event`] is sent, from the install's thread: the app's "repaint now".
pub type Wake = Box<dyn Fn() + Send>;

/// What an install reports.
#[derive(Debug)]
pub enum Event {
    /// One line of the installer's output (ANSI colors removed).
    Line(String),
    /// Bytes done of `total`; `total: None` is indeterminate (package managers).
    Progress { done: u64, total: Option<u64> },
    /// The end: the launch command, or why not.
    Done(Result<InstalledCommand, Failure>),
}

/// How to start an installed server.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InstalledCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Environment the server needs (a gem install's `GEM_PATH`).
    pub env: Vec<(String, String)>,
}

impl InstalledCommand {
    /// The launch line for [`crate::Server::start`] (see [`crate::detect::Found::command_line`]).
    pub fn command_line(&self) -> String {
        command_line(&self.program, &self.args, &self.env)
    }
}

/// Why an install did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    /// The last output lines, oldest first (at most [`TAIL_LINES`]).
    pub last_lines: Vec<String>,
    /// The user cancelled it.
    pub cancelled: bool,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        for line in &self.last_lines {
            write!(f, "\n  {line}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Failure {}

fn fail(message: impl Into<String>) -> Failure {
    Failure {
        message: message.into(),
        last_lines: Vec::new(),
        cancelled: false,
    }
}

/// Runs install recipes. The fields are what a test changes; [`Installer::start`] uses this
/// machine's.
#[derive(Debug, Clone)]
pub struct Installer {
    /// Where the recipe's tools are looked up, and the `PATH` they run with.
    pub search_path: OsString,
    /// [`platform_id`].
    pub platform: String,
    /// Release downloads come from `<download_base>/<repo>/releases/download/<tag>/<asset>`.
    pub download_base: String,
}

impl Installer {
    pub fn new(search_path: OsString) -> Self {
        Self {
            search_path,
            platform: platform_id(),
            download_base: "https://github.com".to_owned(),
        }
    }

    /// Starts installing `entry` with `recipe` into `server_home`
    /// ([`ServerEntry::home_in`]), with this process's `PATH` plus the usual tool folders
    /// ([`search_path`]).
    pub fn start(entry: &ServerEntry, recipe: &Recipe, server_home: &Path, wake: Wake) -> Handle {
        let path = search_path(
            std::env::var_os("PATH").as_deref(),
            std::env::home_dir().as_deref(),
        );
        Self::new(path).spawn(entry, recipe, server_home, wake)
    }

    /// Starts the install on a background thread; `wake` is called after each event.
    pub fn spawn(
        &self,
        entry: &ServerEntry,
        recipe: &Recipe,
        server_home: &Path,
        wake: Wake,
    ) -> Handle {
        let (events, receiver) = channel();
        let control = Arc::new(Control::default());
        let mut job = Job {
            installer: self.clone(),
            entry: entry.clone(),
            recipe: recipe.clone(),
            home: server_home.to_path_buf(),
            events,
            wake,
            control: Arc::clone(&control),
            tail: VecDeque::new(),
        };
        std::thread::spawn(move || {
            let result = job.run();
            if result.is_err() {
                let _ = std::fs::remove_dir_all(job.home.join(PARTIAL));
            }
            let result = result.map_err(|mut failure| {
                failure.cancelled |= job.cancelled();
                if failure.last_lines.is_empty() {
                    failure.last_lines = job.tail.iter().cloned().collect();
                }
                failure
            });
            job.emit(Event::Done(result));
        });
        Handle {
            events: receiver,
            control,
        }
    }
}

#[derive(Default)]
struct Control {
    state: Mutex<ControlState>,
}

#[derive(Default)]
struct ControlState {
    cancelled: bool,
    /// The running child, while it is not reaped (so its group id is still ours).
    pid: Option<u32>,
}

/// A running install.
pub struct Handle {
    events: Receiver<Event>,
    control: Arc<Control>,
}

impl Handle {
    /// The install's events; the last one is [`Event::Done`].
    pub fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    /// Stops the install: the running program and its process group are killed, partial files
    /// are removed, and the install ends with a cancelled [`Failure`].
    pub fn cancel(&self) {
        if let Ok(mut state) = self.control.state.lock() {
            state.cancelled = true;
            if let Some(pid) = state.pid {
                kill_group(pid);
            }
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
