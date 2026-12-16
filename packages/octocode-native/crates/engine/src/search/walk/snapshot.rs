//! Canonical workspace walk snapshot: lock-free per-worker parallel collection,
//! depth-first path-component ordering, and zero-`readdir` replay across tools.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Mutex, PoisonError};

use ignore::WalkState;

use super::{EntryRule, GlobalIgnore, Probe, RootedPrune, Skipped, Stop, walk_builder};
use crate::error::{Error, Result};
use crate::text::slash_path;
use crate::types::IgnorePolicy;
pub use crate::types::{SkipReason, SnapshotStep, WalkSnapshot};

struct UnsortedStep {
    sort_rel: PathBuf,
    rank: u8,
    step: SnapshotStep,
}

struct WorkerBuf<'a> {
    steps: Vec<UnsortedStep>,
    dirs: Vec<PathBuf>,
    shared: &'a Mutex<(Vec<UnsortedStep>, Vec<PathBuf>)>,
}

impl Drop for WorkerBuf<'_> {
    fn drop(&mut self) {
        if self.steps.is_empty() && self.dirs.is_empty() {
            return;
        }
        let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.0.append(&mut self.steps);
        guard.1.append(&mut self.dirs);
    }
}

fn compare_rel_components(a: &Path, b: &Path) -> Ordering {
    let mut ca = a.components().map(Component::as_os_str);
    let mut cb = b.components().map(Component::as_os_str);
    loop {
        match (ca.next(), cb.next()) {
            (Some(xa), Some(xb)) => match OsStr::cmp(xa, xb) {
                Ordering::Equal => {}
                non_eq => return non_eq,
            },
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (None, None) => return Ordering::Equal,
        }
    }
}

fn error_is_permission_denied(err: &ignore::Error) -> bool {
    err.io_error()
        .is_some_and(|io| io.kind() == std::io::ErrorKind::PermissionDenied)
}

fn error_rel_and_depth(root: &Path, err: &ignore::Error) -> (PathBuf, u32) {
    let depth_hint = err.depth().and_then(|d| u32::try_from(d).ok());
    let path = match err {
        ignore::Error::WithPath { path, .. } => Some(path.as_path()),
        ignore::Error::WithDepth { err: inner, .. } => match inner.as_ref() {
            ignore::Error::WithPath { path, .. } => Some(path.as_path()),
            _ => None,
        },
        _ => None,
    };
    if let Some(path) = path {
        let rel = path.strip_prefix(root).unwrap_or(path).to_path_buf();
        let depth = depth_hint
            .unwrap_or_else(|| u32::try_from(rel.components().count()).unwrap_or(u32::MAX));
        (rel, depth)
    } else {
        (PathBuf::new(), depth_hint.unwrap_or(1))
    }
}

impl WalkSnapshot {
    /// Collect a whole directory snapshot in parallel under `ignore`,
    /// `global_ignore`, `defaults`, and directory descent predicate
    /// `enter_dir`, sorted into deterministic depth-first path order.
    ///
    /// # Errors
    /// Returns [`Error`] if `root` cannot be stat'd or `stop` cancels the walk.
    pub fn collect(
        root: &Path,
        ignore: IgnorePolicy,
        global_ignore: GlobalIgnore,
        defaults: Option<RootedPrune>,
        enter_dir: &(dyn Fn(&Path, Option<std::fs::FileType>) -> bool + Sync),
        stop: &Stop<'_>,
    ) -> Result<Self> {
        let metadata = std::fs::metadata(root).map_err(|err| {
            Error::io(
                &err,
                format!("Cannot access walk path '{}': {err}", root.display()),
            )
        })?;
        if !metadata.is_dir() {
            return Err(Error::io(
                &std::io::Error::other("not a directory"),
                format!(
                    "Walk snapshot requires a directory root: '{}'",
                    root.display()
                ),
            ));
        }

        let builder = walk_builder(root, IgnorePolicy::ALL, None);
        let rule = EntryRule::of(root, ignore, global_ignore);
        let shared: Mutex<(Vec<UnsortedStep>, Vec<PathBuf>)> = Mutex::new((Vec::new(), Vec::new()));
        let cancelled = AtomicBool::new(false);

        let rule_ref = rule.as_ref();
        let defaults_ref = defaults.as_ref();
        let shared_ref = &shared;
        let cancelled_ref = &cancelled;

        builder.build_parallel().run(|| {
            let mut local = WorkerBuf {
                steps: Vec::new(),
                dirs: Vec::new(),
                shared: shared_ref,
            };
            Box::new(move |dent| {
                if cancelled_ref.load(AtomicOrdering::Relaxed) {
                    return WalkState::Quit;
                }
                if stop() {
                    cancelled_ref.store(true, AtomicOrdering::Relaxed);
                    return WalkState::Quit;
                }
                let entry = match dent {
                    Ok(entry) => entry,
                    Err(error) => {
                        let (sort_rel, depth) = error_rel_and_depth(root, &error);
                        local.steps.push(UnsortedStep {
                            sort_rel,
                            rank: 2,
                            step: SnapshotStep::Error {
                                depth,
                                denied: error_is_permission_denied(&error),
                                message: error.to_string().into_boxed_str(),
                            },
                        });
                        return WalkState::Continue;
                    }
                };
                let path = entry.path();
                let file_type = entry.file_type();
                let is_dir = file_type.is_some_and(|ft| ft.is_dir());
                let depth_usize = entry.depth();
                let depth = u32::try_from(depth_usize).unwrap_or(u32::MAX);
                let rel_path_ref = path.strip_prefix(root).unwrap_or(path);
                let sort_rel = rel_path_ref.to_path_buf();
                let rel_str = rel_path_ref.to_string_lossy();

                if depth_usize > 0 {
                    let probe = Probe {
                        path,
                        depth: depth_usize,
                        file_type,
                    };
                    let skip_reason = match rule_ref.and_then(|r| r.skips(None, probe, is_dir)) {
                        Some(Skipped::Ignored) => Some(SkipReason::Ignored),
                        Some(Skipped::Hidden) => Some(SkipReason::Hidden),
                        None if defaults_ref.is_some_and(|d| d.prunes(path, is_dir)) => {
                            Some(SkipReason::Pruned)
                        }
                        None => None,
                    };
                    if let Some(reason) = skip_reason {
                        let mut shown = slash_path(rel_path_ref);
                        if is_dir {
                            shown.push('/');
                        }
                        local.steps.push(UnsortedStep {
                            sort_rel,
                            rank: 1,
                            step: SnapshotStep::LeftOut {
                                reason,
                                rel_path: rel_str.into_owned().into_boxed_str(),
                                shown: shown.into_boxed_str(),
                                depth,
                                is_dir,
                                file_type,
                            },
                        });
                        return if is_dir {
                            WalkState::Skip
                        } else {
                            WalkState::Continue
                        };
                    }

                    if is_dir && !enter_dir(path, file_type) {
                        local.steps.push(UnsortedStep {
                            sort_rel,
                            rank: 0,
                            step: SnapshotStep::Entry {
                                rel_path: rel_str.into_owned().into_boxed_str(),
                                depth,
                                file_type,
                            },
                        });
                        return WalkState::Skip;
                    }
                }

                if is_dir {
                    local.dirs.push(path.to_path_buf());
                }
                local.steps.push(UnsortedStep {
                    sort_rel,
                    rank: 0,
                    step: SnapshotStep::Entry {
                        rel_path: rel_str.into_owned().into_boxed_str(),
                        depth,
                        file_type,
                    },
                });
                WalkState::Continue
            })
        });

        if cancelled.load(AtomicOrdering::Relaxed) {
            return Err(Error::cancelled());
        }

        let (mut raw_steps, mut dirs) = shared.into_inner().unwrap_or_else(PoisonError::into_inner);
        raw_steps.sort_by(|a, b| {
            compare_rel_components(&a.sort_rel, &b.sort_rel).then_with(|| a.rank.cmp(&b.rank))
        });
        dirs.sort_by(|a, b| {
            let ra = a.strip_prefix(root).unwrap_or(a);
            let rb = b.strip_prefix(root).unwrap_or(b);
            compare_rel_components(ra, rb)
        });
        dirs.dedup();

        let unreadable_ignore_files = rule
            .map(|r| {
                r.unreadable_ignore_files()
                    .into_iter()
                    .map(|file| {
                        format!(
                            "{}: ignore file unreadable ({:?}); its rules were not applied",
                            file.path.display(),
                            file.kind
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
            .into_boxed_slice();

        let steps = raw_steps
            .into_iter()
            .map(|item| item.step)
            .collect::<Vec<_>>()
            .into_boxed_slice();

        Ok(Self {
            root: root.to_path_buf(),
            steps,
            dirs: dirs.into_boxed_slice(),
            unreadable_ignore_files,
        })
    }
}

impl crate::types::WalkSnapshot {
    /// Extract an exact subroot [`Self`] from an ancestor snapshot without any
    /// filesystem `readdir`s when `sub_root` was entered cleanly during the
    /// ancestor walk.
    #[must_use]
    pub fn slice_subroot(&self, sub_root: &Path) -> Option<Self> {
        use crate::types::SnapshotStep;
        use std::cmp::Ordering;

        if sub_root == self.root {
            return None;
        }
        let rel_prefix = sub_root.strip_prefix(&self.root).ok()?;
        if rel_prefix.as_os_str().is_empty() {
            return None;
        }
        let prefix_depth = u32::try_from(rel_prefix.components().count()).ok()?;

        if self
            .steps
            .iter()
            .any(|step| matches!(step, SnapshotStep::Error { .. }))
        {
            return None;
        }

        let dir_start = self
            .dirs
            .binary_search_by(|dir| {
                let rel = dir.strip_prefix(&self.root).unwrap_or(dir);
                compare_rel_components(rel, rel_prefix)
            })
            .ok()?;
        let mut dir_end = dir_start + 1;
        while let Some(dir) = self.dirs.get(dir_end) {
            if !dir.starts_with(sub_root) {
                break;
            }
            dir_end += 1;
        }
        let dirs: Box<[PathBuf]> = self.dirs[dir_start..dir_end].to_vec().into_boxed_slice();

        fn step_rel(step: &SnapshotStep) -> &Path {
            match step {
                SnapshotStep::Entry { rel_path, .. } | SnapshotStep::LeftOut { rel_path, .. } => {
                    Path::new(&**rel_path)
                }
                SnapshotStep::Error { .. } => Path::new(""),
            }
        }
        let step_start = self.steps.partition_point(|step| {
            compare_rel_components(step_rel(step), rel_prefix) == Ordering::Less
        });
        let Some(SnapshotStep::Entry {
            rel_path: root_rel,
            file_type: root_ft,
            ..
        }) = self.steps.get(step_start)
        else {
            return None;
        };
        if Path::new(&**root_rel) != rel_prefix {
            return None;
        }

        for anc in sub_root.ancestors() {
            if anc == self.root {
                break;
            }
            if let Ok(anc_rel) = anc.strip_prefix(&self.root) {
                let git_rel = anc_rel.join(".git");
                let pos = self.steps.partition_point(|step| {
                    compare_rel_components(step_rel(step), &git_rel) == Ordering::Less
                });
                if self
                    .steps
                    .get(pos)
                    .is_some_and(|step| step_rel(step) == git_rel)
                {
                    return None;
                }
            }
        }

        let mut sliced_steps = Vec::new();
        sliced_steps.push(SnapshotStep::Entry {
            rel_path: String::new().into_boxed_str(),
            depth: 0,
            file_type: *root_ft,
        });

        let mut idx = step_start + 1;
        while let Some(step) = self.steps.get(idx) {
            let Ok(sub_rel) = step_rel(step).strip_prefix(rel_prefix) else {
                break;
            };
            if sub_rel.as_os_str().is_empty() {
                idx += 1;
                continue;
            }
            match step {
                SnapshotStep::Entry {
                    depth, file_type, ..
                } => {
                    sliced_steps.push(SnapshotStep::Entry {
                        rel_path: sub_rel.to_string_lossy().into_owned().into_boxed_str(),
                        depth: depth.saturating_sub(prefix_depth),
                        file_type: *file_type,
                    });
                }
                SnapshotStep::LeftOut {
                    reason,
                    depth,
                    is_dir,
                    file_type,
                    ..
                } => {
                    let mut shown = crate::text::slash_path(sub_rel);
                    if *is_dir {
                        shown.push('/');
                    }
                    sliced_steps.push(SnapshotStep::LeftOut {
                        reason: *reason,
                        rel_path: sub_rel.to_string_lossy().into_owned().into_boxed_str(),
                        shown: shown.into_boxed_str(),
                        depth: depth.saturating_sub(prefix_depth),
                        is_dir: *is_dir,
                        file_type: *file_type,
                    });
                }
                SnapshotStep::Error { .. } => return None,
            }
            idx += 1;
        }

        let unreadable_ignore_files: Box<[String]> = self
            .unreadable_ignore_files
            .iter()
            .filter(|diag| {
                let Some((file_part, _)) = diag.split_once(": ignore file unreadable") else {
                    return true;
                };
                let Some(parent) = Path::new(file_part).parent() else {
                    return true;
                };
                parent.starts_with(sub_root) || sub_root.starts_with(parent)
            })
            .cloned()
            .collect::<Vec<_>>()
            .into_boxed_slice();

        Some(Self {
            root: sub_root.to_path_buf(),
            steps: sliced_steps.into_boxed_slice(),
            dirs,
            unreadable_ignore_files,
        })
    }
}
