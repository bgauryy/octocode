use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

pub static PARSES: LazyLock<Mutex<HashMap<(&'static str, String), usize>>> =
    LazyLock::new(Mutex::default);

pub(super) fn note(analysis: &'static str, path: &str) {
    *PARSES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry((analysis, path.to_owned()))
        .or_default() += 1;
}

/// Extractions of `path` by the analysis named `analysis`
/// (`declarations`, `graphFacts`, `namedHeritage`).
pub fn of(analysis: &'static str, path: &str) -> usize {
    PARSES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&(analysis, path.to_owned()))
        .copied()
        .unwrap_or(0)
}

/// Whole-file facts parses ([`super::graph_facts`]) of `path`.
pub fn facts_of(path: &str) -> usize {
    of("graphFacts", path)
}

/// Bytes each path's extractions were charged to the shared whole-file
/// budget while they parsed ([`octocode_engine::memory::WHOLE_FILES`]).
static CHARGED: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Mutex::default);

pub(super) fn charge(path: &str, bytes: usize) {
    *CHARGED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(path.to_owned())
        .or_default() += bytes;
}

/// Bytes the extractions of `path` were charged while they parsed.
pub fn charged(path: &str) -> usize {
    CHARGED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(path)
        .copied()
        .unwrap_or(0)
}
