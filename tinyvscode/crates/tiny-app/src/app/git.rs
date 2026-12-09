//! The repository: its status, diffs, staging, commits and the Source Control list.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use tiny_core::git::{Change, Commit, DiffKind, FileDiff, Status};

use crate::scm::diff::{DiffAction, DiffState};
use crate::scm::panel::ScmRow;
use crate::shell::watch::{Poke, current};

use super::actions::Action;
use super::msg::Msg;
use super::tabs::{SideView, Tab};
use super::{App, COMMITS_SHOWN, Selected};

impl App {
    pub(super) fn on_branches(&mut self, result: Result<Vec<String>>) {
        match result {
            Ok(branches) => self.branches = branches,
            Err(err) => self.fail(err),
        }
    }

    /// Asks the watching thread to read the working tree now.
    pub(super) fn refresh_status(&self) {
        if let Some(poller) = &self.poller {
            // The thread ends only with the window.
            let _ = poller.send(Poke::Now);
        }
    }

    /// Tells the watching thread which diff is open.
    pub(crate) fn watch_selected(&self) {
        if let Some(poller) = &self.poller {
            let _ = poller.send(Poke::Watch(self.selected.clone()));
        }
    }

    pub(super) fn load_diff(&self) {
        if let Some(selected) = self.selected.clone() {
            self.with_repo(move |repo| {
                let diff = repo.diff(&selected.change, selected.kind);
                Msg::Diff(selected, diff)
            });
        }
    }

    /// Takes a fresh status and keeps the open diff pointed at the same path and group. The
    /// watching thread sends that diff right after the status.
    pub(super) fn apply_status(&mut self, status: Status) {
        if status != self.status {
            // Sets, so that thousands of changes are compared in one pass, not pairwise.
            if self.status_seen && !self.own_action {
                let before: HashSet<&Change> = self.status.changes.iter().collect();
                for change in status
                    .changes
                    .iter()
                    .filter(|change| !before.contains(change))
                {
                    self.changed_marks.insert(change.path.clone());
                }
            }
            if !self.changed_marks.is_empty() {
                let changed: HashSet<&Path> = status
                    .changes
                    .iter()
                    .map(|change| change.path.as_path())
                    .collect();
                self.changed_marks
                    .retain(|path| changed.contains(path.as_path()));
            }
            // A hidden tree is brought up to date when it is shown.
            if self.show_sidebar && self.side_view == SideView::Files {
                self.tree.refresh();
            } else {
                self.tree_stale = true;
            }
            if status.head != self.status.head || !self.status_seen {
                self.with_repo(|repo| Msg::Log(repo.log(COMMITS_SHOWN)));
            }
            self.status = status;
            self.rebuild_rows();
            let branch = self.status.branch.clone();
            self.emit_plugin_event(
                "git:status-changed",
                None,
                None,
                serde_json::json!({ "branch": branch }),
            );
            for index in 0..self.plugins.len() {
                if self.plugins[index].wants_status {
                    self.refresh_views(index, false);
                }
            }
        }
        self.own_action = false;
        if !std::mem::replace(&mut self.status_seen, true)
            && let Some((path, staged)) = self.restore_diff.take()
        {
            let kind = if staged {
                DiffKind::Staged
            } else {
                DiffKind::Unstaged
            };
            let wanted = Selected {
                change: Change {
                    path,
                    orig_path: None,
                    index: '.',
                    worktree: '.',
                    conflicted: false,
                },
                kind,
            };
            // The file may have been committed or reverted since; then there is no diff.
            if let Some(selected) = current(&self.status, &wanted) {
                self.actions.push(Action::Select(selected));
            }
        }
        let Some(selected) = &self.selected else {
            return;
        };
        self.selected = current(&self.status, selected);
        if self.selected.is_none() {
            self.diff = None;
            self.tabs.retain(|tab| !matches!(tab, Tab::Diff));
            self.active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
            self.watch_selected();
        }
    }

    pub(super) fn rebuild_rows(&mut self) {
        self.scm_rows = crate::scm::panel::rows(&self.status, self.collapsed, self.commits.len());
    }

    pub(super) fn patch(&mut self, action: DiffAction) {
        let Some(state) = &self.diff else { return };
        let diff = state.diff.clone();
        let (selection, patch_action) = match action {
            DiffAction::Hunk(hunk, patch_action) => {
                return self.mutate("", move |repo| repo.apply_hunk(&diff, hunk, patch_action));
            }
            DiffAction::Lines(patch_action) => (state.selection(), patch_action),
        };
        if let Some(state) = &mut self.diff {
            state.selected.clear();
        }
        self.mutate("", move |repo| {
            repo.apply_lines(&diff, &selection, patch_action)
        });
    }

    pub(super) fn commit(&mut self) {
        if self.restricted {
            return self.notify(
                "Commit is off in restricted mode: trust this folder first",
                true,
            );
        }
        if self.commit_message.trim().is_empty() {
            return self.notify("Write a commit message first", true);
        }
        if self.amend || self.status.staged().next().is_some() {
            self.commit_now(false);
        } else if self.status.unstaged().next().is_some() {
            self.ask_stage_all = true;
        } else {
            self.notify("There is nothing to commit", true);
        }
    }

    /// Commits, staging every change first when `stage_all` is set.
    pub(crate) fn commit_now(&mut self, stage_all: bool) {
        let message = self.commit_message.trim().to_owned();
        let amend = self.amend;
        self.with_repo(move |repo| {
            let staged = if stage_all { repo.stage_all() } else { Ok(()) };
            Msg::Committed(staged.and_then(|()| repo.commit(&message, amend)))
        });
    }

    pub(crate) fn load_last_message(&self) {
        self.with_repo(|repo| Msg::LastMessage(repo.last_commit_message()));
    }

    /// Goes to the next (or previous) hunk of the open diff, then to the next changed file.
    pub(super) fn next_change(&mut self, forward: bool) {
        let on_diff = matches!(self.tabs.get(self.active_tab), Some(Tab::Diff));
        if on_diff
            && let Some(state) = &mut self.diff
            && state.step_hunk(forward)
        {
            return;
        }
        let order: Vec<(DiffKind, &Change)> = self
            .scm_rows
            .iter()
            .filter_map(|row| match *row {
                ScmRow::Change(kind, index) => Some((kind, self.status.changes.get(index)?)),
                ScmRow::Header(..) | ScmRow::Commit(_) => None,
            })
            .collect();
        let at = self.selected.as_ref().and_then(|open| {
            order
                .iter()
                .position(|(kind, change)| *kind == open.kind && change.path == open.change.path)
        });
        let target = match (at, forward) {
            (None, true) => Some(0),
            (None, false) => order.len().checked_sub(1),
            (Some(at), true) => Some(at + 1),
            (Some(at), false) => at.checked_sub(1),
        };
        match target.and_then(|index| order.get(index)) {
            Some((kind, change)) => self.actions.push(Action::Select(Selected {
                change: (*change).clone(),
                kind: *kind,
            })),
            None => self.notify("No more changes in that direction", false),
        }
    }

    #[expect(
        clippy::print_stderr,
        reason = "startup and frame timings are printed only when TINYEDITOR_TIMING asks for them"
    )]
    pub(super) fn on_status(&mut self, result: Result<Status>) {
        if let Some(timing) = &mut self.timing
            && !std::mem::replace(&mut timing.first_status, true)
        {
            eprintln!(
                "tinyeditor: first git status after {} ms",
                timing.started.elapsed().as_millis()
            );
        }
        match result {
            Ok(status) => self.apply_status(status),
            Err(err) => self.fail(err),
        }
        self.note_workspace_ready_if_due();
    }

    /// A diff for the change still selected; an unchanged diff keeps its line selection and
    /// scroll position.
    pub(super) fn on_diff(&mut self, selected: &Selected, result: Result<FileDiff>) {
        if self.selected.as_ref() != Some(selected) {
            return;
        }
        match result {
            Ok(diff) if self.diff.as_ref().is_some_and(|state| state.diff == diff) => {}
            Ok(diff) => {
                let mut state = DiffState::new(diff);
                for (hunk, line) in std::mem::take(&mut self.smoke_lines) {
                    state.toggle(hunk, line);
                }
                self.diff = Some(state);
            }
            Err(err) => self.fail(err),
        }
    }

    pub(super) fn on_done(&mut self, result: Result<String>) {
        match result {
            Ok(text) => self.notify(text, false),
            Err(err) => self.fail(err),
        }
        self.own_action = true;
        self.refresh_status();
    }

    pub(super) fn on_branch_switched(
        &mut self,
        branch: &str,
        notice: &'static str,
        result: Result<()>,
    ) {
        match result {
            Ok(()) => {
                self.notify(notice, false);
                self.emit_plugin_event(
                    "git:branch-switched",
                    None,
                    None,
                    serde_json::json!({ "branch": branch }),
                );
            }
            Err(err) => self.fail(err),
        }
        self.own_action = true;
        self.refresh_status();
    }

    pub(super) fn on_committed(&mut self, result: Result<()>) {
        match result {
            Ok(()) => {
                self.commit_message.clear();
                self.amend = false;
                self.notify("Committed", false);
                self.emit_plugin_event("git:committed", None, None, serde_json::json!({}));
            }
            // The message stays in the box: a hook may have refused the commit.
            Err(err) => self.fail(err),
        }
        self.own_action = true;
        self.refresh_status();
    }

    pub(super) fn on_log(&mut self, result: Result<Vec<Commit>>) {
        // A repository without commits gives an empty list, so an error is one.
        match result {
            Ok(commits) => self.commits = commits,
            Err(err) => self.fail(err),
        }
        self.rebuild_rows();
    }
}
