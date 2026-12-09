//! Git for the Source Control view: status, diffs, and staging of files, hunks and lines.
//!
//! Everything runs the `git` command line, the same way VS Code does, so behavior (hooks,
//! config, ignore rules, line endings) is git's own and the binary carries no git library.
//!
//! Modules:
//! - `status`: `git status` parsing and the two change groups ([`DiffKind`]);
//! - `diff`: unified diff parsing and partial patches;
//! - `repo`: the [`Repo`] handle, restricted mode, and every git command
//!   (staging, history, branches and sync, stash).
#![forbid(unsafe_code)]

mod diff;
mod repo;
pub mod sandbox;
mod status;

pub use diff::{DiffLine, FileDiff, Hunk, LineKind, parse_diff};
pub use repo::{Commit, LineBlame, PatchAction, Repo, SyncVerb};
pub use sandbox::{AgentSandbox, MAX_SANDBOXES_PER_REPO};
pub use status::{Change, DiffKind, Status, parse_status};
