//! What a relevance ranking reads beside a word's count: where a word sits
//! (a declaration, the file's path), how closely the question's words sit
//! together, and whether the question is about tests. Each is a plain
//! property of the counted text or its path; the ranking folds them into
//! one document factor so every word's share scales together.

use super::words;

/// Lines a window spans when the question's words are read as near each
/// other.
pub(super) const WINDOW_LINES: u32 = 12;

/// Extra occurrences a word counts for on a declaration line.
pub(super) const DECLARATION_WEIGHT: u32 = 2;
/// Extra occurrences a word counts for when it spells the file's stem.
const STEM_WEIGHT: u32 = 4;
/// Extra occurrences a word counts for when it spells a directory of the
/// file's path.
const DIRECTORY_WEIGHT: u32 = 2;
/// What a test, fixture or benchmark file's score is scaled by when the
/// question is not about tests.
const TEST_FACTOR: f64 = 0.45;

/// Words that say a question is about tests, as [`words::fold`] spells them.
const TEST_INTENT: [&str; 9] = [
    "test",
    "spec",
    "fixtur",
    "mock",
    "bench",
    "e2e",
    "snapshot",
    "benchmark",
    "fixture",
];

/// Keywords that open a declaration, after modifiers.
const DECLARATION_KEYWORDS: [&str; 15] = [
    "fn",
    "struct",
    "enum",
    "trait",
    "impl",
    "mod",
    "function",
    "class",
    "interface",
    "type",
    "const",
    "def",
    "func",
    "module",
    "namespace",
];

/// Modifiers that may precede a declaration's keyword.
const MODIFIERS: [&str; 14] = [
    "pub",
    "export",
    "default",
    "async",
    "static",
    "public",
    "private",
    "protected",
    "final",
    "abstract",
    "unsafe",
    "extern",
    "declare",
    "inline",
];

/// Whether the question asks about tests, fixtures or benchmarks.
pub(super) fn has_test_intent(question: &[String]) -> bool {
    question
        .iter()
        .any(|word| TEST_INTENT.contains(&words::fold(word).as_ref()))
}

/// Whether `line` opens a declaration (`pub fn`, `class`, `def`, ...): a
/// word there names something, where a word in prose only mentions it.
pub(super) fn is_declaration(line: &str) -> bool {
    let mut rest = line.trim_start();
    loop {
        let (head, tail) = match rest.split_once(|ch: char| ch.is_whitespace() || ch == '<') {
            Some((head, tail)) => (head, tail),
            None => (rest, ""),
        };
        // `pub(crate)` and the like.
        let bare = head.split('(').next().unwrap_or(head);
        if MODIFIERS.contains(&bare) && !tail.is_empty() {
            rest = tail.trim_start();
            continue;
        }
        return !tail.is_empty() && DECLARATION_KEYWORDS.contains(&head);
    }
}

/// The most distinct question words (bits of `held`) that lines within
/// [`WINDOW_LINES`] of each other hold; `lines` ascend by line.
pub(super) fn widest_window(lines: &[(u32, u128)]) -> u32 {
    let mut widest = 0;
    for (at, (start, _)) in lines.iter().enumerate() {
        let mut held = 0_u128;
        for (line, bits) in &lines[at..] {
            if line.saturating_sub(*start) >= WINDOW_LINES {
                break;
            }
            held |= bits;
        }
        widest = widest.max(held.count_ones());
    }
    widest
}

/// The question words (bits, question order) a path holds: the file's stem
/// and its directories, split and folded as file text is.
pub(super) struct PathWords {
    pub(super) stem: u128,
    pub(super) directories: u128,
}

impl PathWords {
    pub(super) fn of(shown: &str, index: &rustc_hash::FxHashMap<String, usize>) -> Self {
        let mut found = Self {
            stem: 0,
            directories: 0,
        };
        let mut parts = shown.rsplit(std::path::is_separator);
        let name = parts.next().unwrap_or_default();
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        found.stem = bits_of(stem, index);
        for directory in parts {
            found.directories |= bits_of(directory, index);
        }
        found
    }

    /// What the path adds to word `at`'s count, for a file holding it.
    pub(super) fn extra(&self, at: usize) -> u32 {
        let bit = 1_u128 << at;
        if self.stem & bit != 0 {
            STEM_WEIGHT
        } else if self.directories & bit != 0 {
            DIRECTORY_WEIGHT
        } else {
            0
        }
    }

    /// How many question words the path holds.
    pub(super) fn distinct(&self) -> u32 {
        (self.stem | self.directories).count_ones()
    }
}

/// The question words (bits) the words of `text` fold to.
fn bits_of(text: &str, index: &rustc_hash::FxHashMap<String, usize>) -> u128 {
    let mut bits = 0_u128;
    for word in words::words(text) {
        if let Some(at) = index.get(words::fold(&word).as_ref()) {
            bits |= 1_u128 << at;
        }
    }
    bits
}

/// What one file's facts scale every word's share by: tests demoted,
/// words held together and close together, and path words that are the
/// question's, rewarded.
pub(super) struct Document {
    /// The file is a test, fixture or benchmark and the question is not
    /// about those.
    pub(super) demoted: bool,
    /// Question words the file holds.
    pub(super) distinct: u32,
    /// Most distinct question words within one window.
    pub(super) window: u32,
    /// Question words the path holds.
    pub(super) in_path: u32,
}

impl Document {
    /// The factor for a question of `asked` words.
    pub(super) fn factor(&self, asked: usize) -> f64 {
        let mut factor = if self.demoted { TEST_FACTOR } else { 1.0 };
        let others = words::as_float(u64::try_from(asked.saturating_sub(1)).unwrap_or(u64::MAX));
        if asked >= 2 {
            let held = words::as_float(u64::from(self.distinct.saturating_sub(1))) / others;
            factor *= 1.0 + 0.35 * held * held;
            if self.window >= 2 {
                factor *= 1.0 + 0.25 * words::as_float(u64::from(self.window - 1)) / others;
            }
        }
        let asked = words::as_float(u64::try_from(asked).unwrap_or(u64::MAX));
        factor * (1.0 + 0.2 * words::as_float(u64::from(self.in_path)) / asked)
    }
}
