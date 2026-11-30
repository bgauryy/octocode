//! In-memory, [`SourceStamp`]-verified case-folded ASCII trigram candidate
//! filter shared by `localSearch` and `astSearch`.
//!
//! Soundness (zero false negatives):
//! - Only regular, settled (`SourceStamp::settled`), NUL-free, non-UTF16-BOM
//!   files passing [`crate::text::sniff`] (`BinaryVerdict::Text`) up to
//!   [`MAX_INDEXED_FILE_BYTES`] are indexed.
//! - Every indexed trigram is packed from three contiguous ASCII bytes
//!   (`< 0x80`, excluding `\r` and `\n`) folded via `u8::to_ascii_lowercase`.
//! - Under Unicode case-insensitive matching (`fold_unicode`), `'k'`/`'K'` and
//!   `'s'`/`'S'` can match non-ASCII `'K'` (`U+212A`) and `'ſ'` (`U+017F`).
//!   Each entry records `ascii_only`; non-ASCII files evaluate only trigrams
//!   free of `'k'` and `'s'` when `fold_unicode` is active.
//! - Every lookup verifies `entry.stamp == current_stamp`; any edit, rename,
//!   or permission change moves `SourceStamp` and misses cleanly.

use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use octocode_io::memo::Memo;
use regex_syntax::hir::literal::{ExtractKind, Extractor};

use crate::stamp::SourceStamp;
use crate::text::{BinaryVerdict, has_utf16_bom, sniff};
use crate::types::{CaseRule, PatternSyntax, SearchOutput, TextSearchOptions};

/// Largest file indexed into [`TRIGRAMS`] (512 KiB).
pub(crate) const MAX_INDEXED_FILE_BYTES: usize = 512 * 1024;

/// Threshold up to which unique trigrams are stored as an exact sorted slice.
const EXACT_TRIGRAM_CAP: usize = 128;

/// Threshold up to which a 1 KiB (8,192-bit) blocked Bloom filter is used;
/// larger files up to [`MAX_INDEXED_FILE_BYTES`] use a 4 KiB (32,768-bit) filter.
const MEDIUM_FILE_BYTES: usize = 32 * 1024;

/// Maximum alternation branches extracted per required literal clause.
const MAX_CLAUSE_ALTERNATIVES: usize = 64;

/// Maximum trigrams sampled per literal alternative.
const MAX_TRIGRAMS_PER_ALT: usize = 8;

static TRIGRAMS: Memo<String, StampedTrigrams> = Memo::new(&crate::memory::MEMORY);
static HAS_ENTRIES: AtomicBool = AtomicBool::new(false);

const FOLD_LUT: [u8; 256] = {
    let mut table = [0xFFu8; 256];
    let mut b = 0u8;
    while b < 128 {
        if b != b'\r' && b != b'\n' {
            let folded = if b >= b'A' && b <= b'Z' { b + 32 } else { b };
            table[b as usize] = folded;
        }
        b += 1;
    }
    table
};

thread_local! {
    static PATH_SCRATCH: RefCell<String> = const { RefCell::new(String::new()) };
}

#[derive(Clone)]
enum Filter {
    Sorted(Box<[u32]>),
    Bloom1K(Box<[u64; 128]>),
    Bloom4K(Box<[u64; 512]>),
}

impl Filter {
    fn weight_bytes(&self) -> usize {
        match self {
            Self::Sorted(items) => items.len().saturating_mul(size_of::<u32>()),
            Self::Bloom1K(_) => 128 * size_of::<u64>(),
            Self::Bloom4K(_) => 512 * size_of::<u64>(),
        }
    }

    #[inline]
    fn may_contain(&self, trigram: u32) -> bool {
        match self {
            Self::Sorted(items) => items.binary_search(&trigram).is_ok(),
            Self::Bloom1K(words) => {
                let (slot, mask) = bloom_probe::<128>(trigram);
                (words[slot] & mask) == mask
            }
            Self::Bloom4K(words) => {
                let (slot, mask) = bloom_probe::<512>(trigram);
                (words[slot] & mask) == mask
            }
        }
    }
}

#[derive(Clone)]
struct StampedTrigrams {
    stamp: SourceStamp,
    ascii_only: bool,
    clean_judged: bool,
    sha256: Option<[u8; 32]>,
    filter: Filter,
}

/// One required disjunction `(alt_0 | alt_1 | ...)`: every match of the query
/// must match at least one alternative in every [`Clause`].
#[derive(Clone, Debug)]
struct Clause {
    /// Trigrams per alternative when ASCII-only or case-sensitive.
    ascii_alts: Box<[Box<[u32]>]>,
    /// Trigrams per alternative avoiding `'k'`/`'s'` for Unicode case-folding
    /// over non-ASCII files (`None` when some alternative has no such trigram).
    unicode_safe_alts: Option<Box<[Box<[u32]>]>>,
}

/// Compiled trigram filter for one `localSearch` or `astSearch` query.
#[derive(Clone, Debug)]
pub(crate) struct TrigramQuery {
    fold_unicode: bool,
    requires_clean_judged: bool,
    clauses: Box<[Clause]>,
}

#[inline]
fn pack_trigram(b0: u8, b1: u8, b2: u8) -> u32 {
    (u32::from(b0.to_ascii_lowercase()) << 16)
        | (u32::from(b1.to_ascii_lowercase()) << 8)
        | u32::from(b2.to_ascii_lowercase())
}

#[inline]
fn bloom_probe<const WORDS: usize>(trigram: u32) -> (usize, u64) {
    let h = u64::from(trigram).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let slot = (h >> 48) as usize & (WORDS - 1);
    let b0 = ((h >> 30) & 63) as u32;
    let b1 = ((h >> 36) & 63) as u32;
    let b2 = ((h >> 42) & 63) as u32;
    (slot, (1u64 << b0) | (1u64 << b1) | (1u64 << b2))
}

#[inline]
fn is_safe_trigram_byte(b: u8, avoid_kelvin_long_s: bool) -> bool {
    b < 0x80
        && b != b'\r'
        && b != b'\n'
        && (!avoid_kelvin_long_s || !matches!(b, b'k' | b'K' | b's' | b'S'))
}

fn extract_literal_trigrams(bytes: &[u8], avoid_kelvin_long_s: bool) -> Option<Box<[u32]>> {
    if bytes.len() < 3 {
        return None;
    }
    let mut all = Vec::new();
    for win in bytes.windows(3) {
        if is_safe_trigram_byte(win[0], avoid_kelvin_long_s)
            && is_safe_trigram_byte(win[1], avoid_kelvin_long_s)
            && is_safe_trigram_byte(win[2], avoid_kelvin_long_s)
        {
            all.push(pack_trigram(win[0], win[1], win[2]));
        }
    }
    if all.is_empty() {
        return None;
    }
    all.sort_unstable();
    all.dedup();
    if all.len() > MAX_TRIGRAMS_PER_ALT {
        let step = all.len() / MAX_TRIGRAMS_PER_ALT;
        let mut sampled = Vec::with_capacity(MAX_TRIGRAMS_PER_ALT);
        for idx in 0..MAX_TRIGRAMS_PER_ALT {
            let pos = if idx + 1 == MAX_TRIGRAMS_PER_ALT {
                all.len() - 1
            } else {
                idx * step
            };
            sampled.push(all[pos]);
        }
        sampled.sort_unstable();
        sampled.dedup();
        return Some(sampled.into_boxed_slice());
    }
    Some(all.into_boxed_slice())
}

fn build_clause<'a>(
    literals: impl IntoIterator<Item = &'a [u8]>,
    fold_unicode: bool,
) -> Option<Clause> {
    let mut ascii_alts = Vec::new();
    let mut unicode_alts = fold_unicode.then(Vec::new);
    for lit in literals {
        if ascii_alts.len() >= MAX_CLAUSE_ALTERNATIVES {
            return None;
        }
        ascii_alts.push(extract_literal_trigrams(lit, false)?);
        if let Some(u_alts) = &mut unicode_alts {
            match extract_literal_trigrams(lit, true) {
                Some(tris) => u_alts.push(tris),
                None => unicode_alts = None,
            }
        }
    }
    if ascii_alts.is_empty() {
        return None;
    }
    Some(Clause {
        ascii_alts: ascii_alts.into_boxed_slice(),
        unicode_safe_alts: unicode_alts.map(Vec::into_boxed_slice),
    })
}

fn build_filter(bytes: &[u8]) -> Filter {
    if bytes.len() <= 2048 {
        let mut exact = Vec::with_capacity(bytes.len());
        for win in bytes.windows(3) {
            let f0 = FOLD_LUT[win[0] as usize];
            let f1 = FOLD_LUT[win[1] as usize];
            let f2 = FOLD_LUT[win[2] as usize];
            if (f0 | f1 | f2) != 0xFF {
                exact.push((u32::from(f0) << 16) | (u32::from(f1) << 8) | u32::from(f2));
            }
        }
        exact.sort_unstable();
        exact.dedup();
        if exact.len() <= EXACT_TRIGRAM_CAP {
            return Filter::Sorted(exact.into_boxed_slice());
        }
        let mut words = Box::new([0u64; 128]);
        for tri in exact {
            let (slot, mask) = bloom_probe::<128>(tri);
            words[slot] |= mask;
        }
        return Filter::Bloom1K(words);
    }
    if bytes.len() <= MEDIUM_FILE_BYTES {
        let mut words = Box::new([0u64; 128]);
        for win in bytes.windows(3) {
            let f0 = FOLD_LUT[win[0] as usize];
            let f1 = FOLD_LUT[win[1] as usize];
            let f2 = FOLD_LUT[win[2] as usize];
            if (f0 | f1 | f2) != 0xFF {
                let tri = (u32::from(f0) << 16) | (u32::from(f1) << 8) | u32::from(f2);
                let (slot, mask) = bloom_probe::<128>(tri);
                words[slot] |= mask;
            }
        }
        Filter::Bloom1K(words)
    } else {
        let mut words = Box::new([0u64; 512]);
        for win in bytes.windows(3) {
            let f0 = FOLD_LUT[win[0] as usize];
            let f1 = FOLD_LUT[win[1] as usize];
            let f2 = FOLD_LUT[win[2] as usize];
            if (f0 | f1 | f2) != 0xFF {
                let tri = (u32::from(f0) << 16) | (u32::from(f1) << 8) | u32::from(f2);
                let (slot, mask) = bloom_probe::<512>(tri);
                words[slot] |= mask;
            }
        }
        Filter::Bloom4K(words)
    }
}

fn with_path_key<R>(path: &Path, f: impl FnOnce(&str) -> R) -> Option<R> {
    if let Some(s) = path.to_str() {
        return Some(f(s));
    }
    PATH_SCRATCH.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.clear();
        buf.push_str(&path.to_string_lossy());
        Some(f(buf.as_str()))
    })
}

/// Fast in-memory check whether [`TRIGRAMS`] already holds `(path, settled)`
/// with at least the requested capabilities.
#[must_use]
pub(crate) fn has_entry(path: &Path, settled: SourceStamp, need_clean_judged: bool) -> bool {
    if !HAS_ENTRIES.load(Ordering::Relaxed) {
        return false;
    }
    with_path_key(path, |key| {
        TRIGRAMS.get(key).is_some_and(|hit| {
            hit.value.stamp == settled && (!need_clean_judged || hit.value.clean_judged)
        })
    })
    .unwrap_or(false)
}

/// Record a settled, regular file's bytes in [`TRIGRAMS`] when eligible.
pub(crate) fn record_bytes(
    path: &Path,
    settled: SourceStamp,
    bytes: &[u8],
    sha256: Option<[u8; 32]>,
) {
    record_bytes_inner(path, settled, bytes, sha256, false);
}

/// Record a settled, regular file proven clean by [`SourceJudge`] (`masked == 0`).
pub(crate) fn record_clean_judged(path: &Path, settled: SourceStamp, bytes: &[u8]) {
    record_bytes_inner(path, settled, bytes, None, true);
}

fn record_bytes_inner(
    path: &Path,
    settled: SourceStamp,
    bytes: &[u8],
    sha256: Option<[u8; 32]>,
    clean_judged: bool,
) {
    if bytes.len() > MAX_INDEXED_FILE_BYTES
        || bytes.len() as u64 != settled.size
        || has_utf16_bom(bytes)
        || memchr::memchr(0, bytes).is_some()
        || sniff(bytes) != BinaryVerdict::Text
    {
        return;
    }
    let Some((existing_keep, merged_clean, merged_sha)) = with_path_key(path, |key| {
        if let Some(hit) = TRIGRAMS.get(key)
            && hit.value.stamp == settled
        {
            let has_sha = sha256.is_none() || hit.value.sha256.is_some();
            let has_clean = !clean_judged || hit.value.clean_judged;
            return (
                has_sha && has_clean,
                hit.value.clean_judged || clean_judged,
                sha256.or(hit.value.sha256),
            );
        }
        (false, clean_judged, sha256)
    }) else {
        return;
    };
    if existing_keep {
        return;
    }
    let filter = build_filter(bytes);
    let key = path.to_string_lossy().into_owned();
    let weight = key
        .len()
        .saturating_add(size_of::<StampedTrigrams>())
        .saturating_add(filter.weight_bytes());
    let _ = TRIGRAMS.insert(
        key,
        StampedTrigrams {
            stamp: settled,
            ascii_only: bytes.is_ascii(),
            clean_judged: merged_clean,
            sha256: merged_sha,
            filter,
        },
        weight,
        None,
    );
    HAS_ENTRIES.store(true, Ordering::Relaxed);
}

impl StampedTrigrams {
    fn admits(&self, query: &TrigramQuery) -> bool {
        for clause in &query.clauses {
            let alts = if !query.fold_unicode || self.ascii_only {
                Some(&clause.ascii_alts)
            } else {
                clause.unicode_safe_alts.as_ref()
            };
            let Some(alts) = alts else {
                continue;
            };
            let clause_hit = alts
                .iter()
                .any(|alt| alt.iter().all(|tri| self.filter.may_contain(*tri)));
            if !clause_hit {
                return false;
            }
        }
        true
    }
}

impl TrigramQuery {
    /// Build a [`TrigramQuery`] for a `localSearch` walk when sound.
    #[must_use]
    pub(crate) fn for_text_search(
        opts: &TextSearchOptions,
        spelled: &str,
        judge_gated: bool,
        pattern_avoids_written: bool,
    ) -> Option<Self> {
        let requires_clean_judged = opts.count_masked;
        if opts.invert_match.unwrap_or(false)
            || opts.output == SearchOutput::FilesWithoutMatch
            || opts.syntax == PatternSyntax::Pcre2
            || (!requires_clean_judged && opts.judge.is_some() && !judge_gated)
            || (requires_clean_judged && !pattern_avoids_written)
        {
            return None;
        }
        let fold_default = opts.case != CaseRule::Sensitive;
        let mut clauses = Vec::new();
        let mut fold_unicode = fold_default;

        if opts.syntax == PatternSyntax::Literal {
            if let Some(clause) =
                build_clause(std::iter::once(opts.pattern.as_bytes()), fold_unicode)
            {
                clauses.push(clause);
            }
        } else if let Some((clause, had_caseless_group)) =
            extract_regex_clause(opts, spelled, fold_default)
        {
            fold_unicode |= had_caseless_group;
            clauses.push(clause);
        }

        if opts.judge.is_none()
            && let Some(required_terms) = &opts.file_contains_all
        {
            for term in required_terms {
                if let Some(clause) = build_clause(std::iter::once(term.as_bytes()), fold_unicode) {
                    clauses.push(clause);
                }
            }
        }

        (!clauses.is_empty()).then(|| Self {
            fold_unicode,
            requires_clean_judged,
            clauses: clauses.into_boxed_slice(),
        })
    }

    /// Build a case-sensitive [`TrigramQuery`] from CNF literal groups
    /// (`AnchorFilter` in `astSearch`).
    #[must_use]
    pub(crate) fn for_anchor_groups(groups: &[&[String]]) -> Option<Self> {
        let mut clauses = Vec::new();
        for group in groups {
            if group.is_empty() || group.iter().any(String::is_empty) {
                continue;
            }
            if let Some(clause) = build_clause(group.iter().map(String::as_bytes), false) {
                clauses.push(clause);
            }
        }
        (!clauses.is_empty()).then(|| Self {
            fold_unicode: false,
            requires_clean_judged: false,
            clauses: clauses.into_boxed_slice(),
        })
    }

    /// True when [`TRIGRAMS`] holds an entry for `(path, stamp)` that proves
    /// no match of `self` can occur in the file.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn proven_absent(&self, path: &Path, stamp: SourceStamp) -> bool {
        if !HAS_ENTRIES.load(Ordering::Relaxed) {
            return false;
        }
        with_path_key(path, |key| {
            TRIGRAMS.get(key).is_some_and(|hit| {
                hit.value.stamp == stamp
                    && (!self.requires_clean_judged || hit.value.clean_judged)
                    && !hit.value.admits(self)
            })
        })
        .unwrap_or(false)
    }

    /// Probes [`TRIGRAMS`] in memory first (zero syscalls on miss or candidate
    /// hit); only when an indexed entry rejects `self` does it verify `path`'s
    /// current [`SourceStamp`] (reusing `known_stamp` when already read, else
    /// calling `symlink_metadata` once), returning `(file_len, verified_stamp)`.
    #[must_use]
    pub(crate) fn proven_absent_stat_or_known(
        &self,
        path: &Path,
        known_stamp: Option<SourceStamp>,
    ) -> Option<(u64, SourceStamp)> {
        if !HAS_ENTRIES.load(Ordering::Relaxed) {
            return None;
        }
        let expected_stamp = with_path_key(path, |key| {
            let hit = TRIGRAMS.get(key)?;
            ((!self.requires_clean_judged || hit.value.clean_judged) && !hit.value.admits(self))
                .then_some(hit.value.stamp)
        })??;
        if let Some(current) = known_stamp {
            return (current == expected_stamp).then_some((current.size, current));
        }
        let meta = std::fs::symlink_metadata(path).ok()?;
        if !meta.file_type().is_file() {
            return None;
        }
        let current = SourceStamp::of(&meta)?;
        (current == expected_stamp).then_some((meta.len(), current))
    }

    /// When [`TRIGRAMS`] holds an entry with cached SHA-256 for `(path, stamp)`
    /// that proves `self` absent, returns its lowercase hex digest.
    #[must_use]
    pub(crate) fn proven_absent_digest(&self, path: &Path, stamp: SourceStamp) -> Option<String> {
        if !HAS_ENTRIES.load(Ordering::Relaxed) {
            return None;
        }
        let bytes = with_path_key(path, |key| {
            let hit = TRIGRAMS.get(key)?;
            (hit.value.stamp == stamp && !hit.value.admits(self))
                .then_some(hit.value.sha256)
                .flatten()
        })??;
        Some(hex_lower(&bytes))
    }
}

pub(crate) fn hex_lower(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn extract_regex_clause(
    opts: &TextSearchOptions,
    spelled: &str,
    fold_default: bool,
) -> Option<(Clause, bool)> {
    let multiline = opts.multiline.unwrap_or(false);
    let mut ast = regex_syntax::ast::parse::Parser::new()
        .parse(spelled)
        .ok()?;
    let caseless_groups = strip_case_flags(&mut ast);
    let fold = fold_default || caseless_groups;
    let hir = regex_syntax::hir::translate::TranslatorBuilder::new()
        .multi_line(true)
        .dot_matches_new_line(multiline && opts.multiline_dotall.unwrap_or(false))
        .utf8(false)
        .build()
        .translate(spelled, &ast)
        .ok()?;
    let mut extractor = Extractor::new();
    let prefix = extractor.kind(ExtractKind::Prefix).extract(&hir);
    if let Some(lits) = prefix.literals()
        && let Some(clause) = build_clause_from_hir_lits(lits, fold)
    {
        return Some((clause, caseless_groups));
    }
    let suffix = extractor.kind(ExtractKind::Suffix).extract(&hir);
    let lits = suffix.literals()?;
    let clause = build_clause_from_hir_lits(lits, fold)?;
    Some((clause, caseless_groups))
}

fn build_clause_from_hir_lits(
    lits: &[regex_syntax::hir::literal::Literal],
    fold_unicode: bool,
) -> Option<Clause> {
    if lits.is_empty() || lits.len() > MAX_CLAUSE_ALTERNATIVES {
        return None;
    }
    let mut trimmed = Vec::with_capacity(lits.len());
    for lit in lits {
        let bytes = lit.as_bytes();
        let valid = match std::str::from_utf8(bytes) {
            Ok(s) => s.as_bytes(),
            Err(err) => &bytes[..err.valid_up_to()],
        };
        if valid.len() < 3 {
            return None;
        }
        trimmed.push(valid);
    }
    build_clause(trimmed, fold_unicode)
}

fn strip_case_flags(ast: &mut regex_syntax::ast::Ast) -> bool {
    use regex_syntax::ast::{Ast, Flag, Flags, FlagsItemKind, GroupKind};
    fn drop_case(flags: &mut Flags) -> bool {
        let before = flags.items.len();
        flags
            .items
            .retain(|item| item.kind != FlagsItemKind::Flag(Flag::CaseInsensitive));
        if flags
            .items
            .last()
            .is_some_and(|item| item.kind == FlagsItemKind::Negation)
        {
            flags.items.pop();
        }
        flags.items.len() != before
    }
    match ast {
        Ast::Flags(set) => drop_case(&mut set.flags),
        Ast::Group(group) => {
            let flagged = match &mut group.kind {
                GroupKind::NonCapturing(flags) => drop_case(flags),
                GroupKind::CaptureIndex(_) | GroupKind::CaptureName { .. } => false,
            };
            strip_case_flags(&mut group.ast) | flagged
        }
        Ast::Repetition(rep) => strip_case_flags(&mut rep.ast),
        Ast::Alternation(alt) => alt
            .asts
            .iter_mut()
            .fold(false, |acc, sub| strip_case_flags(sub) | acc),
        Ast::Concat(cat) => cat
            .asts
            .iter_mut()
            .fold(false, |acc, sub| strip_case_flags(sub) | acc),
        Ast::Empty(_)
        | Ast::Literal(_)
        | Ast::Dot(_)
        | Ast::Assertion(_)
        | Ast::ClassUnicode(_)
        | Ast::ClassPerl(_)
        | Ast::ClassBracketed(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_stamp(size: u64, mtime: u64) -> SourceStamp {
        SourceStamp {
            size,
            modified_ns: mtime,
            changed_ns: mtime,
            inode: 42,
        }
    }

    #[test]
    fn sorted_and_bloom_filters_never_falsely_reject_present_trigrams_and_invalidate_on_stamp() {
        for len in [256usize, 8192, 65536] {
            let mut content = format!("pub const SCAN_TIME_BUDGET_{len}: usize = 1;\n");
            while content.len() < len {
                content.push_str("fn filler_line_alpha_beta_gamma() { let value = 12345; }\n");
            }
            let path_buf = std::path::PathBuf::from(format!("/virtual/trigram_test_{len}.rs"));
            let stamp = dummy_stamp(content.len() as u64, 1_000_000);
            let digest = [0xabu8; 32];
            record_bytes(&path_buf, stamp, content.as_bytes(), Some(digest));

            let present_opts = TextSearchOptions {
                pattern: format!("scan_time_budget_{len}"),
                syntax: PatternSyntax::Literal,
                case: CaseRule::Insensitive,
                ..TextSearchOptions::default()
            };
            let present_q =
                TrigramQuery::for_text_search(&present_opts, &present_opts.pattern, true, true)
                    .expect("present query");
            assert!(
                !present_q.proven_absent(&path_buf, stamp),
                "present case-insensitive literal must never be proven absent (len={len})"
            );

            let absent_opts = TextSearchOptions {
                pattern: "UNSEEN_IDENTIFIER_XYZ_999".to_owned(),
                syntax: PatternSyntax::Literal,
                case: CaseRule::Sensitive,
                ..TextSearchOptions::default()
            };
            let absent_q =
                TrigramQuery::for_text_search(&absent_opts, &absent_opts.pattern, true, true)
                    .expect("absent query");
            assert!(
                absent_q.proven_absent(&path_buf, stamp),
                "absent identifier should be rejected (len={len})"
            );

            let masked_opts = TextSearchOptions {
                count_masked: true,
                ..absent_opts.clone()
            };
            let masked_q =
                TrigramQuery::for_text_search(&masked_opts, &masked_opts.pattern, false, true)
                    .expect("count_masked query when pattern avoids written text");
            assert!(
                !masked_q.proven_absent(&path_buf, stamp),
                "unjudged trigram entry must not skip when count_masked is required"
            );
            record_clean_judged(&path_buf, stamp, content.as_bytes());
            assert!(
                masked_q.proven_absent(&path_buf, stamp),
                "clean-judged trigram entry skips safely even when count_masked is true"
            );

            let anchor_q =
                TrigramQuery::for_anchor_groups(&[&["UNSEEN_IDENTIFIER_XYZ_999".to_owned()]])
                    .expect("anchor query");
            assert_eq!(
                anchor_q.proven_absent_digest(&path_buf, stamp).as_deref(),
                Some("abababababababababababababababababababababababababababababababab")
            );

            let newer_stamp = dummy_stamp(content.len() as u64, 2_000_000);
            assert!(
                !absent_q.proven_absent(&path_buf, newer_stamp),
                "modified stamp must miss the trigram memo"
            );
        }
    }

    #[test]
    fn kelvin_and_long_s_never_cause_false_negatives_in_unicode_files() {
        let unicode_source = "// unit: \u{212A}elvin and ma\u{017F}s measurement\n";
        let path = Path::new("/virtual/kelvin_long_s.rs");
        let stamp = dummy_stamp(unicode_source.len() as u64, 777);
        record_bytes(path, stamp, unicode_source.as_bytes(), None);

        for needle in ["kelvin", "KELVIN", "mass", "MASS"] {
            let opts = TextSearchOptions {
                pattern: needle.to_owned(),
                syntax: PatternSyntax::Literal,
                case: CaseRule::Insensitive,
                ..TextSearchOptions::default()
            };
            if let Some(q) = TrigramQuery::for_text_search(&opts, needle, true, true) {
                assert!(
                    !q.proven_absent(path, stamp),
                    "Unicode Kelvin/Long-S match '{needle}' must never be falsely rejected"
                );
            }
        }
    }

    #[test]
    fn short_branch_in_alternation_disables_trigram_clause() {
        let opts = TextSearchOptions {
            pattern: "(?:ab)|(?:SCAN_TIME_BUDGET)".to_owned(),
            syntax: PatternSyntax::Regex,
            case: CaseRule::Sensitive,
            ..TextSearchOptions::default()
        };
        assert!(
            TrigramQuery::for_text_search(&opts, &opts.pattern, true, true).is_none(),
            "a 2-byte alternation branch cannot be filtered by trigrams"
        );

        let multi_opts = TextSearchOptions {
            pattern: "(?:SCAN_TIME_BUDGET)|(?:MAX_OPEN_DOCUMENTS)".to_owned(),
            syntax: PatternSyntax::Regex,
            case: CaseRule::Sensitive,
            ..TextSearchOptions::default()
        };
        assert!(
            TrigramQuery::for_text_search(&multi_opts, &multi_opts.pattern, true, true).is_some(),
            "all >=3-byte alternation branches produce a valid trigram clause"
        );
    }
}
