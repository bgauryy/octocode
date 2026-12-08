//! The folder walk both the search and the file list use: ripgrep's rules, a bounded pool.

use std::path::{Path, PathBuf};

use ignore::overrides::OverrideBuilder;
use ignore::{DirEntry, WalkBuilder};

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
pub(crate) fn walker_with_excludes(root: &Path, exclude_globs: &[String]) -> WalkBuilder {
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
            if !rule.is_empty() && overrides.add(&rule).is_ok() {
                any = true;
            }
        }
        if any && let Ok(built) = overrides.build() {
            walk.overrides(built);
        }
    }
    walk
}

fn walker_threads(root: &Path, threads: usize) -> WalkBuilder {
    let mut walk = WalkBuilder::new(root);
    walk.hidden(false)
        .threads(threads)
        .add_custom_ignore_filename(".rgignore")
        .filter_entry(|entry| entry.file_name() != ".git");
    walk
}

/// A regular file of the walk, relative to `root`. Links, folders, FIFOs and devices are not.
pub(crate) fn regular_file(entry: &DirEntry, root: &Path) -> Option<PathBuf> {
    entry
        .file_type()
        .is_some_and(|kind| kind.is_file())
        .then(|| entry.path().strip_prefix(root).ok().map(Path::to_owned))
        .flatten()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Instant;

    use grep_searcher::{BinaryDetection, SearcherBuilder, sinks::UTF8};
    use ignore::WalkState;

    use super::*;
    use crate::matcher::matcher;
    use crate::query::Query;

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
        let searcher = SearcherBuilder::new()
            .binary_detection(BinaryDetection::quit(0))
            .line_number(true)
            .build();
        let t0 = Instant::now();
        walker_threads(root, threads).build_parallel().run(|| {
            let (rx, mut searcher) = (rx.clone(), searcher.clone());
            Box::new(move |entry| {
                if let Some(rel) = entry.ok().as_ref().and_then(|e| regular_file(e, root))
                    && let Ok(file) = fs::File::open(root.join(rel))
                {
                    let _ = searcher.search_file(&rx, &file, UTF8(|_, _| Ok(true)));
                }
                WalkState::Continue
            })
        });
        t0.elapsed().as_micros()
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
