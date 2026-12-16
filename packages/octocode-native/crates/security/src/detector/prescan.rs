//! The literal prescan: the cheap gate that picks a text's candidate
//! patterns before any pattern regex compiles.

use super::super::patterns::PATTERN_COUNT;
use super::gates;
use aho_corasick::{AhoCorasick, AhoCorasickBuilder, AhoCorasickKind};
use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// Literal prescan — the cheap gate in front of regex compilation.
//
// Compiling every pattern up front (a 309-branch RegexSet DFA plus 309
// individual regexes) costs ~250-800 ms on the first sanitize call, a tax
// every fresh process would pay even for entirely clean content. The prescan
// avoids it:
//
//   1. At build time (`build.rs`), extract every pattern's gate via
//      regex-syntax HIR: its *required prefix literals*, else literals its
//      structure requires inside every match. A pattern gates on its
//      literals only when extraction proves the set is finite and every
//      literal is a meaningful anchor (>= 3 bytes).
//   2. At first call, build ONE case-insensitive aho-corasick automaton over
//      those literals.
//   3. Per call: scan content once with aho-corasick; only patterns whose
//      literal appears, plus the fallback patterns whose weak gate
//      (`gates::FALLBACK_GATES`) occurs in the content or that have none, get
//      their regex compiled (lazily, once per process) and confirmed with
//      is_match.
//
// Correctness invariant: for a gated pattern, "regex matches content" implies
// "content contains one of its gate literals" (a match begins with a prefix
// literal, and contains a match of every concatenated part, of one branch of
// an alternation, and of a repetition's body when its minimum is one), and
// patterns are parsed with their flags, so a `(?i)` pattern's literals carry
// every Unicode case variant its regex matches (`ſ` for `s`); the automaton
// is ASCII-case-insensitive over literals stored lowercased. A fallback
// pattern's weak gate obeys the same invariant with exact bytes; a fallback
// pattern with no provable literal at all (a pure entropy shape) is ALWAYS a
// candidate — it is never gated out.
// ---------------------------------------------------------------------------

/// One automaton over every gated pattern's literals; its pattern id indexes
/// `gates::GATE_LITERALS`.
static PRESCAN: LazyLock<AhoCorasick> = LazyLock::new(|| automaton(AhoCorasickKind::DFA));

/// The automaton over the gate literals. Overlapping search runs no
/// prefilter, so every byte of every text goes through it: a DFA does one
/// table lookup per byte where the contiguous NFA walks failure links.
/// Both kinds report identical matches (`dfa_matches_the_nfa` pins it).
fn automaton(kind: AhoCorasickKind) -> AhoCorasick {
    // Aho-Corasick over a fixed literal set cannot fail to build.
    #[expect(
        clippy::expect_used,
        reason = "built from static patterns, valid by construction"
    )]
    AhoCorasickBuilder::new()
        .kind(Some(kind))
        .ascii_case_insensitive(true)
        .build(gates::GATE_LITERALS.iter().map(|(literal, _)| literal))
        .expect("prescan literal automaton must build")
}

/// A set of pattern indices, one bit per pattern, kept on the stack: picking
/// a text's candidates allocates nothing.
#[derive(Clone, Copy, Default)]
pub(super) struct PatternSet([u64; PATTERN_COUNT.div_ceil(64)]);

impl PatternSet {
    pub(super) fn insert(&mut self, idx: usize) {
        self.0[idx / 64] |= 1 << (idx % 64);
    }

    /// The members, in canonical pattern order.
    pub(super) fn iter(self) -> impl Iterator<Item = usize> {
        self.0.into_iter().enumerate().flat_map(|(at, word)| {
            let mut rest = word;
            std::iter::from_fn(move || {
                (rest != 0).then(|| {
                    let bit = rest.trailing_zeros() as usize;
                    rest &= rest - 1;
                    at * 64 + bit
                })
            })
        })
    }
}

/// Candidate patterns for `content`: gated patterns whose literal appears,
/// plus the always-on fallback bucket. Callers confirm each with the real
/// pattern regex (compiled lazily, only for candidates), so they still see
/// exact match semantics.
pub(super) fn prescan_candidates(content: &str) -> PatternSet {
    let mut candidates = PatternSet::default();
    // Overlapping scan: a literal nested inside another match span must still
    // register its own pattern, or that pattern would be silently gated out.
    for hit in PRESCAN.find_overlapping_iter(content) {
        candidates.insert(gates::GATE_LITERALS[hit.pattern().as_usize()].1);
    }
    // A fallback pattern has no prefix literal, but may still require some text
    // in every match (its weak gate): without that text its regex cannot match.
    for (idx, gate) in WEAK_GATES.iter() {
        if gate.admits(content.as_bytes()) {
            candidates.insert(*idx);
        }
    }
    candidates
}

/// A fallback pattern's weak gate: whether a text holds one of its needles,
/// byte for byte. Only that some needle occurs matters, so the first match
/// decides; which needle, or where, never does.
enum WeakGate {
    /// No needle: the pattern is always a candidate.
    Always,
    /// One needle: a `memmem` search, in `memchr`'s own compiled code,
    /// vectorized for any needle length.
    One(memchr::memmem::Finder<'static>),
    /// Several needles: one automaton over all of them, so a text that lacks
    /// every one costs one pass over it instead of a pass per needle.
    Any(AhoCorasick),
}

impl WeakGate {
    fn of(needles: &[&'static str]) -> Self {
        match needles {
            [] => Self::Always,
            [needle] => Self::One(memchr::memmem::Finder::new(needle.as_bytes())),
            several => {
                // Exact-byte needles from the pattern table cannot fail to build.
                #[expect(
                    clippy::expect_used,
                    reason = "built from static patterns, valid by construction"
                )]
                let automaton = AhoCorasickBuilder::new()
                    .build(several)
                    .expect("weak-gate automaton must build");
                Self::Any(automaton)
            }
        }
    }

    fn admits(&self, text: &[u8]) -> bool {
        match self {
            Self::Always => true,
            Self::One(finder) => finder.find(text).is_some(),
            Self::Any(automaton) => automaton.is_match(text),
        }
    }
}

/// Each fallback pattern with its weak gate, built once: no searcher is
/// built per text.
static WEAK_GATES: LazyLock<Vec<(usize, WeakGate)>> = LazyLock::new(|| {
    gates::FALLBACK_GATES
        .iter()
        .map(|&(idx, needles)| (idx, WeakGate::of(needles)))
        .collect()
});

#[cfg(test)]
pub(super) mod tests;
