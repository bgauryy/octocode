//! One install on its thread: the checks, a package manager's run, and finding the program
//! it installed.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use super::step::Step;
use super::{
    Control, Event, Failure, InstalledCommand, Installer, RESOLVE_TIMEOUT, TAIL_LINES, Wake, fail,
};
use crate::catalog::{Recipe, ServerEntry};
use crate::detect::{FindContext, find_server, which};
use crate::process::{is_executable, join_paths};

pub(super) struct Job {
    pub(super) installer: Installer,
    pub(super) entry: ServerEntry,
    pub(super) recipe: Recipe,
    pub(super) home: PathBuf,
    pub(super) events: Sender<Event>,
    pub(super) wake: Wake,
    pub(super) control: Arc<Control>,
    pub(super) tail: VecDeque<String>,
}

impl Job {
    /// Sends an event and wakes the app. A closed receiver (the window is gone) is fine.
    pub(super) fn emit(&self, event: Event) {
        let _ = self.events.send(event);
        (self.wake)();
    }

    pub(super) fn cancelled(&self) -> bool {
        self.control
            .state
            .lock()
            .map_or(true, |state| state.cancelled)
    }

    pub(super) fn line(&mut self, line: String) {
        if self.tail.len() == TAIL_LINES {
            self.tail.pop_front();
        }
        self.tail.push_back(line.clone());
        self.emit(Event::Line(line));
    }

    pub(super) fn run(&mut self) -> Result<InstalledCommand, Failure> {
        std::fs::create_dir_all(&self.home)
            .map_err(|err| fail(format!("could not create {}: {err}", self.home.display())))?;
        let platform = self.installer.platform.clone();
        self.check_runnable(&platform)?;
        if let Recipe::Release(release) = &self.recipe {
            let release = release.clone();
            return self.release(&release);
        }
        self.emit(Event::Progress {
            done: 0,
            total: None,
        });
        let step = self.package_step()?;
        let tool = step.tool;
        self.step(&step)?;
        self.installed(tool, platform)
    }

    /// The recipe is one the editor runs, here, with every tool it needs on the search path.
    fn check_runnable(&self, platform: &str) -> Result<(), Failure> {
        if !self.recipe.installable() {
            return Err(fail(format!(
                "{} is not installed by the editor",
                self.entry.name
            )));
        }
        if !self.recipe.applies_on(platform) {
            return Err(fail(format!(
                "{} has no {platform} download",
                self.entry.name
            )));
        }
        for tool in self.recipe.tools(platform) {
            if which(tool, &self.installer.search_path).is_none() {
                return Err(fail(format!("`{tool}` is not installed")));
            }
        }
        Ok(())
    }

    /// The package manager's command that installs into the server home.
    fn package_step(&self) -> Result<Step<'static>, Failure> {
        let home = &self.home;
        let path = |sub: &str| home.join(sub).into_os_string();
        let folder = |sub: &str| home.join(sub).to_string_lossy().into_owned();
        Ok(match &self.recipe {
            Recipe::Npm { package, extra, .. } => {
                let mut args: Vec<OsString> = ["install", "--prefix"].map(OsString::from).to_vec();
                args.push(home.clone().into_os_string());
                args.extend(["--no-audit", "--no-fund", package.as_str()].map(OsString::from));
                args.extend(extra.iter().map(OsString::from));
                Step::new("npm", args)
            }
            Recipe::Uv { package, .. } => {
                let mut step = Step::new("uv", ["tool", "install", "--force", package.as_str()]);
                step.env = vec![
                    ("UV_TOOL_DIR".to_owned(), folder("tools")),
                    ("UV_TOOL_BIN_DIR".to_owned(), folder("bin")),
                    ("UV_PYTHON_INSTALL_DIR".to_owned(), folder("python")),
                ];
                step
            }
            Recipe::Go { module, .. } => {
                let mut step = Step::new("go", ["install".to_owned(), format!("{module}@latest")]);
                step.env = vec![("GOBIN".to_owned(), folder("bin"))];
                step
            }
            Recipe::Cargo { package, git, .. } => {
                let mut args = vec![
                    OsString::from("install"),
                    "--root".into(),
                    home.clone().into_os_string(),
                    "--locked".into(),
                ];
                if let Some(git) = git {
                    args.extend(["--git".into(), git.into()]);
                }
                args.push(package.into());
                Step::new("cargo", args)
            }
            Recipe::Gem { package, .. } => Step::new(
                "gem",
                [
                    "install".into(),
                    "--install-dir".into(),
                    home.clone().into_os_string(),
                    "--bindir".into(),
                    path("bin"),
                    "--no-document".into(),
                    package.into(),
                ],
            ),
            Recipe::Dotnet { package, .. } => Step::new(
                "dotnet",
                [
                    "tool".into(),
                    "install".into(),
                    "--tool-path".into(),
                    path("bin"),
                    package.into(),
                ],
            ),
            Recipe::Cs { package, .. } => Step::new(
                "cs",
                [
                    "install".into(),
                    "--install-dir".into(),
                    path("bin"),
                    OsString::from(package),
                ],
            ),
            Recipe::Rustup { component } => {
                Step::new("rustup", ["component", "add", component.as_str()])
            }
            Recipe::Ghcup { package } => Step::new("ghcup", ["install", package.as_str()]),
            Recipe::Brew { formula } => Step::new("brew", ["install", formula.as_str()]),
            // A release is run by `release`; a detection was refused by `check_runnable`.
            Recipe::Release(_) | Recipe::Bundled { .. } => {
                return Err(fail(format!(
                    "{} has no package-manager recipe here",
                    self.entry.name
                )));
            }
        })
    }

    /// The program `tool` installed: in the server home, or for a global install beside the
    /// tool (Homebrew's and ghcup's bin folders), on the search path, or where the toolchain
    /// says.
    fn installed(&self, tool: &str, platform: String) -> Result<InstalledCommand, Failure> {
        let home = &self.home;
        let program = self.entry.program().to_owned();
        if let Some(path) = self.recipe.installed_program(&program, home, &platform) {
            if !is_executable(&path) {
                return Err(fail(format!(
                    "`{tool}` finished, but {} is not there",
                    path.display()
                )));
            }
            return Ok(InstalledCommand {
                program: path,
                args: self.entry.args(),
                env: self.recipe.launch_env(home),
            });
        }
        let tool_dir = which(tool, &self.installer.search_path)
            .and_then(|path| path.parent().map(Path::to_path_buf));
        let search = join_paths(
            tool_dir
                .into_iter()
                .chain(std::env::split_paths(&self.installer.search_path)),
        );
        let mut ctx = FindContext::new(home.join("unused-servers-dir"), search);
        ctx.platform = platform;
        ctx.detect_timeout = RESOLVE_TIMEOUT;
        let found = find_server(&self.entry, &ctx)
            .ok_or_else(|| fail(format!("`{tool}` finished, but `{program}` was not found")))?;
        Ok(InstalledCommand {
            program: found.path,
            args: found.args,
            env: found.env,
        })
    }
}
