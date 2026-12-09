//! Workspace **Replace All**: open tabs change in memory on the UI thread; closed files are
//! read, replaced and written on a worker, which reports one tally when it is done.

use std::path::PathBuf;
use std::time::Instant;

use tiny_core::search::Query;

use crate::editor::fileops::confined;

use super::super::App;
use super::super::msg::Msg;

/// What one Replace All did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReplaceTally {
    pub hits: usize,
    pub saved: usize,
    /// Open tabs that changed but could not be saved, so they stay unsaved.
    pub unsaved: usize,
    pub failed: usize,
}

impl ReplaceTally {
    fn add(&mut self, other: Self) {
        self.hits += other.hits;
        self.saved += other.saved;
        self.unsaved += other.unsaved;
        self.failed += other.failed;
    }
}

impl App {
    pub(in crate::app) fn replace_in_files(&mut self) {
        if self.restricted {
            self.notify("Trust this folder before running Replace in Files", true);
            return;
        }
        let query = self.search.effective_query();
        if query.text.is_empty() {
            return;
        }
        let replacement = self.search.replace_text.clone();
        let rel_paths = self.search.matched_paths();
        if rel_paths.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut tally = ReplaceTally::default();
        let mut closed = Vec::new();
        for rel in rel_paths {
            let full = self.resolve_workspace_path(&rel);
            let Some((root, restricted)) = self.owning_root(&full) else {
                continue;
            };
            if restricted {
                tally.failed += 1;
                continue;
            }
            let Ok(safe_path) = confined(root, full.strip_prefix(root).unwrap_or(&full)) else {
                continue;
            };
            let open = super::super::tabs::editor_mut(&mut self.tabs, &safe_path);
            let Some(ed) = open else {
                closed.push(safe_path);
                continue;
            };
            if let Ok((replaced, count)) =
                tiny_core::search::replace_all_text(&ed.text, &query, &replacement)
                && count > 0
            {
                if crate::editor::files::would_exceed_editor_cap(0, 0, replaced.len()) {
                    tally.failed += 1;
                    continue;
                }
                ed.text = replaced;
                ed.changed(now);
                tally.hits += count;
                if ed.save(false).is_ok() {
                    tally.saved += 1;
                } else {
                    tally.unsaved += 1;
                }
            }
        }
        self.spawn(move || {
            tally.add(replace_on_disk(&closed, &query, &replacement));
            Msg::Replaced(tally)
        });
    }

    /// Reports a finished Replace All and searches again, so the results show what is left.
    pub(in crate::app) fn on_replaced(&mut self, tally: ReplaceTally) {
        let ReplaceTally {
            hits,
            saved,
            unsaved,
            failed,
        } = tally;
        let msg = if unsaved == 0 && failed == 0 {
            format!("Replaced {hits} occurrences across {saved} saved files")
        } else {
            format!(
                "Replaced {hits} occurrences: {saved} saved, {unsaved} unsaved tab(s), {failed} failed"
            )
        };
        self.notify(msg, unsaved > 0 || failed > 0);
        self.start_workspace_search();
    }
}

/// Replaces every match in `files`, which no tab has open, writing each changed file once.
fn replace_on_disk(files: &[PathBuf], query: &Query, replacement: &str) -> ReplaceTally {
    let mut tally = ReplaceTally::default();
    for path in files {
        let Ok(src) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok((replaced, count)) = tiny_core::search::replace_all_text(&src, query, replacement)
        else {
            continue;
        };
        if count == 0 {
            continue;
        }
        if crate::editor::files::write_file(path, replaced.as_bytes()).is_ok() {
            tally.hits += count;
            tally.saved += 1;
        } else {
            tally.failed += 1;
        }
    }
    tally
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_files_are_replaced_once_each_and_unmatched_ones_stay_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "old old\n").unwrap();
        std::fs::write(&b, "nothing here\n").unwrap();
        let query = Query {
            text: "old".into(),
            ..Query::default()
        };
        let tally = replace_on_disk(&[a.clone(), b.clone()], &query, "new");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "new new\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "nothing here\n");
        assert_eq!(
            tally,
            ReplaceTally {
                hits: 2,
                saved: 1,
                unsaved: 0,
                failed: 0
            }
        );
    }
}
