//! When a scan is too broad for one snapshot, and what to ingest instead.
use super::super::build_scope::BuildScope;
use super::super::limits::{Limits, ProcessBuildCharge, Tally};
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::response::result::ToolError;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Condvar, Mutex, PoisonError};

/// Chunk reserved at a time from `PROCESS_MEMORY` outside the admission mutex,
/// amortizing envelope updates across parallel parse workers while avoiding
/// lock contention during `evict_to_fit()`. Unused headroom is shrunk back on
/// [`Admission::take_charge`].
const PROCESS_CHARGE_CHUNK: usize = 1 << 20;

/// The snapshot refuses past its bounds only after every file is parsed; a
/// running lower bound of what it will hold stops the scan as soon as that
/// refusal is certain: the [`Tally`] of nodes and `contains` edges every
/// linked file projects. Source correspondence is not tallied against the
/// snapshot: readers admit its origins one block at a time, so its size
/// alone never refuses a snapshot. The build's own working set is: every
/// kept file is held until projection, so each is charged its
/// [`super::super::limits::build_charge`] and the scan stops once the next
/// file passes the build budget, before linking, not in swap.
pub(super) struct Admission<'a> {
    root: &'a Path,
    scope: BuildScope,
    limits: Limits,
    charged: Mutex<Charged>,
    /// Signals workers waiting for an in-flight chunk refill to deposit headroom.
    refilled: Condvar,
    walked: Vec<String>,
}

/// What the files admitted so far charge.
#[derive(Default)]
struct Charged {
    files: usize,
    tally: Tally,
    /// The build charge of every file admitted.
    bytes: usize,
    /// Reservation against the process-wide memory envelope.
    process_charge: ProcessBuildCharge,
    /// True while one worker is reserving a batched chunk outside the mutex.
    refilling: bool,
    /// Monotonic counter incremented whenever reserved headroom is absorbed or
    /// a chunk refill completes/unwinds, preventing a lost-refill false refusal.
    refill_epoch: u64,
    /// The refusal of the file that first passed a bound: parallel workers
    /// admitting after it get the same one, so the answer names the files
    /// that passed it whichever worker reports first.
    refused: Option<ToolError>,
}

/// Clears `Charged::refilling` and wakes waiters even if reserving unwinds.
struct RefillGuard<'a> {
    admission: &'a Admission<'a>,
    active: bool,
}

impl<'a> RefillGuard<'a> {
    fn new(admission: &'a Admission<'a>) -> Self {
        Self {
            admission,
            active: true,
        }
    }

    fn finish_with(&mut self, charged: &mut Charged) {
        if self.active {
            charged.refilling = false;
            charged.refill_epoch = charged.refill_epoch.wrapping_add(1);
            self.active = false;
            self.admission.refilled.notify_all();
        }
    }
}

impl Drop for RefillGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            let mut charged = self
                .admission
                .charged
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            charged.refilling = false;
            charged.refill_epoch = charged.refill_epoch.wrapping_add(1);
            self.active = false;
            self.admission.refilled.notify_all();
        }
    }
}

impl<'a> Admission<'a> {
    pub(super) fn new(
        scan: &super::GraphScan,
        root: &'a Path,
        entries: &[octocode_engine::types::FileSystemEntry],
    ) -> Self {
        Self::with_charge(scan, root, entries, ProcessBuildCharge::new())
    }

    #[cfg(test)]
    pub(super) fn with_envelope(
        scan: &super::GraphScan,
        root: &'a Path,
        entries: &[octocode_engine::types::FileSystemEntry],
        envelope: &'static octocode_engine::memory::ProcessMemoryEnvelope,
    ) -> Self {
        Self::with_charge(
            scan,
            root,
            entries,
            ProcessBuildCharge::for_envelope(envelope),
        )
    }

    fn with_charge(
        scan: &super::GraphScan,
        root: &'a Path,
        entries: &[octocode_engine::types::FileSystemEntry],
        process_charge: ProcessBuildCharge,
    ) -> Self {
        Self {
            root,
            scope: BuildScope::of_scan(scan),
            limits: scan.limits,
            charged: Mutex::new(Charged {
                process_charge,
                ..Charged::default()
            }),
            refilled: Condvar::new(),
            walked: entries
                .iter()
                .filter(|entry| entry.entry_type == octocode_engine::types::FileKind::File)
                .map(|entry| entry.relative_path.clone())
                .collect(),
        }
    }

    /// Charges one file kept for linking, holding `declarations` and
    /// costing the build `bytes` ([`super::super::limits::build_charge`]);
    /// `scopeTooBroad`, naming narrower scopes, once the snapshot can no
    /// longer publish or the build would pass its memory budget.
    ///
    /// Never holds `self.charged` across `ProcessMemoryEnvelope::try_reserve`
    /// or `evict_to_fit()`, so parallel parse workers do not serialize on
    /// cache eviction.
    pub(super) fn admit(&self, declarations: usize, bytes: usize) -> Result<(), ToolError> {
        let file_tally = Tally::file(declarations);
        loop {
            let (envelope, target, fallback, is_refiller, start_epoch) = {
                let mut charged = self.charged.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(refused) = &charged.refused {
                    return Err(refused.clone());
                }
                let mut next_tally = charged.tally;
                next_tally.add(file_tally);
                let next_bytes = charged.bytes.saturating_add(bytes);
                if let Err(over) = self
                    .limits
                    .admit(&next_tally)
                    .and_then(|()| self.limits.admit_build(next_bytes))
                {
                    charged.files += 1;
                    charged.tally = next_tally;
                    charged.bytes = next_bytes;
                    let refused = self.too_broad(&format!(
                        "the first {} of {} files are too many for one graph snapshot: they {over}",
                        charged.files,
                        self.walked.len()
                    ));
                    charged.refused = Some(refused.clone());
                    return Err(refused);
                }
                let reserved = charged.process_charge.reserved_bytes();
                if bytes == 0 || reserved >= next_bytes {
                    charged.files += 1;
                    charged.tally = next_tally;
                    charged.bytes = next_bytes;
                    return Ok(());
                }
                let deficit = next_bytes.saturating_sub(reserved);
                let envelope = charged.process_charge.envelope();
                let start_epoch = charged.refill_epoch;
                if !charged.refilling {
                    charged.refilling = true;
                    let max_extra = self.limits.build_bytes.saturating_sub(reserved);
                    let chunk = deficit.max(PROCESS_CHARGE_CHUNK).min(max_extra);
                    (envelope, chunk, deficit, true, start_epoch)
                } else {
                    // Another worker is already reserving batched headroom;
                    // reserve only this file's exact charge outside the lock.
                    (envelope, bytes, bytes, false, start_epoch)
                }
            };

            let mut refill_guard = is_refiller.then(|| RefillGuard::new(self));
            // Reserve outside `self.charged` so `evict_to_fit()` never blocks sibling workers.
            let reserved_guard = ProcessBuildCharge::reserve_from(envelope, target).or_else(|| {
                (target > fallback)
                    .then(|| ProcessBuildCharge::reserve_from(envelope, fallback))
                    .flatten()
            });

            let mut charged = self.charged.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(ref mut guard) = refill_guard {
                guard.finish_with(&mut charged);
            }
            if let Some(refused) = &charged.refused {
                // Dropping `reserved_guard` returns its bytes to `envelope`.
                return Err(refused.clone());
            }
            match reserved_guard {
                Some(guard) => {
                    charged.process_charge.absorb(guard);
                    charged.refill_epoch = charged.refill_epoch.wrapping_add(1);
                    let mut next_tally = charged.tally;
                    next_tally.add(file_tally);
                    let next_bytes = charged.bytes.saturating_add(bytes);
                    if let Err(over) = self
                        .limits
                        .admit(&next_tally)
                        .and_then(|()| self.limits.admit_build(next_bytes))
                    {
                        charged.files += 1;
                        charged.tally = next_tally;
                        charged.bytes = next_bytes;
                        let refused = self.too_broad(&format!(
                            "the first {} of {} files are too many for one graph snapshot: they {over}",
                            charged.files,
                            self.walked.len()
                        ));
                        charged.refused = Some(refused.clone());
                        return Err(refused);
                    }
                    if charged.process_charge.reserved_bytes() >= next_bytes {
                        charged.files += 1;
                        charged.tally = next_tally;
                        charged.bytes = next_bytes;
                        return Ok(());
                    }
                    // Concurrent workers consumed the earlier headroom; loop
                    // with our guard already absorbed into `process_charge`.
                }
                None => {
                    let next_bytes = charged.bytes.saturating_add(bytes);
                    if charged.process_charge.reserved_bytes() >= next_bytes {
                        continue;
                    }
                    if !is_refiller && (charged.refilling || charged.refill_epoch != start_epoch) {
                        // A refiller held or just landed/released envelope
                        // headroom while our direct reserve missed; wait if
                        // still in flight, then re-evaluate before refusing.
                        while charged.refilling && charged.refused.is_none() {
                            charged = self
                                .refilled
                                .wait(charged)
                                .unwrap_or_else(PoisonError::into_inner);
                        }
                        continue;
                    }
                    charged.files += 1;
                    charged.tally.add(file_tally);
                    charged.bytes = charged.bytes.saturating_add(bytes);
                    let over = super::super::limits::Overfill::BuildMemory {
                        needed: charged.bytes,
                        budget: charged.process_charge.limit(),
                    };
                    let refused = self.too_broad(&format!(
                        "the first {} of {} files are too many for one graph snapshot: they {over}",
                        charged.files,
                        self.walked.len()
                    ));
                    charged.refused = Some(refused.clone());
                    return Err(refused);
                }
            }
        }
    }

    /// The scope's refusal for the file the build's shared memory could not
    /// hold beside the files admitted so far
    /// ([`octocode_syntax::fact_scan::ScanMemory::refused`]): it is one more
    /// file past the build budget, worded as [`Self::admit`] words it.
    pub(super) fn refuse_build(&self, refusal: &octocode_syntax::fact_scan::Refusal) -> ToolError {
        let mut charged = self.charged.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(refused) = &charged.refused {
            return refused.clone();
        }
        let over = super::super::limits::Overfill::BuildMemory {
            needed: refusal.needed,
            budget: self.limits.build_bytes,
        };
        let refused = self.too_broad(&format!(
            "the first {} of {} files are too many for one graph snapshot: they {over} ({} could not be held beside the files before it)",
            charged.files + 1,
            self.walked.len(),
            refusal.relative_path
        ));
        charged.refused = Some(refused.clone());
        refused
    }

    /// What the admitted files certainly project, carried into linking.
    pub(super) fn tally(&self) -> Tally {
        self.charged
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tally
    }

    /// Transfers the live process-memory reservation to the built graph so it
    /// stays charged until projection frees the linked facts. Any unused
    /// batching headroom is released immediately.
    pub(super) fn take_charge(&self) -> super::super::limits::SharedBuildCharge {
        let mut charged = self.charged.lock().unwrap_or_else(PoisonError::into_inner);
        let mut charge = std::mem::take(&mut charged.process_charge);
        charge.shrink_to(charged.bytes);
        super::super::limits::SharedBuildCharge::new(charge)
    }

    fn too_broad(&self, message: &str) -> ToolError {
        too_broad(
            self.root,
            &self.scope,
            self.walked.iter().map(String::as_str),
            message,
        )
    }
}

/// `scopeTooBroad` for a scan of `root` walking `files`, with one
/// narrower ingest per hint.
pub(super) fn too_broad<'f>(
    root: &Path,
    scope: &BuildScope,
    files: impl IntoIterator<Item = &'f str>,
    message: &str,
) -> ToolError {
    let mut error = ToolError::new(ErrorCode::ScopeTooBroad, message);
    error.hints = narrower_scope_hints(root, scope, files);
    error
}

/// Directories listed when a scope is too broad.
const SUGGESTED: usize = 5;
/// A directory holding at least this share of the files (in percent) is
/// itself too broad: the suggestions descend into it.
const DOMINANT_PERCENT: usize = 80;

/// The directories under `root` that split `files` (root-relative) into
/// narrower scopes, largest first, with their file counts. One directory
/// holding nearly every file is descended into, so the suggestions are the
/// first level where the files actually divide.
pub(crate) fn narrower_scopes<'a>(
    files: impl IntoIterator<Item = &'a str>,
) -> Vec<(String, usize)> {
    let files = files.into_iter().collect::<Vec<_>>();
    let mut prefix = String::new();
    loop {
        let mut counts = BTreeMap::<&str, usize>::new();
        let mut total = 0;
        for rest in files
            .iter()
            .filter_map(|file| file.strip_prefix(prefix.as_str()))
        {
            total += 1;
            if let Some((dir, _)) = rest.split_once('/') {
                *counts.entry(dir).or_default() += 1;
            }
        }
        let mut ranked = counts.into_iter().collect::<Vec<_>>();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        match ranked.first() {
            Some((dir, count)) if count * 100 >= total * DOMINANT_PERCENT => {
                let next = format!("{prefix}{dir}/");
                // A dominant directory with subdirectories of its own is
                // split further; one without them is listed at this level.
                if files
                    .iter()
                    .filter_map(|file| file.strip_prefix(next.as_str()))
                    .any(|rest| rest.contains('/'))
                {
                    prefix = next;
                    continue;
                }
                return top(ranked, &prefix);
            }
            _ => return top(ranked, &prefix),
        }
    }
}

/// The first [`SUGGESTED`] of `ranked`, as paths under `prefix`.
fn top(ranked: Vec<(&str, usize)>, prefix: &str) -> Vec<(String, usize)> {
    ranked
        .into_iter()
        .take(SUGGESTED)
        .map(|(dir, count)| (format!("{prefix}{dir}"), count))
        .collect()
}

/// The hints of a too-broad scan of `root`: one graphBuild call per
/// narrower scope, each building as the refused build did: its walk,
/// `exclude` and `parserGlobs` (rebased onto the narrower root).
pub(crate) fn narrower_scope_hints<'a>(
    root: &Path,
    scope: &BuildScope,
    files: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let scopes = narrower_scopes(files);
    if scopes.is_empty() {
        return vec!["Build a narrower directory, or exclude generated or vendored trees.".into()];
    }
    let mut hints = vec![
        "Build a narrower directory (files per directory, largest first), or exclude generated or vendored trees:".to_owned(),
    ];
    hints.extend(scopes.into_iter().map(|(dir, count)| {
        let path = root.join(&dir).to_string_lossy().into_owned();
        let mut call = serde_json::json!({"path": path});
        scope.inside(&dir).write_row(&mut call);
        format!(
            "graphBuild {call}  # {}",
            octocode_engine::text::counted(count, "file", "files")
        )
    }));
    hints
}

/// Appends the narrower-scope hints to a `scopeTooBroad` error row of a
/// scan of `root`, after the hints it already carries and without
/// repeating one; any other row is left as it is.
pub(crate) fn hint_narrower_scopes<'a>(
    row: &mut serde_json::Value,
    root: &Path,
    scope: &BuildScope,
    files: impl IntoIterator<Item = &'a str>,
) {
    if row["errorCode"] == serde_json::json!(octocode_contract_types::ErrorCode::ScopeTooBroad) {
        for hint in narrower_scope_hints(root, scope, files) {
            octocode_runtime_base::response::result::add_hints(row, [hint]);
        }
    }
}

#[cfg(test)]
mod tests;
