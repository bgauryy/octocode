//! The folder walk both the search and the file list use: ripgrep's rules, a bounded pool.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ignore::overrides::OverrideBuilder;
use ignore::{DirEntry, WalkBuilder, WalkState};

/// Upper bound on threads one parallel walk starts, so rapid keystroke cancellations never
/// pile up full-machine thread pools. Re-measured 2026-12-07 on a 14-core M4 Pro in `--release`
/// with no competing builds (`measure_walk_threads_quiet_machine`, 9 interleaved runs, warm
/// cache, full scan with no match): 6.4k files took median 85.3 ms (2t), 69.0 ms (4t),
/// 70.3 ms (6t), 67.2 ms (8t), 76.5 ms (12t); 40k files took 617.3 ms (2t), 558.4 ms (4t),
/// 675.8 ms (6t), 890.4 ms (8t), 1339.0 ms (12t) due to APFS directory lock contention above 4.
const MAX_WALK_THREADS: usize = 4;
/// Matches or paths a walking thread collects before it hands them over.
pub(crate) const BATCH_SIZE: usize = 256;

/// The walk of `root` with ripgrep's default rules, except that hidden files are included
/// (as an editor's search does) and `.git` is skipped.
pub(crate) fn walker_with_excludes(
    root: &Path,
    exclude_globs: &[String],
) -> anyhow::Result<WalkBuilder> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |count| count.get().clamp(1, MAX_WALK_THREADS));
    let mut walk = walker_threads(root, threads);
    if !exclude_globs.is_empty() {
        let mut overrides = OverrideBuilder::new(root);
        let mut any = false;
        for pat in exclude_globs {
            let trimmed = pat.trim();
            if trimmed.is_empty() {
                continue;
            }
            let rule = if let Some(inc) = trimmed.strip_prefix('+') {
                inc.trim().to_owned()
            } else if let Some(stripped) = trimmed.strip_prefix('!') {
                format!("!{stripped}")
            } else {
                format!("!{trimmed}")
            };
            if !rule.is_empty() {
                overrides.add(&rule)?;
                any = true;
            }
        }
        if any {
            walk.overrides(overrides.build()?);
        }
    }
    Ok(walk)
}

fn walker_threads(root: &Path, threads: usize) -> WalkBuilder {
    let mut walk = WalkBuilder::new(root);
    walk.hidden(false)
        .threads(threads)
        .add_custom_ignore_filename(".rgignore")
        .filter_entry(|entry| entry.file_name() != ".git");
    walk
}

/// For each of `folders` (`root` or folders under it, each with the folders between): the
/// names of its entries the walk keeps, which are those no rule hides (`.gitignore` inside a
/// repository, `.ignore`, `.rgignore`, the global git excludes), with the rules of the
/// folders above. An entry that is not among them is ignored, and so is everything under
/// it. Whether `root` itself is ignored is not looked at: a caller that lists an ignored
/// folder hands that down. One walk reads the rules once for all the folders, and lists
/// no folder outside them.
pub fn kept_in<S: BuildHasher + Sync>(
    root: &Path,
    folders: &HashSet<PathBuf, S>,
) -> HashMap<PathBuf, HashSet<OsString>> {
    let kept: Mutex<HashMap<PathBuf, HashSet<OsString>>> = Mutex::new(HashMap::new());
    walker_threads(root, 1).build_parallel().run(|| {
        Box::new(|entry| {
            let Ok(entry) = entry else {
                return WalkState::Continue;
            };
            let Some(parent) = entry.path().parent().filter(|_| entry.depth() > 0) else {
                return WalkState::Continue;
            };
            if folders.contains(parent)
                && let Ok(mut kept) = kept.lock()
            {
                kept.entry(parent.to_owned())
                    .or_default()
                    .insert(entry.file_name().to_owned());
            }
            if folders.contains(entry.path()) {
                WalkState::Continue
            } else {
                WalkState::Skip
            }
        })
    });
    kept.into_inner().unwrap_or_default()
}

/// [`kept_in`] for one folder: the names of the entries of `dir` the walk keeps. Reads the
/// folder and the rules above it, so call it off the UI thread.
pub fn kept_names(dir: &Path) -> HashSet<OsString> {
    kept_in(dir, &HashSet::from([dir.to_owned()]))
        .remove(dir)
        .unwrap_or_default()
}

/// A regular file of the walk, relative to `root`. Links, folders, FIFOs and devices are not.
pub(crate) fn regular_file(entry: &DirEntry, root: &Path) -> Option<PathBuf> {
    entry
        .file_type()
        .is_some_and(|kind| kind.is_file())
        .then(|| entry.path().strip_prefix(root).ok().map(Path::to_owned))
        .flatten()
}

/// Apply the same explicit filters to unsaved text and single-file searches.
pub(crate) fn path_matches(path: &Path, patterns: &[String]) -> anyhow::Result<bool> {
    let mut builder = OverrideBuilder::new("");
    for pattern in patterns {
        let rule = pattern.strip_prefix('+').map_or_else(
            || format!("!{}", pattern.trim_start_matches('!')),
            str::to_owned,
        );
        builder.add(&rule)?;
    }
    Ok(!builder.build()?.matched(path, false).is_ignore())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Instant;

    use ignore::WalkState;

    use super::*;
    use crate::matcher::matcher;
    use crate::query::Query;
    use crate::scan::scan_reader;

    fn populate_tree(root: &Path, total_files: usize) {
        let payload = "fn alpha() -> usize {\n    let value = 42;\n    value + 1\n}\n".repeat(16);
        let dirs = (total_files / 64).max(1);
        for d in 0..dirs {
            fs::create_dir_all(root.join(format!("pkg_{d:04}/src"))).unwrap();
        }
        for i in 0..total_files {
            let d = i % dirs;
            fs::write(root.join(format!("pkg_{d:04}/src/f_{i:05}.rs")), &payload).unwrap();
        }
    }

    fn scan_once(root: &Path, threads: usize) -> u128 {
        let query = Query {
            text: "__absent_token_xyz__".to_owned(),
            ..Query::default()
        };
        let rx = matcher(&query).unwrap();
        let t0 = Instant::now();
        walker_threads(root, threads).build_parallel().run(|| {
            let rx = rx.clone();
            Box::new(move |entry| {
                if let Some(rel) = entry.ok().as_ref().and_then(|e| regular_file(e, root))
                    && let Ok(file) = fs::File::open(root.join(&rel))
                {
                    let mut found = Vec::new();
                    let _ = scan_reader(&rx, &rel, file, &mut found);
                }
                WalkState::Continue
            })
        });
        t0.elapsed().as_micros()
    }

    /// A folder's kept entries follow the rules of the folders above it, anchored ones too.
    #[test]
    fn kept_names_follow_the_rules_of_the_folders_above() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("sub/build")).unwrap();
        fs::create_dir_all(root.join("build")).unwrap();
        fs::write(root.join(".gitignore"), "/build/\nsub/*.tmp\n*.log\n").unwrap();
        fs::write(root.join("sub/.gitignore"), "local.txt\n").unwrap();
        for name in [
            "a.log",
            "kept.txt",
            "sub/a.tmp",
            "sub/b.log",
            "sub/local.txt",
            "sub/c.rs",
        ] {
            fs::write(root.join(name), "").unwrap();
        }
        let names = |dir: &Path| {
            let mut kept: Vec<String> = kept_names(dir)
                .into_iter()
                .map(|name| name.to_string_lossy().into_owned())
                .collect();
            kept.sort();
            kept
        };
        assert_eq!(names(root), [".gitignore", "kept.txt", "sub"]);
        // `/build/` is anchored at the repository: the `build` under `sub` is kept.
        assert_eq!(names(&root.join("sub")), [".gitignore", "build", "c.rs"]);
        assert!(kept_names(&root.join("missing")).is_empty());
        // One walk answers for several folders, and does not list a folder it was not asked for.
        let both = kept_in(root, &HashSet::from([root.to_owned(), root.join("sub")]));
        assert_eq!(both.len(), 2);
        assert_eq!(both[root], kept_names(root));
        assert_eq!(both[&root.join("sub")], kept_names(&root.join("sub")));
        assert!(!kept_in(root, &HashSet::from([root.to_owned()])).contains_key(&root.join("sub")));
    }

    #[test]
    #[ignore = "manual quiet-machine benchmark for MAX_WALK_THREADS"]
    fn measure_walk_threads_quiet_machine() {
        for total in [6_400usize, 40_000] {
            let dir = tempfile::TempDir::new().unwrap();
            populate_tree(dir.path(), total);
            // Warm OS page cache.
            let _ = scan_once(dir.path(), 4);
            let mut samples: std::collections::BTreeMap<usize, Vec<u128>> = [2usize, 4, 6, 8, 12]
                .into_iter()
                .map(|t| (t, Vec::new()))
                .collect();
            for _ in 0..9 {
                for &t in &[2usize, 4, 6, 8, 12] {
                    samples.get_mut(&t).unwrap().push(scan_once(dir.path(), t));
                }
            }
            for (t, vals) in &mut samples {
                vals.sort_unstable();
                let med_us = vals[vals.len() / 2];
                eprintln!(
                    "files={total} threads={t:2} median={}.{:03} ms",
                    med_us / 1000,
                    med_us % 1000
                );
            }
        }
    }
}
