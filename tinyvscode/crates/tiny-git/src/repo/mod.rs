//! The working tree handle: discovery, trust, and the one place a git command is built.

mod blame;
mod branches;
mod history;
pub(crate) mod process;
mod staging;
mod stash;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, bail};

use crate::status::{Status, parse_status};

pub use blame::LineBlame;
pub use branches::SyncVerb;
pub use history::Commit;
pub use staging::PatchAction;

/// A git working tree.
///
/// A repository can be opened *restricted*, for a folder the user has not trusted: git is
/// then told not to run the programs the folder's own configuration names. The file-system
/// monitor (`core.fsmonitor`, run by `git status`), hooks and signature checks are switched
/// off, text converters are not used, a folder that configures content filters is not read at all
/// (git has no switch to skip a filter), and commit and sync are refused because they run
/// signing programs, credential helpers and remote commands. Clones share the setting.
#[derive(Debug, Clone)]
pub struct Repo {
    root: PathBuf,
    restricted: Arc<AtomicBool>,
    /// The `filter.*` programs of the repository's own configuration, populated lazily only
    /// when a restricted command checks them.
    filters: Arc<OnceLock<Vec<String>>>,
}

impl Repo {
    /// Finds the working tree that contains `path`, trusted or restricted. Finding it runs
    /// nothing from the folder.
    pub fn discover_as(path: &Path, restricted: bool) -> Result<Self> {
        let root = if let Some(fast) = discover_standard_toplevel(path) {
            fast
        } else {
            let mut cmd = Command::new("git");
            cmd.arg("-C")
                .arg(path)
                .args(["rev-parse", "--show-toplevel"])
                .env("GIT_TERMINAL_PROMPT", "0");
            let out = process::run_command_bounded(cmd, None, process::LOCAL_GIT_TIMEOUT)
                .context("could not run git; is it installed?")?;
            if !out.status.success() {
                bail!("{} is not inside a git repository", path.display());
            }
            PathBuf::from(String::from_utf8_lossy(&out.stdout).trim_end())
        };
        Ok(Self {
            root,
            restricted: Arc::new(AtomicBool::new(restricted)),
            filters: Arc::new(OnceLock::new()),
        })
    }

    pub fn is_restricted(&self) -> bool {
        self.restricted.load(Ordering::Relaxed)
    }

    /// Trusts or restricts the repository, for this value and all its clones.
    pub fn set_restricted(&self, restricted: bool) {
        self.restricted.store(restricted, Ordering::Relaxed);
    }

    /// Refuses, while restricted, a command that would run the folder's programs.
    fn trusted_only(&self, what: &str) -> Result<()> {
        if self.is_restricted() {
            bail!("{what} is off in restricted mode: trust this folder first");
        }
        Ok(())
    }

    /// A git command for reading or changing the working tree. Refused while restricted in a
    /// repository that configures content filters, which git would run on the files.
    fn checked(&self) -> Result<Command> {
        if self.is_restricted() {
            let filters = self.filters.get_or_init(|| configured_filters(&self.root));
            if !filters.is_empty() {
                bail!(
                    "this folder's git configuration runs filter programs ({}); trust the folder to \
                     see its changes",
                    filters.join(", ")
                );
            }
        }
        Ok(self.command())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new("git");
        cmd.current_dir(&self.root)
            // Quoting off: paths arrive as written, not C-escaped.
            .args(["-c", "core.quotepath=off"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("LC_ALL", "C")
            .stdin(Stdio::null());
        if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        if self.is_restricted() {
            // No file-system monitor, no hooks, and no signature check, which `git log` would
            // hand to the program `gpg.program` names.
            cmd.args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "log.showSignature=false",
            ]);
        }
        cmd
    }

    /// Branch, upstream distance and every changed path.
    pub fn status(&self) -> Result<Status> {
        let mut cmd = self.checked()?;
        // A status refresh must not take the index lock away from a running git command.
        cmd.env("GIT_OPTIONAL_LOCKS", "0").args([
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ]);
        let out = process::run_command_bounded(cmd, None, process::LOCAL_GIT_TIMEOUT)?;
        process::check(&out, &[0])?;
        Ok(parse_status(&out.stdout))
    }

    /// Every tracked or untracked-but-not-ignored file, for quick open (capped at `200,000`
    /// paths to match `tiny_search::MAX_WALKED_FILES` on million-file monorepos).
    pub fn files(&self) -> Result<Vec<PathBuf>> {
        const MAX_REPO_FILES: usize = 200_000;
        let out = self.run([
            "ls-files",
            "-z",
            "--deduplicate",
            "--cached",
            "--others",
            "--exclude-standard",
        ])?;
        Ok(out
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .take(MAX_REPO_FILES)
            .map(|p| {
                std::str::from_utf8(p).map_or_else(
                    |_| PathBuf::from(String::from_utf8_lossy(p).into_owned()),
                    PathBuf::from,
                )
            })
            .collect())
    }

    pub(crate) fn has_head(&self) -> bool {
        let mut cmd = self.command();
        cmd.args(["rev-parse", "--verify", "-q", "HEAD"]);
        process::run_command_bounded(cmd, None, process::LOCAL_GIT_TIMEOUT)
            .is_ok_and(|out| out.status.success())
    }
}

/// Fast-path working-tree discovery for standard `.git/` directories when no environment
/// overrides redirect git's repository or ceiling search. Linked worktrees, submodules, bare
/// repositories, paths inside `.git/`, and non-repositories return `None` and fall back to `git`.
fn discover_standard_toplevel(path: &Path) -> Option<PathBuf> {
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    ] {
        if std::env::var_os(var).is_some() {
            return None;
        }
    }
    let canon = path.canonicalize().ok()?;
    let start = if canon.is_dir() {
        canon.as_path()
    } else {
        canon.parent()?
    };
    if start.components().any(|c| c.as_os_str() == ".git") {
        return None;
    }
    #[cfg(unix)]
    let start_dev = std::os::unix::fs::MetadataExt::dev(&std::fs::metadata(start).ok()?);
    for dir in start.ancestors() {
        #[cfg(unix)]
        if !std::fs::metadata(dir)
            .is_ok_and(|m| std::os::unix::fs::MetadataExt::dev(&m) == start_dev)
        {
            break;
        }
        let dot_git = dir.join(".git");
        if dot_git.is_dir() && dot_git.join("HEAD").is_file() && dot_git.join("objects").is_dir() {
            return Some(dir.to_path_buf());
        }
        if dot_git.exists() {
            break;
        }
    }
    None
}

/// The filters the folder's own configuration defines: in `.git/config` and, with
/// `extensions.worktreeConfig`, in the per-worktree file. Listing configuration only reads
/// files; `--includes` follows `include.path`.
fn configured_filters(root: &Path) -> Vec<String> {
    let mut filters = Vec::new();
    for scope in ["--local", "--worktree"] {
        let mut cmd = Command::new("git");
        cmd.current_dir(root)
            .args(["config", scope, "--includes", "--name-only", "--list"])
            .env("GIT_TERMINAL_PROMPT", "0");
        let listed = process::run_command_bounded(cmd, None, process::LOCAL_GIT_TIMEOUT);
        if let Ok(out) = listed {
            for key in String::from_utf8_lossy(&out.stdout).lines() {
                if key.starts_with("filter.") && !filters.iter().any(|known| known == key) {
                    filters.push(key.to_owned());
                }
            }
        }
    }
    filters
}
