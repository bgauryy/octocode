//! The compiled forms of each secret pattern, and the search caches a scan
//! runs them with.
//!
//! A pattern's Unicode classes are most of the detector's memory: `[\\w-]{80,120}`
//! expands a Unicode class 120 times (6.6 MB for one pattern, against 19 KB in
//! ASCII). The two forms of `\\w`, `\\d` and `\\s` hold the same ASCII members, and
//! disagree only on the characters outside ASCII that the Unicode classes hold:
//! letters, marks, digits, connector punctuation and spaces. So each pattern
//! compiles up to twice: the ASCII form serves any text that holds none of those
//! characters (all-ASCII text, and text whose other characters are symbols,
//! punctuation or emoji such as `…`, `→` or `✓`), and any other text gets the full
//! form ([`Classes::of`]). Serving such a text from the ASCII form would leak
//! secrets: a token with one accented letter, or a key name or spacing outside
//! ASCII, stops matching.
//!
//! Every thread searches the one compiled regex of a pattern, each search with
//! a cache of its own: its lazy DFAs' tables, sized by the pattern's NFA states
//! when the cache is made, and the states they build as they search. A search
//! takes a cache of its pattern from the process's pool ([`CACHES`]) and puts it
//! back when it ends, so a later search of the pattern, on any thread, in this
//! call or a later one, runs with the states earlier searches built, and a
//! pattern holds only as many caches as searches of it ever ran at once, at most
//! one per core of the host.
use super::super::patterns::PATTERNS;
use regex_automata::meta::{self, Cache, Regex};
use regex_automata::util::syntax;
use regex_syntax::hir::{Class, HirKind};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};

type Cells = LazyLock<Vec<OnceLock<Regex>>>;

/// Lazily-compiled per-pattern Regex instances (compile on first use per index).
/// Sized from `PATTERNS.len()` — never a hardcoded count — so the cell table
/// can never be shorter than the pattern set it indexes.
static FULL_CELLS: Cells = LazyLock::new(|| (0..PATTERNS.len()).map(|_| OnceLock::new()).collect());
static ASCII_CELLS: Cells =
    LazyLock::new(|| (0..PATTERNS.len()).map(|_| OnceLock::new()).collect());

/// Which patterns actually rewrite `\w`, `\d` or `\s`: any pattern whose
/// full and ASCII spellings are identical shares its ASCII regex and handle.
static NEEDS_UNICODE: LazyLock<Box<[bool]>> = LazyLock::new(|| {
    PATTERNS
        .iter()
        .map(|pattern| {
            let full = ascii_word_boundaries(pattern.regex);
            ascii_classes(&full) != full
        })
        .collect()
});

/// Rewrite Unicode `\\b` to ASCII `(?-u:\\b)`. A Unicode word boundary makes the
/// regex crate abandon its fast DFA on any non-ASCII haystack (12–20× slower on
/// multi-MB files). The ASCII boundary also fires next to non-ASCII letters, so
/// it only widens redaction around the ASCII token shapes these patterns match.
pub(super) fn ascii_word_boundaries(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut chars = pattern.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('b') => out.push_str("(?-u:\\b)"),
            Some(escaped) => {
                out.push('\\');
                out.push(escaped);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `pattern` with `\\w`, `\\d` and `\\s` spelled by their ASCII members, inside a
/// class or out. Negated forms stay: on ASCII text they already agree.
pub(super) fn ascii_classes(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 32);
    let mut chars = pattern.chars();
    let mut class_depth = 0usize;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let members = match chars.next() {
                    Some('w') => "0-9A-Za-z_",
                    Some('d') => "0-9",
                    Some('s') => "\\t\\n\\x0B\\x0C\\r ",
                    Some(escaped) => {
                        out.push('\\');
                        out.push(escaped);
                        continue;
                    }
                    None => {
                        out.push('\\');
                        continue;
                    }
                };
                if class_depth > 0 {
                    out.push_str(members);
                } else {
                    out.push('[');
                    out.push_str(members);
                    out.push(']');
                }
            }
            '[' => {
                class_depth += 1;
                out.push(ch);
            }
            ']' => {
                class_depth = class_depth.saturating_sub(1);
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// The source of `pattern`'s ASCII form.
pub(super) fn ascii_source(pattern: &str) -> String {
    ascii_classes(&ascii_word_boundaries(pattern))
}

fn compiled(cells: &'static Cells, idx: usize, source: impl FnOnce() -> String) -> &'static Regex {
    // Built-in pattern strings are constants validated by the pattern tests; a
    // compile failure is a build-time bug, not a runtime condition.
    #[expect(
        clippy::expect_used,
        reason = "built-in patterns are valid by construction"
    )]
    // CRLF mode: a multi-line `$` also ends a line before `\r\n`, so a value
    // in a CRLF file ends where it does in an LF one.
    cells[idx].get_or_init(|| {
        builder(LAZY_DFA_BYTES)
            .build(&source())
            .expect(PATTERNS[idx].name)
    })
}

/// Each search cache's lazy DFA, at most: the engine's default, and large
/// enough that every pattern searches with one and keeps its states. A cache
/// too small for a pattern's states leaves it to the PikeVM on every text (the
/// labelled assignments' at 256 KiB: 1.85 s against 0.15 s on 6 MB of this
/// repository's source), or drops and builds them again as it reads (the token
/// assignment's at 1 MiB: 340 ms against 276 ms on 112 MB of package sources).
/// The matches are the same. The cache grows only as a search builds states, so
/// only the few patterns that need this much hold it.
pub(super) const LAZY_DFA_BYTES: usize = 2 * 1024 * 1024;

/// The NFA size a pattern may compile to: the `regex` crate's default.
const NFA_BYTES: usize = 10 * (1 << 20);

/// The builder of a pattern's regex, with a lazy DFA cache of `dfa_bytes` at
/// most: configured as the `regex` crate configures a `Regex` (leftmost-first,
/// UTF-8, no empty match inside a character), plus CRLF mode, so a pattern
/// matches what it matched through that crate.
pub(super) fn builder(dfa_bytes: usize) -> meta::Builder {
    let mut builder = meta::Builder::new();
    builder
        .configure(
            meta::Config::new()
                .match_kind(regex_automata::MatchKind::LeftmostFirst)
                .utf8_empty(true)
                .nfa_size_limit(Some(NFA_BYTES))
                .hybrid_cache_capacity(dfa_bytes),
        )
        .syntax(syntax::Config::new().utf8(true).crlf(true));
    builder
}

/// The full Regex of pattern `idx`, for any text.
pub(super) fn pattern_regex(idx: usize) -> &'static Regex {
    if !NEEDS_UNICODE[idx] {
        return ascii_pattern_regex(idx);
    }
    compiled(&FULL_CELLS, idx, || {
        ascii_word_boundaries(PATTERNS[idx].regex)
    })
}

/// The ASCII Regex of pattern `idx`. It answers exactly for a text that
/// [`Classes::of`] sends to it.
pub(super) fn ascii_pattern_regex(idx: usize) -> &'static Regex {
    compiled(&ASCII_CELLS, idx, || ascii_source(PATTERNS[idx].regex))
}

/// The characters outside ASCII that the full form's `\\w`, `\\d` or `\\s` holds,
/// as sorted ranges: the only characters on which the two forms of a class
/// disagree. Parsed by the syntax crate the patterns compile with, so it is the
/// set they compile to. Were it ever unreadable, every character outside ASCII
/// counts, and such a text gets the full form, as it always may.
static UNICODE_CLASS_MEMBERS: LazyLock<Vec<(char, char)>> = LazyLock::new(|| {
    match regex_syntax::parse(r"[[\w\d\s]--[\x00-\x7F]]").map(regex_syntax::hir::Hir::into_kind) {
        Ok(HirKind::Class(Class::Unicode(class))) => class
            .ranges()
            .iter()
            .map(|range| (range.start(), range.end()))
            .collect(),
        _ => vec![('\u{80}', char::MAX)],
    }
});

/// Whether `ch` is a character on which the two forms of a class disagree.
fn is_unicode_class_member(ch: char) -> bool {
    UNICODE_CLASS_MEMBERS
        .binary_search_by(|&(start, end)| {
            if end < ch {
                std::cmp::Ordering::Less
            } else if start > ch {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// The compiled form of the patterns that answers exactly for one text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Classes {
    /// Every pattern's ASCII form.
    Ascii,
    /// Every pattern's full form.
    Unicode,
}

impl Classes {
    /// The cheapest form that answers exactly for `haystack`: the ASCII one
    /// unless `haystack` holds a character on which the forms disagree.
    pub(super) fn of(haystack: &str) -> Self {
        // An all-ASCII text is told a word at a time; any other is read once,
        // each character outside ASCII looked up.
        if haystack.is_ascii()
            || !haystack
                .chars()
                .any(|ch| !ch.is_ascii() && is_unicode_class_member(ch))
        {
            Self::Ascii
        } else {
            Self::Unicode
        }
    }

    /// Pattern `idx` compiled in this form, shared by every thread.
    pub(super) fn regex(self, idx: usize) -> &'static Regex {
        match self {
            Self::Ascii => ascii_pattern_regex(idx),
            Self::Unicode => pattern_regex(idx),
        }
    }

    /// The form pattern `idx` is searched in for a text this form serves: a
    /// pattern without Unicode classes has only its ASCII form.
    fn effective(self, idx: usize) -> Self {
        if self == Self::Unicode && NEEDS_UNICODE[idx] {
            Self::Unicode
        } else {
            Self::Ascii
        }
    }
}

/// What a scan searches pattern `idx` with, in the form `classes` serves: the
/// regex, and a cache made from that regex.
pub(super) trait Search {
    fn search(&mut self, classes: Classes, idx: usize) -> (&Regex, &mut Cache);
}

/// The caches of one pattern in one form that no search holds now, each with
/// the bytes it counts against the budget ([`KeptBytes`]).
type Kept = Mutex<Vec<(Cache, usize)>>;

/// What the search caches kept between scans count against
/// ([`on_kept_caches`]).
#[derive(Clone, Copy, Debug)]
pub struct KeptBytes {
    /// Count `bytes` more kept; `false` when they do not fit, and the cache is
    /// dropped instead of kept.
    pub admit: fn(usize) -> bool,
    /// Count `bytes` no longer kept.
    pub release: fn(usize),
}

static KEPT_BYTES: OnceLock<KeptBytes> = OnceLock::new();

/// Count the search caches the detector keeps between scans against `budget`:
/// the binary's memory budget, which other holders give way to. Set once,
/// before the first scan; a later call is ignored. Unset, each pattern keeps
/// at most one cache per core and nothing more bounds them.
pub fn on_kept_caches(budget: KeptBytes) {
    let _ = KEPT_BYTES.set(budget);
}

fn process_budget() -> Option<KeptBytes> {
    KEPT_BYTES.get().copied()
}

/// The search caches kept between searches, by form and pattern: a search
/// takes one of its pattern's kept caches, or makes one when none is free, and
/// puts it back when it ends, unless it panicked. A pattern keeps at most one
/// cache per core: more searches than that never run in parallel on the host,
/// so a cache past it is dropped. Each kept cache counts its bytes against the
/// pool's budget, which may refuse it: then it is dropped too.
pub(super) struct CachePool {
    kept: LazyLock<[Vec<Kept>; 2]>,
    budget: fn() -> Option<KeptBytes>,
    /// The caches made so far.
    #[cfg(test)]
    made: std::sync::atomic::AtomicUsize,
}

/// The process's pool: every scan of [`super::secret_spans_in`] searches through it.
pub(super) static CACHES: CachePool = CachePool::charged_to(process_budget);

/// The cores of the host: the most searches that run in parallel.
pub(super) fn cores() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES
        .get_or_init(|| std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get))
}

fn kept_tables() -> [Vec<Kept>; 2] {
    let table = || PATTERNS.iter().map(|_| Kept::default()).collect();
    [table(), table()]
}

impl CachePool {
    /// A pool whose kept caches count against nothing.
    #[cfg(test)]
    pub(super) const fn new() -> Self {
        Self::charged_to(|| None)
    }

    /// A pool whose kept caches count against what `budget` names.
    pub(super) const fn charged_to(budget: fn() -> Option<KeptBytes>) -> Self {
        Self {
            kept: LazyLock::new(kept_tables),
            budget,
            #[cfg(test)]
            made: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn slot(&self, form: Classes, idx: usize) -> &Kept {
        &self.kept[usize::from(form == Classes::Unicode)][idx]
    }

    /// A cache of pattern `idx` in `form`, and the bytes it counts already.
    fn take(&self, form: Classes, idx: usize) -> (Cache, usize) {
        let kept = self
            .slot(form, idx)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        kept.unwrap_or_else(|| {
            #[cfg(test)]
            self.made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            (form.regex(idx).create_cache(), 0)
        })
    }

    /// Keep `cache`, which counts `charged` bytes already, when the pattern has
    /// room for it and the budget admits what it grew by since; else drop it
    /// and give back what it counted.
    fn keep(&self, form: Classes, idx: usize, cache: Cache, charged: usize) {
        let bytes = cache.memory_usage();
        let slot = self.slot(form, idx);
        let budget = (self.budget)();
        let room = slot.lock().unwrap_or_else(PoisonError::into_inner).len() < cores();
        let admitted = room
            && (bytes <= charged || budget.is_none_or(|budget| (budget.admit)(bytes - charged)));
        // What the budget counts for the cache now.
        let counted = bytes.max(charged);
        if admitted {
            let mut kept = slot.lock().unwrap_or_else(PoisonError::into_inner);
            if kept.len() < cores() {
                kept.push((cache, bytes));
                drop(kept);
                // A cache that holds less than it counted gives the rest back.
                self.discard(counted - bytes);
                return;
            }
        }
        self.discard(if admitted { counted } else { charged });
    }

    /// Give back the `charged` bytes of a cache that is dropped.
    fn discard(&self, charged: usize) {
        if let Some(budget) = (self.budget)()
            && charged > 0
        {
            (budget.release)(charged);
        }
    }

    /// A scan's hold on this pool: it holds one cache at a time, its current
    /// search's.
    pub(super) fn hold(&self) -> Held<'_> {
        Held {
            pool: self,
            current: None,
        }
    }

    /// The caches made so far.
    #[cfg(test)]
    pub(super) fn made(&self) -> usize {
        self.made.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The bytes the kept caches count against the budget.
    #[cfg(test)]
    pub(super) fn charged(&self) -> usize {
        self.kept
            .iter()
            .flatten()
            .map(|kept| {
                let kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                kept.iter().map(|(_, charged)| charged).sum::<usize>()
            })
            .sum()
    }

    /// The caches kept now, and the bytes they hold.
    #[cfg(test)]
    pub(super) fn kept(&self) -> (usize, usize) {
        self.kept
            .iter()
            .flatten()
            .fold((0, 0), |(count, bytes), kept| {
                let kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                let held: usize = kept.iter().map(|(cache, _)| cache.memory_usage()).sum();
                (count + kept.len(), bytes + held)
            })
    }

    /// The most caches one pattern keeps in one form.
    #[cfg(test)]
    pub(super) fn most_kept(&self) -> usize {
        self.kept
            .iter()
            .flatten()
            .map(|kept| kept.lock().unwrap_or_else(PoisonError::into_inner).len())
            .max()
            .unwrap_or(0)
    }
}

/// One scan's hold on a [`CachePool`]: the cache of its current search, put
/// back when the next search starts or the scan ends.
pub(super) struct Held<'p> {
    pool: &'p CachePool,
    /// The current search's pattern, form, cache and the bytes it counts.
    current: Option<(Classes, usize, Cache, usize)>,
}

impl Held<'_> {
    fn put_back(&mut self) {
        if let Some((form, idx, cache, charged)) = self.current.take() {
            self.pool.keep(form, idx, cache, charged);
        }
    }
}

impl Search for Held<'_> {
    fn search(&mut self, classes: Classes, idx: usize) -> (&Regex, &mut Cache) {
        self.put_back();
        let form = classes.effective(idx);
        let (cache, charged) = self.pool.take(form, idx);
        let (_, _, cache, _) = self.current.insert((form, idx, cache, charged));
        (form.regex(idx), cache)
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.put_back();
        } else if let Some((_, _, _, charged)) = self.current.take() {
            // A scan that panicked may have left its cache mid-search: it is
            // dropped.
            self.pool.discard(charged);
        }
    }
}

/// Every pattern compiled in both forms with a lazy DFA of `dfa_bytes` at
/// most, with caches of its own: a search through them runs another engine
/// when that is too small for a pattern.
#[cfg(test)]
pub(super) struct Compiled {
    ascii: Vec<(Regex, Cache)>,
    unicode: Vec<Option<(Regex, Cache)>>,
}

#[cfg(test)]
impl Compiled {
    pub(super) fn with_dfa_limit(dfa_bytes: usize) -> Self {
        let compile = |source: String| {
            let regex = builder(dfa_bytes)
                .build(&source)
                .unwrap_or_else(|error| panic!("{error}"));
            let cache = regex.create_cache();
            (regex, cache)
        };
        Self {
            ascii: PATTERNS
                .iter()
                .map(|p| compile(ascii_source(p.regex)))
                .collect(),
            unicode: PATTERNS
                .iter()
                .zip(NEEDS_UNICODE.iter())
                .map(|(p, &needs)| needs.then(|| compile(ascii_word_boundaries(p.regex))))
                .collect(),
        }
    }
}

#[cfg(test)]
impl Search for Compiled {
    fn search(&mut self, classes: Classes, idx: usize) -> (&Regex, &mut Cache) {
        let found = match classes.effective(idx) {
            Classes::Unicode => self.unicode[idx].as_mut(),
            Classes::Ascii => None,
        };
        let (regex, cache) = match found {
            Some(found) => found,
            None => &mut self.ascii[idx],
        };
        (&*regex, cache)
    }
}
