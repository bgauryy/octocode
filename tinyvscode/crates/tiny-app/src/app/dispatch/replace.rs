//! Replace All walks the complete query scope, independently of displayed result pages.
#[cfg(test)]
mod tests;
mod worker;
use super::super::{
    App,
    tabs::{self, Tab},
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Sender, channel},
};
use std::time::Instant;

#[derive(Debug)]
pub(crate) struct Run {
    token: Arc<AtomicBool>,
    decisions: Sender<Decision>,
}
impl Run {
    pub(crate) fn cancel(&self) {
        self.token.store(true, Ordering::Release);
        let _ = self.decisions.send(Decision::Cancel);
    }
}
impl Drop for Run {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(crate) enum Decision {
    Applied,
    Write,
    Refused(String),
    Cancel,
}
#[derive(Clone, Copy)]
pub(crate) enum Origin {
    Disk,
    Editor { id: u64, revision: u64 },
}
pub(crate) struct Candidate {
    pub token: Arc<AtomicBool>,
    pub path: PathBuf,
    pub original: String,
    pub updated: String,
    pub origin: Origin,
}
pub(super) struct Snapshot {
    id: u64,
    revision: u64,
    text: String,
}
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    hits: usize,
    buffers: usize,
    saved: usize,
    skipped: usize,
    cancelled: bool,
    errors: Vec<String>,
}
impl App {
    pub(in crate::app) fn replace_in_files(&mut self) {
        if self.ui_state.replacement.is_some() {
            self.notify("Replace All is already running", false);
            return;
        }
        let mut query = self.search.effective_query();
        query
            .exclude_globs
            .extend(self.config.exclude_globs.clone());
        if query.text.is_empty() {
            return;
        }
        let roots: Vec<_> = self
            .all_workspace_roots()
            .into_iter()
            .map(|(p, _, r)| (p, r))
            .collect();
        if !roots.iter().any(|(_, restricted)| !restricted) {
            self.notify("Trust a workspace folder before running Replace All", true);
            return;
        }
        let snapshots: BTreeMap<_, _> = self
            .tabs
            .iter()
            .filter_map(|tab| match tab {
                Tab::Editor(ed) => Some((
                    ed.path.clone(),
                    Snapshot {
                        id: ed.id,
                        revision: ed.revision,
                        text: ed.text.clone(),
                    },
                )),
                _ => None,
            })
            .collect();
        let token = Arc::new(AtomicBool::new(false));
        let (decisions, receiver) = channel();
        self.ui_state.replacement = Some(Run {
            token: Arc::clone(&token),
            decisions,
        });
        let work = worker::Work {
            roots,
            snapshots,
            query,
            replacement: self.search.replace_text.clone(),
            token,
            decisions: receiver,
            tx: self.tx.clone(),
            ctx: self.ctx.clone(),
        };
        std::thread::spawn(move || work.run());
    }
    pub(in crate::app) fn on_replace_candidate(&mut self, candidate: &Candidate) {
        let Some(run) = &self.ui_state.replacement else {
            return;
        };
        if !Arc::ptr_eq(&run.token, &candidate.token) {
            return;
        }
        let decision = if run.token.load(Ordering::Acquire) {
            Decision::Cancel
        } else if self
            .owning_root(&candidate.path)
            .is_none_or(|(_, restricted)| restricted)
        {
            Decision::Refused("Workspace ownership or trust changed".into())
        } else {
            apply_candidate(&mut self.tabs, candidate)
        };
        let _ = run.decisions.send(decision);
    }
    pub(in crate::app) fn on_replaced(&mut self, token: &Arc<AtomicBool>, outcome: &Outcome) {
        if self
            .ui_state
            .replacement
            .as_ref()
            .is_none_or(|run| !Arc::ptr_eq(&run.token, token))
        {
            return;
        }
        self.ui_state.replacement = None;
        let status = if outcome.cancelled {
            "Cancelled; applied"
        } else {
            "Replaced"
        };
        let summary = format!(
            "{status} {} occurrences: {} open buffers, {} saved files, {} unsupported files skipped, {} failures",
            outcome.hits,
            outcome.buffers,
            outcome.saved,
            outcome.skipped,
            outcome.errors.len()
        );
        if !outcome.errors.is_empty() {
            self.open_tab(Tab::Output {
                title: "Replace All report".into(),
                text: format!("{summary}\n\n{}", outcome.errors.join("\n")),
            });
        }
        self.notify(summary, !outcome.errors.is_empty());
        self.start_workspace_search();
    }
}
fn apply_candidate(tabs: &mut [Tab], candidate: &Candidate) -> Decision {
    let Some(editor) = tabs::editor_mut(tabs, &candidate.path) else {
        return match candidate.origin {
            Origin::Disk => Decision::Write,
            Origin::Editor { .. } => Decision::Refused("Source editor was closed".into()),
        };
    };
    if editor.text != candidate.original
        || matches!(candidate.origin, Origin::Editor { id, revision } if editor.id != id || editor.revision != revision)
    {
        return Decision::Refused("Source editor changed; newer edits were preserved".into());
    }
    editor.text.clone_from(&candidate.updated);
    editor.changed(Instant::now());
    Decision::Applied
}
