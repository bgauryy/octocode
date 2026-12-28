//! Lock-poison policy: a poisoned lock is recovered with `into_inner`, never
//! skipped. Skipping silently drops work (a diagnostic, a cache entry), and on
//! coordination state it leaves waiters hung until their timeout, because the
//! failure path that would notify them is the code being skipped.

use std::path::{Path, PathBuf};

include!("../../runtime-base/src/test_support/production_source.rs");

/// Production files allowed a non-recovering lock, each with its reason.
const ALLOWED: &[&str] = &[
    // The scope fingerprint walk marks itself abandoned and quits: an explicit
    // failure, not a silent skip.
    "tool-lsp/src/lsp_search/scope/fingerprint.rs",
];

/// A guard taken from `lock()`, `read()` or `write()` whose `Err` (a
/// poisoned lock) is dropped: `.ok()`, `.map(`, `.map_or(`, `.map_or_else(`,
/// `.unwrap_or(`, `.unwrap_or_default(`, `let Ok(..) = .. else` or
/// `if let`/`while let Ok(..) = ..`.
fn skip_pattern() -> regex::Regex {
    regex::Regex::new(concat!(
        r"\.(lock|read|write)\(\)\s*\.(ok|map|map_or|map_or_else|unwrap_or|unwrap_or_default)\s*\(",
        r"|let\s+Ok\([^)]*\)\s*=\s*[^;{]*\.(lock|read|write)\(\)\s*else",
        r"|(if|while)\s+let\s+Ok\([^)]*\)\s*=\s*[^;{]*\.(lock|read|write)\(\)\s*\{",
    ))
    .expect("static pattern")
}

fn workspace_crate_sources(crates: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let entries = std::fs::read_dir(crates).expect("crates directory");
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == "test-support" || !path.join("Cargo.toml").is_file() {
            continue;
        }
        let src = path.join("src");
        if src.is_dir() {
            dirs.push(src);
        }
    }
    dirs.sort();
    dirs
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn the_skip_pattern_recognizes_every_skip_shape() {
    // Gate integrity: a pattern that matched nothing would pass vacuously.
    let pattern = skip_pattern();
    for bad in [
        "let x = m.lock().ok()?;",
        "m.lock()\n            .ok()\n            .and_then(|g| g.get(k))",
        "let Ok(mut g) = self.state.lock() else {",
        "m.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default()",
        "if let Ok(mut g) = self.state.lock() {",
        "while let Ok(g) = m.lock() {",
        "let cached = cache.read().ok()?;",
        "if let Ok(mut map) = CACHE.write() {",
        "let Ok(map) = CACHE.read() else {",
        "m.lock().map_or(0, |g| g.len())",
        "m.read().map_or_else(|_| 0, |g| g.len())",
        "m.write().unwrap_or(fallback)",
        "m.lock().unwrap_or_default()",
    ] {
        assert!(pattern.is_match(bad), "{bad}");
    }
    for good in [
        "m.lock().unwrap_or_else(PoisonError::into_inner)",
        "if let Ok(bytes) = std::fs::read(path) {",
        "if let Ok(n) = file.read(&mut buf) {",
    ] {
        assert!(!pattern.is_match(good), "{good}");
    }
}

#[test]
fn no_production_lock_is_skipped_when_poisoned() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crates directory");
    let pattern = skip_pattern();
    let mut offenders = Vec::new();
    let sources = workspace_crate_sources(crates);
    assert!(!sources.is_empty(), "workspace crates discovered");
    for source in sources {
        let mut files = Vec::new();
        rust_sources(&source, &mut files);
        for file in files {
            let relative = file
                .strip_prefix(crates)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name.contains("test") || ALLOWED.contains(&relative.as_str()) {
                continue;
            }
            // Test-only items may use any shape; prose and literals hold none.
            let production = code_only(&production_text(
                &std::fs::read_to_string(&file).expect("production source"),
            ));
            for found in pattern.find_iter(&production) {
                let line = production[..found.start()].lines().count();
                offenders.push(format!("{relative}:{line}"));
            }
        }
    }
    assert!(offenders.is_empty(), "skip-on-poison locks: {offenders:#?}");
}

#[test]
fn every_allowlisted_lock_file_still_matches() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crates directory");
    let pattern = skip_pattern();
    let mut stale = Vec::new();
    for &relative in ALLOWED {
        let file = crates.join(relative);
        if !file.is_file() {
            stale.push(format!("{relative} (missing file)"));
            continue;
        }
        let production = code_only(&production_text(
            &std::fs::read_to_string(&file).expect("allowlisted source"),
        ));
        if !pattern.is_match(&production) {
            stale.push(format!("{relative} (no longer matches skip_pattern)"));
        }
    }
    assert!(
        stale.is_empty(),
        "remove stale entries from ALLOWED: {stale:#?}"
    );
}
