//! Listing every regular file of a folder, for "go to file".

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, bail};
use ignore::WalkState;

use crate::query::MAX_WALKED_FILES;
use crate::walk::{BATCH_SIZE, regular_file, walker_with_excludes};

/// Visits every regular file with the same ignore/include rules as search, without a
/// result-list cap. The caller runs on a worker and owns cancellation/backpressure.
/// Walk errors are returned rather than presenting an incomplete traversal as complete.
pub fn visit_files(
    root: &Path,
    exclude_globs: &[String],
    mut visit: impl FnMut(&Path) -> Result<()>,
) -> Result<()> {
    if !root.is_dir() {
        bail!("{} is not a folder", root.display());
    }
    for entry in walker_with_excludes(root, exclude_globs)?.build() {
        let entry = entry?;
        if let Some(path) = regular_file(&entry, root) {
            visit(&path)?;
        }
    }
    Ok(())
}

/// One walking thread's paths, moved to the shared list a batch at a time and on drop.
struct Flush<'a> {
    local: Vec<PathBuf>,
    collected: &'a Mutex<Vec<PathBuf>>,
    total: &'a AtomicUsize,
}

impl Flush<'_> {
    /// Moves the local paths to the shared list, up to [`MAX_WALKED_FILES`]; returns how many
    /// the list holds.
    fn flush(&mut self) -> usize {
        if self.local.is_empty() {
            return self.total.load(Ordering::Relaxed);
        }
        let Ok(mut out) = self.collected.lock() else {
            self.local.clear();
            return MAX_WALKED_FILES;
        };
        let room = MAX_WALKED_FILES.saturating_sub(out.len());
        self.local.truncate(room);
        out.append(&mut self.local);
        let len = out.len();
        self.total.store(len, Ordering::Relaxed);
        len
    }
}

impl Drop for Flush<'_> {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

/// Every regular file under `root`, relative to it and sorted, for "go to file": the same
/// walk and rules as [`search`](crate::search). Stops at [`MAX_WALKED_FILES`].
pub fn files(root: &Path) -> Result<Vec<PathBuf>> {
    files_filtered(root, &[])
}

/// Every regular file under `root` excluding `exclude_globs`, relative to `root` and sorted.
pub fn files_filtered(root: &Path, exclude_globs: &[String]) -> Result<Vec<PathBuf>> {
    if !root.is_dir() {
        bail!("{} is not a folder", root.display());
    }
    let total = AtomicUsize::new(0);
    let collected: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    walker_with_excludes(root, exclude_globs)?
        .build_parallel()
        .run(|| {
            let mut batch = Flush {
                local: Vec::with_capacity(BATCH_SIZE),
                collected: &collected,
                total: &total,
            };
            Box::new(move |entry| {
                if batch.total.load(Ordering::Relaxed) >= MAX_WALKED_FILES {
                    return WalkState::Quit;
                }
                if let Some(path) = entry
                    .ok()
                    .as_ref()
                    .and_then(|entry| regular_file(entry, root))
                {
                    batch.local.push(path);
                    if batch.local.len() >= BATCH_SIZE && batch.flush() >= MAX_WALKED_FILES {
                        return WalkState::Quit;
                    }
                }
                WalkState::Continue
            })
        });
    let mut found = collected.into_inner().unwrap_or_default();
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{folder, query, run};

    #[test]
    fn ignore_files_rule_as_in_ripgrep() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        // A .gitignore counts inside a repository (here: a folder with .git), .ignore and
        // .rgignore everywhere.
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        std::fs::write(root.join(".ignore"), "skip.txt\n").unwrap();
        std::fs::write(root.join(".rgignore"), "also.txt\n").unwrap();
        for name in [
            "kept.txt",
            "skip.txt",
            "also.txt",
            "run.log",
            "target/out.txt",
        ] {
            std::fs::write(root.join(name), "word\n").unwrap();
        }
        assert_eq!(run(root, &query("word")), ["kept.txt:1:[word]"]);
        assert_eq!(
            files(root).unwrap(),
            [".gitignore", ".ignore", ".rgignore", "kept.txt"].map(PathBuf::from)
        );
    }

    #[test]
    fn files_are_listed_without_git_internals() {
        let dir = folder();
        assert_eq!(
            files(dir.path()).unwrap(),
            [".hidden", "image.bin", "src/a.rs", "src/deep/b b.txt"].map(PathBuf::from)
        );
        assert!(files(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn exclude_globs_block_heavy_dependency_and_cache_trees_without_gitignore() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        for rel in [
            "src/main.py",
            "node_modules/pkg/index.js",
            ".venv/lib/site.py",
            "venv/bin/activate",
            ".next/cache/chunk.js",
            "target/debug/deps.d",
        ] {
            let full = root.join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, "needle\n").unwrap();
        }
        let globs: Vec<String> = [
            "**/node_modules/**",
            "**/.venv/**",
            "**/venv/**",
            "**/.next/**",
            "**/target/**",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(
            files_filtered(root, &globs).unwrap(),
            [PathBuf::from("src/main.py")]
        );
        let mut q = query("needle");
        q.exclude_globs = globs;
        assert_eq!(run(root, &q), ["src/main.py:1:[needle]"]);
    }
}
