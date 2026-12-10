//! Streaming replacement: one candidate at a time, acknowledged by the UI before writing.
use super::{Candidate, Decision, Origin, Outcome, Snapshot};
use crate::app::Msg;
use crate::editor::files::{MAX_EDITOR_BYTES, MAX_EDITOR_BYTES_USIZE};
use anyhow::{Result, bail, ensure};
use eframe::egui::Context;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, Sender},
};
use tiny_core::search::Query;

pub(super) struct Work {
    pub roots: Vec<(PathBuf, bool)>,
    pub snapshots: BTreeMap<PathBuf, Snapshot>,
    pub query: Query,
    pub replacement: String,
    pub token: Arc<AtomicBool>,
    pub decisions: Receiver<Decision>,
    pub tx: Sender<Msg>,
    pub ctx: Context,
}
impl Work {
    pub fn run(self) {
        let mut outcome = Outcome::default();
        // Validate the pattern before the first write, even in an empty workspace.
        let result = tiny_core::search::replace_all_text(
            "",
            &self.query,
            &self.replacement,
            MAX_EDITOR_BYTES_USIZE,
        )
        .and_then(|_| self.walk(&mut outcome));
        if let Err(error) = result
            && !self.token.load(Ordering::Acquire)
        {
            outcome.errors.push(error.to_string());
        }
        outcome.cancelled = self.token.load(Ordering::Acquire);
        let _ = self.tx.send(Msg::Replaced {
            token: self.token,
            outcome,
        });
        self.ctx.request_repaint();
    }
    fn walk(&self, outcome: &mut Outcome) -> Result<()> {
        for (root, restricted) in &self.roots {
            if *restricted {
                outcome.errors.push(format!(
                    "{}: restricted root was not edited",
                    root.display()
                ));
                continue;
            }
            tiny_core::search::visit_files(root, &self.query.exclude_globs, |rel| {
                ensure!(!self.token.load(Ordering::Acquire), "Replacement cancelled");
                let full = root.join(rel);
                // A nested root owns its files, including when that root is restricted.
                let owner = self
                    .roots
                    .iter()
                    .filter(|(p, _)| full.starts_with(p))
                    .max_by_key(|(p, _)| p.components().count());
                if owner.is_none_or(|(p, _)| p != root) {
                    return Ok(());
                }
                if let Err(error) = self.file(root, &full, outcome)
                    && !self.token.load(Ordering::Acquire)
                {
                    outcome
                        .errors
                        .push(format!("{}: {error:#}", full.display()));
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    fn file(&self, root: &Path, path: &Path, outcome: &mut Outcome) -> Result<()> {
        check_path(root, path)?;
        let (original, origin) = if let Some(snapshot) = self.snapshots.get(path) {
            (
                snapshot.text.clone(),
                Origin::Editor {
                    id: snapshot.id,
                    revision: snapshot.revision,
                },
            )
        } else {
            let bytes = read_bounded(path)?;
            let Ok(text) = String::from_utf8(bytes) else {
                outcome.skipped += 1;
                return Ok(());
            };
            if text.contains('\0') {
                outcome.skipped += 1;
                return Ok(());
            }
            (text, Origin::Disk)
        };
        let (updated, hits) = tiny_core::search::replace_all_text(
            &original,
            &self.query,
            &self.replacement,
            MAX_EDITOR_BYTES_USIZE,
        )?;
        if hits == 0 || original == updated {
            return Ok(());
        }
        ensure!(!self.token.load(Ordering::Acquire), "Replacement cancelled");
        let candidate = Candidate {
            token: Arc::clone(&self.token),
            path: path.to_owned(),
            original: original.clone(),
            updated: updated.clone(),
            origin,
        };
        self.tx
            .send(Msg::ReplaceCandidate(Box::new(candidate)))
            .map_err(|_| anyhow::anyhow!("Editor closed"))?;
        self.ctx.request_repaint();
        match self.decisions.recv()? {
            Decision::Applied => {
                outcome.hits += hits;
                outcome.buffers += 1;
            }
            Decision::Write => {
                tiny_core::fs::save::write_file_checked(path, updated.as_bytes(), || {
                    ensure!(!self.token.load(Ordering::Acquire), "Replacement cancelled");
                    check_path(root, path)?;
                    ensure!(
                        read_bounded(path)? == original.as_bytes(),
                        "File changed while replacement was being prepared"
                    );
                    Ok(())
                })?;
                outcome.hits += hits;
                outcome.saved += 1;
            }
            Decision::Refused(reason) => bail!("{reason}"),
            Decision::Cancel => {
                self.token.store(true, Ordering::Release);
                bail!("Replacement cancelled");
            }
        }
        Ok(())
    }
}
fn read_bounded(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_EDITOR_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_EDITOR_BYTES,
        "File exceeds the editable-text size limit"
    );
    Ok(bytes)
}
fn check_path(root: &Path, path: &Path) -> Result<()> {
    tiny_core::fs::confined(root, path.strip_prefix(root)?)?;
    ensure!(
        std::fs::symlink_metadata(path)?.file_type().is_file(),
        "Source is no longer a regular file"
    );
    Ok(())
}
