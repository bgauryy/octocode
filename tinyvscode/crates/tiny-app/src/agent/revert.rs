//! An agent changeset's **Review** and **Revert**. Snapshot reads (inline or spilled), disk
//! reads and writes run on a worker; the UI thread only opens the review tab, reloads clean
//! tabs and reports what was kept.
//!
//! Revert never overwrites work the agent did not write: a file with unsaved edits in a tab,
//! or whose content differs from the revision the agent last wrote, is kept as it is and stays
//! in the changeset, so a later Revert can still restore it.

use std::path::PathBuf;

use tiny_agent::window::file_revision;

use super::changeset::OriginalFile;
use crate::app::{App, Msg, Tab};
use crate::scm::diff::multi_buffer::{MultiBufferReview, ReviewFileEntry};

const KEPT_UNSAVED: &str = "unsaved edits";
const KEPT_CHANGED: &str = "changed since the agent's edit";
const KEPT_NO_SNAPSHOT: &str = "its original could not be read";
const KEPT_WRITE_FAILED: &str = "it could not be written";

/// What a worker finished for one agent's changeset.
pub(crate) enum ChangesetWork {
    /// The files to show before and after, side by side.
    Review {
        client: String,
        entries: Vec<ReviewFileEntry>,
    },
    /// The same, for the review inside the Agent panel.
    InlineReview {
        client: String,
        entries: Vec<ReviewFileEntry>,
    },
    /// What Revert did.
    Reverted {
        client: String,
        outcome: RevertOutcome,
    },
}

/// The result of one Revert.
#[derive(Default)]
pub(crate) struct RevertOutcome {
    /// Restored files, and whether restoring removed a file the agent created.
    restored: Vec<(PathBuf, bool)>,
    /// Files left as they are, with the reason; they go back into the changeset.
    kept: Vec<(OriginalFile, &'static str)>,
}

impl App {
    /// Opens the multi-file review of `client`'s changes once a worker has read them.
    pub(crate) fn open_agent_multi_review(&mut self, client: &str) {
        let Some(cs) = self.agent.changesets.peek_client(client) else {
            return;
        };
        let client = client.to_owned();
        self.spawn(move || {
            let entries = cs.files.into_iter().map(review_entry).collect();
            Msg::AgentChangeset(Box::new(ChangesetWork::Review { client, entries }))
        });
    }

    /// Restores the files `client` changed, on a worker; tabs with unsaved edits are kept.
    pub(crate) fn revert_agent_changeset(&mut self, client: &str) {
        let Some(cs) = self.agent.changesets.take_client(client) else {
            return;
        };
        if self
            .agent
            .acp
            .inline_review
            .as_ref()
            .is_some_and(|r| r.client == client)
        {
            self.agent.acp.inline_review = None;
        }
        let unsaved: Vec<PathBuf> = self
            .tabs
            .iter()
            .filter_map(|tab| match tab {
                Tab::Editor(ed) if ed.dirty => Some(ed.path.clone()),
                _ => None,
            })
            .collect();
        let client = client.to_owned();
        self.spawn(move || {
            let outcome = revert_files(cs.files, &unsaved);
            Msg::AgentChangeset(Box::new(ChangesetWork::Reverted { client, outcome }))
        });
    }

    /// Takes a worker's Review or Revert result.
    pub(crate) fn on_changeset_work(&mut self, work: ChangesetWork) {
        match work {
            ChangesetWork::Review { client, entries } => self.open_tab(Tab::MultiReview(Box::new(
                MultiBufferReview::new(client, entries),
            ))),
            ChangesetWork::InlineReview { client, entries } => {
                self.agent.acp.inline_review = Some(MultiBufferReview::new(client, entries));
            }
            ChangesetWork::Reverted { client, outcome } => self.on_reverted(&client, outcome),
        }
    }

    fn on_reverted(&mut self, client: &str, outcome: RevertOutcome) {
        for (full, removed) in &outcome.restored {
            if *removed {
                self.tabs
                    .retain(|t| !matches!(t, Tab::Editor(ed) if ed.path == *full && !ed.dirty));
            } else if let Some(ed) = crate::app::editor_mut(&mut self.tabs, full) {
                ed.reload_if_changed();
            }
        }
        if self.active_tab >= self.tabs.len() && !self.tabs.is_empty() {
            self.active_tab = self.tabs.len() - 1;
        }
        let kept: Vec<String> = outcome
            .kept
            .iter()
            .map(|(file, why)| format!("{} ({why})", file.root_rel.display()))
            .collect();
        let restored = outcome.restored.len();
        self.agent.changesets.put_back(
            client,
            outcome.kept.into_iter().map(|(file, _)| file).collect(),
        );
        self.files_changed();
        if kept.is_empty() {
            self.notify(
                format!("Reverted {restored} file(s) touched by {client}"),
                false,
            );
        } else {
            self.notify(
                format!(
                    "Reverted {restored} file(s) touched by {client}; kept {}",
                    kept.join(", ")
                ),
                true,
            );
        }
    }
}

/// One file's text before the agent's first edit and as it is now.
pub(super) fn review_entry(file: OriginalFile) -> ReviewFileEntry {
    let before_text = file.read_before_text().unwrap_or_default();
    let after_text = std::fs::read_to_string(&file.full).unwrap_or_default();
    ReviewFileEntry {
        rel_path: file.root_rel.to_string_lossy().into_owned(),
        root: file.root,
        full_path: file.full,
        before_text,
        after_text,
        collapsed: false,
    }
}

/// Restores `files`, newest first, keeping the ones in `unsaved` and any that changed after the
/// agent wrote them.
fn revert_files(files: Vec<OriginalFile>, unsaved: &[PathBuf]) -> RevertOutcome {
    let mut outcome = RevertOutcome::default();
    for file in files.into_iter().rev() {
        let result = if unsaved.contains(&file.full) {
            Err(KEPT_UNSAVED)
        } else {
            revert_one(&file)
        };
        match result {
            Ok(removed) => outcome.restored.push((file.full.clone(), removed)),
            Err(why) => outcome.kept.push((file, why)),
        }
    }
    outcome
}

/// Restores one file; `Ok(true)` when it was a file the agent created and is now removed.
fn revert_one(file: &OriginalFile) -> Result<bool, &'static str> {
    if let Some(after) = &file.after {
        let now = std::fs::read(&file.full).ok();
        if now.as_deref().map(file_revision).as_deref() != Some(after.as_str()) {
            return Err(KEPT_CHANGED);
        }
    }
    if file.before.is_some() {
        let original = file.read_before_text().ok_or(KEPT_NO_SNAPSHOT)?;
        crate::editor::fileops::write_file(&file.root, &file.root_rel, original.as_bytes())
            .map_err(|_| KEPT_WRITE_FAILED)?;
        return Ok(false);
    }
    let full = crate::editor::fileops::confined(&file.root, &file.root_rel)
        .map_err(|_| KEPT_WRITE_FAILED)?;
    std::fs::remove_file(full).map_err(|_| KEPT_WRITE_FAILED)?;
    Ok(true)
}

#[cfg(test)]
pub(super) mod tests;
