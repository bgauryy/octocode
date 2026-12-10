//! `view: "relevance"`: whole files ranked for a question, lexically. The
//! question's words (identifiers split, function words dropped) find the
//! candidate files with the walk every view runs, so its scope, filters,
//! ignore rules and limits are the search's; each candidate is read as a
//! read serves it (redacted) and scored with BM25 over the words its
//! identifiers and comments split into, length-normalized by bytes against
//! the scope's mean. Same files, same order: the ranking keeps no index,
//! only each text's word counts ([`WordCounts`]), and sorts ties by path.

mod signals;
mod words;

use super::super::cursor::{SNAPSHOT_SCHEME, build_next, malformed_snapshot, stale_snapshot};
use super::super::layout::Layout;
use super::super::local_search_query;
use super::super::probes::Alternates;
use super::super::types::{LocalSearchResult, Ranked, SearchFile, SearchMatch};
use super::super::verify::{PageScope, validate_matched};
use super::projection::Annotated;
use super::scanned::{Scanned, scan_valued};
use super::settle::{Page, settle_row};
use octocode_contract_types::{ErrorCode, LocalSearchQuery};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::result::ToolError;
use octocode_runtime_base::security::ContentSecurity;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Lines a ranked file shows: those holding the most of the question's
/// weight.
const BEST_LINES: usize = 3;

/// One candidate file, read and counted.
struct Counted {
    /// Where it is.
    source: PathBuf,
    /// Its path as the scan named it, under the output root.
    shown: String,
    /// SHA-256 of the bytes counted: a page's second read must find them.
    digest: [u8; 32],
    /// Its length in bytes, BM25's document length.
    length: u64,
    /// Per question word, in order: how often the file holds it.
    counts: Vec<u32>,
    /// Each line holding a question word (1-based), with the words it holds
    /// as bits in question order.
    lines: Vec<(u32, u128)>,
    /// Per question word, in order: how often the file holds it on a line
    /// that opens a declaration.
    declared: Vec<u32>,
}

/// A ranked file: its score and each word's share of it.
struct Scored {
    counted: Counted,
    score: f64,
    shares: Vec<f64>,
}

/// One relevance row: the scope's files holding the question's words,
/// ranked, one page of them with their best lines.
pub(super) fn execute(
    build: &'static str,
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    security: &ContentSecurity,
    cancel: &impl CancellationCheck,
    response_window: Option<usize>,
    (index_store, saved): (
        Option<Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>>,
        Option<Arc<super::super::SavedOutlines>>,
    ),
) -> Result<LocalSearchResult, ToolError> {
    if let Some(error) = malformed_snapshot(query) {
        return Err(error);
    }
    let question = words::query_words(
        local_search_query::patterns(query)
            .0
            .iter()
            .map(|entry| entry.as_str()),
    );
    if question.is_empty() {
        return Err(ToolError::new(
            ErrorCode::InvalidInput,
            "matchString holds no word to rank by: view relevance reads letters and digits.",
        ));
    }
    if question.len() > MAX_INPUT_ARRAY_ITEMS {
        return Err(ToolError::new(
            ErrorCode::InvalidInput,
            format!(
                "matchString holds {} distinct words; view relevance ranks by at most {MAX_INPUT_ARRAY_ITEMS}.",
                question.len()
            ),
        ));
    }
    // The candidates: every file of the scope that spells a word, case
    // ignored, found by the walk the other views run (sorted by path, so
    // the scan reads its whole scope before any page).
    let candidates = local_search_query::edited(
        query,
        &json!({
            "view": "files",
            "matchString": question
                .iter()
                .map(|word| words::spelled(&words::fold(word)).to_owned())
                .collect::<Vec<_>>(),
            "caseMode": "insensitive",
            "sort": {"by": "path"},
            "scanOffset": null,
            "snapshot": null,
            "limit": null,
        }),
    )?;
    let joined = local_search_query::normalized(&candidates)?;
    // The ranking reads and digests each candidate itself: the search reads
    // each one once, unhashed.
    let mut scan = scan_valued(
        build,
        &joined,
        (paths, security.limits()),
        cancel,
        (response_window, None),
        None,
        index_store,
        (None, false),
    )?;
    #[cfg(test)]
    HASHED_CANDIDATES.with(|hashed| {
        hashed.set(
            hashed.get()
                + scan
                    .parsed
                    .files
                    .iter()
                    .filter(|file| file.source.is_some())
                    .count(),
        );
    });
    if scan.paused.is_some() {
        return Err(ToolError::new(
            ErrorCode::ExecutionFailed,
            "the relevance scan paused: a literal search runs in one window",
        ));
    }
    super::refuse_binary_target(
        &scan.validated.canonical,
        &scan.validated.display,
        &scan.parsed.stats,
    )?;
    let root = scan.validated.canonical.clone();
    let output_root = if root.is_file() {
        root.parent().unwrap_or(&root).to_path_buf()
    } else {
        root.clone()
    };
    let ranked = rank(
        &question,
        !signals::has_test_intent(&question)
            && local_search_query::test_code(query)
                != Some(octocode_contract_types::TestCode::Only),
        count_candidates(
            (&question, saved.as_ref()),
            &mut scan,
            &output_root,
            paths,
            security,
            cancel,
        )?,
        &scan.parsed.stats,
    );
    let identity = identity(build, query, &root, &ranked, &scan.parsed.stats);
    if local_search_query::snapshot(query).is_some_and(|sent| sent != identity) {
        return Err(stale_snapshot(query));
    }
    settle(
        query,
        (&question, ranked, identity),
        &scan,
        &output_root,
        (paths, security, cancel),
        &joined,
    )
}

/// What counting one text found for one question: each word's count and
/// each line holding a word (1-based), with the words it holds as bits,
/// both in the question's sorted word order ([`Question::sorted`]), so a
/// question asked in another order reads them too. Kept by the digest of
/// the text, its path (which sets how a read redacts it) and the sorted
/// words: a repeat reads them instead of judging and counting the text
/// again. Source-free: counts and line numbers, no text.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct WordCounts {
    pub(crate) counts: Vec<u32>,
    /// Each line and its words' bits, low and high halves.
    pub(crate) lines: Vec<(u32, u64, u64)>,
    /// Per word, sorted order: occurrences on declaration lines. Counts kept
    /// without them read as absent and are counted again.
    #[serde(default)]
    pub(crate) declared: Vec<u32>,
}

impl WordCounts {
    /// Bytes a kept count takes.
    fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.counts.len() * std::mem::size_of::<u32>()
            + self.lines.len() * std::mem::size_of::<(u32, u64, u64)>()
            + self.declared.len() * std::mem::size_of::<u32>()
    }
}

/// Word counts of the texts this process counted, redacted ones included
/// (those are never saved): see [`WordCounts`]. A cache-bypass scope reads
/// and keeps none.
static COUNTS: octocode_tools_shared::page_memo::PageMemo<Arc<WordCounts>> =
    octocode_tools_shared::page_memo::PageMemo::reusable();

/// A file's counts as its settled [`octocode_engine::stamp::SourceStamp`]
/// proves them: the digest and length of the bytes counted beside the counts.
/// A candidate whose path, stamp and question are kept here is neither read,
/// decoded, judged nor hashed.
struct Stamped {
    digest: [u8; 32],
    length: u64,
    kept: WordCounts,
}

/// [`Stamped`] counts, by path, stamp and the question's sorted words.
static STAMPED: octocode_tools_shared::page_memo::PageMemo<Arc<Stamped>> =
    octocode_tools_shared::page_memo::PageMemo::reusable();

/// A question's words as counts are kept: sorted, with where each question
/// word sits among them, and their digest, the key's part a kept count
/// shares with every question of the same words.
struct Question<'a> {
    words: &'a [String],
    /// `sorted[at]` is the position of question word `at` in sorted order.
    sorted: Vec<usize>,
    key: String,
}

impl<'a> Question<'a> {
    fn new(words: &'a [String]) -> Self {
        let mut order = (0..words.len()).collect::<Vec<_>>();
        order.sort_by(|a, b| words[*a].cmp(&words[*b]));
        let mut sorted = vec![0; words.len()];
        for (position, at) in order.iter().enumerate() {
            sorted[*at] = position;
        }
        let spelled = order
            .iter()
            .map(|at| words[*at].as_str())
            .collect::<Vec<_>>();
        let key = hex::encode(octocode_engine::digest::sha256_digest(
            serde_json::to_string(&spelled)
                .unwrap_or_default()
                .as_bytes(),
        ));
        Self { words, sorted, key }
    }

    /// The key of `source`'s counts when its bytes hash to `digest`.
    fn key(&self, digest: &[u8; 32], source: &Path) -> String {
        format!(
            "{}{}\u{0}{}",
            hex::encode(digest),
            self.key,
            source.display()
        )
    }

    /// The key of the counts of the file at `source` while its settled
    /// `stamp` holds.
    fn stamped_key(&self, stamp: &octocode_engine::stamp::SourceStamp, source: &Path) -> String {
        format!("{}\u{0}{stamp:?}\u{0}{}", source.display(), self.key)
    }

    /// `counts`, `lines` and `declared` (question order) in sorted order.
    fn keep(&self, (counts, lines, declared): (&[u32], &[(u32, u128)], &[u32])) -> WordCounts {
        let mut sorted_counts = vec![0; counts.len()];
        let mut sorted_declared = vec![0; declared.len()];
        for (at, count) in counts.iter().enumerate() {
            sorted_counts[self.sorted[at]] = *count;
        }
        for (at, count) in declared.iter().enumerate() {
            sorted_declared[self.sorted[at]] = *count;
        }
        let lines = lines
            .iter()
            .map(|(line, held)| {
                let bits = self.permuted(*held, |at| self.sorted[at]);
                // The low and the high 64 bits: each half fits `u64` whole.
                let low = u64::try_from(bits & u128::from(u64::MAX)).unwrap_or(u64::MAX);
                let high = u64::try_from(bits >> 64).unwrap_or(u64::MAX);
                (*line, low, high)
            })
            .collect();
        WordCounts {
            counts: sorted_counts,
            lines,
            declared: sorted_declared,
        }
    }

    /// `kept` (sorted order) in question order.
    fn read(&self, kept: &WordCounts) -> Option<Tally> {
        if kept.counts.len() != self.words.len() || kept.declared.len() != self.words.len() {
            return None;
        }
        let counts = self
            .sorted
            .iter()
            .map(|position| kept.counts[*position])
            .collect();
        let declared = self
            .sorted
            .iter()
            .map(|position| kept.declared[*position])
            .collect();
        let back = |position: usize| self.sorted.iter().position(|at| *at == position);
        let lines = kept
            .lines
            .iter()
            .map(|(line, low, high)| {
                let bits = u128::from(*low) | (u128::from(*high) << 64);
                let mut held = 0_u128;
                for position in (0..self.words.len()).filter(|at| bits & (1_u128 << at) != 0) {
                    held |= 1_u128 << back(position)?;
                }
                Some((*line, held))
            })
            .collect::<Option<Vec<_>>>()?;
        Some((counts, lines, declared))
    }

    /// `bits` with bit `at` moved to bit `to(at)`.
    fn permuted(&self, bits: u128, to: impl Fn(usize) -> usize) -> u128 {
        (0..self.words.len())
            .filter(|at| bits & (1_u128 << at) != 0)
            .fold(0, |moved, at| moved | (1_u128 << to(at)))
    }
}

/// One text's counts in question order: each word's count, and each line
/// holding a word with its words as bits.
type Tally = (Vec<u32>, Vec<(u32, u128)>, Vec<u32>);

/// What reading one candidate found.
enum Read {
    /// It holds a question word; `fresh` when this call counted it.
    Counted(Box<Counted>, bool),
    /// Only longer words spell the question's (`cached` for `cache`): none
    /// is one of its words.
    NoWord,
    /// Gone, unreadable or too large to read whole since the scan.
    LeftOut(PathBuf),
}

/// Reads and counts each file the scan matched, on the share of the host's
/// cores this call may take, in the scan's order. A file the read policy now
/// denies fails the request; one gone, unreadable or too large to read
/// whole since the scan is counted as a file the search could not read, and
/// not ranked.
fn count_candidates(
    (question, saved): (&[String], Option<&Arc<super::super::SavedOutlines>>),
    scan: &mut Scanned,
    output_root: &Path,
    paths: &PathPolicy,
    security: &ContentSecurity,
    cancel: &impl CancellationCheck,
) -> Result<Vec<Counted>, ToolError> {
    // Words are matched by their fold: a question word and its plural are
    // one word.
    let index = question
        .iter()
        .enumerate()
        .map(|(at, word)| (words::fold(word).into_owned(), at))
        .collect::<rustc_hash::FxHashMap<_, _>>();
    let files = &scan.parsed.files;
    let asked = Question::new(question);
    // Read on this thread: the workers below run outside its scope.
    let reuse = !octocode_io::memo::is_cache_bypassed();
    let store = saved.cloned();
    let saved = saved.map(Arc::as_ref);
    // Fresh counts the saved store keeps, written once the answer is made.
    let to_save = std::sync::Mutex::new(Vec::<(String, WordCounts)>::new());
    // One reading of the clock for every candidate, taken on this thread:
    // the workers below run outside its scope.
    let now = octocode_engine::stamp::settle_clock();
    let read = |file: &octocode_engine::types::TextSearchFile| -> Result<Read, ToolError> {
        cancel.check().map_err(ToolError::cancelled)?;
        let source = output_root.join(&file.path);
        validate_matched(paths, &source)?;
        // A settled stamp that this question's counts were kept under
        // proves the bytes unchanged: nothing is read.
        let stamp = reuse
            .then(|| std::fs::metadata(&source).ok())
            .flatten()
            .and_then(|meta| octocode_engine::stamp::SourceStamp::settled(&meta, now));
        let stamped_key = stamp.map(|stamp| asked.stamped_key(&stamp, &source));
        let proven = stamped_key
            .as_deref()
            .and_then(|key| STAMPED.get(key, "", Arc::clone))
            .and_then(|proven| {
                asked
                    .read(&proven.kept)
                    .map(|tally| (proven.digest, proven.length, tally))
            });
        let (digest, length, fresh, (counts, lines, declared)) =
            if let Some((digest, length, tally)) = proven {
                (digest, length, false, tally)
            } else {
                let Some(bytes) =
                    super::super::sources::read_entry(&source, security.limits().whole_source)
                else {
                    return Ok(Read::LeftOut(source));
                };
                let digest = octocode_engine::digest::sha256_digest(&bytes);
                let length = octocode_engine::num::saturating_u64(bytes.len());
                let key = asked.key(&digest, &source);
                let kept = reuse
                    .then(|| {
                        COUNTS
                            .get(&key, "", Arc::clone)
                            .or_else(|| saved?.load_counts(&key))
                    })
                    .flatten()
                    .and_then(|kept| asked.read(&kept));
                let fresh = kept.is_none();
                let tally = match kept {
                    Some(kept) => kept,
                    None => {
                        let judged = judged(&bytes, &source, security);
                        let mut counts = vec![0_u32; question.len()];
                        let mut declared = vec![0_u32; question.len()];
                        let mut lines = Vec::new();
                        each_served_line(&judged, |line, text, written| {
                            let mut held = 0_u128;
                            let opens = signals::is_declaration(text);
                            for_each_word(text, written, |_, word| {
                                if let Some(&at) = index.get(word) {
                                    counts[at] = counts[at].saturating_add(1);
                                    declared[at] = declared[at].saturating_add(u32::from(opens));
                                    held |= 1_u128 << at;
                                }
                            });
                            if held != 0 {
                                lines.push((line, held));
                            }
                        });
                        if reuse {
                            let kept = asked.keep((&counts, &lines, &declared));
                            // A count of a text a read redacts stays in memory.
                            if saved.is_some() && !judged.is_redacted() {
                                to_save
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .push((key.clone(), kept.clone()));
                            }
                            COUNTS.put(key, String::new(), kept.weight(), Arc::new(kept));
                        }
                        (counts, lines, declared)
                    }
                };
                if let Some(key) = stamped_key {
                    let kept = asked.keep((&tally.0, &tally.1, &tally.2));
                    STAMPED.put(
                        key,
                        String::new(),
                        kept.weight() + std::mem::size_of::<Stamped>(),
                        Arc::new(Stamped {
                            digest,
                            length,
                            kept,
                        }),
                    );
                }
                (digest, length, fresh, tally)
            };
        Ok(if lines.is_empty() {
            Read::NoWord
        } else {
            Read::Counted(
                Box::new(Counted {
                    source,
                    shown: file.path.clone(),
                    digest,
                    length,
                    counts,
                    lines,
                    declared,
                }),
                fresh,
            )
        })
    };
    let workers = octocode_engine::cpu::host().share().min(files.len()).max(1);
    let mut outcomes = octocode_engine::cpu::run_parallel(workers, |worker| {
        (worker..files.len())
            .step_by(workers)
            .map(|at| (at, read(&files[at])))
            .collect::<Vec<_>>()
    })
    .map_err(|_| {
        ToolError::new(
            ErrorCode::ExecutionFailed,
            "a worker reading the ranking's files failed",
        )
    })?
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    // The saved store's writes wait on its lock and the disk: never on the
    // answer's path. A count that is not written is counted again.
    let to_save = to_save
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(store) = store.filter(|_| !to_save.is_empty()) {
        let writing = std::thread::spawn(move || {
            for (key, kept) in to_save {
                store.save_counts(&key, &kept);
            }
        });
        #[cfg(test)]
        SAVING.with(|saving| saving.borrow_mut().push(writing));
        #[cfg(not(test))]
        drop(writing);
    }
    outcomes.sort_by_key(|(at, _)| *at);
    let mut counted = Vec::with_capacity(outcomes.len());
    let mut recounted = 0usize;
    let mut left_out = Vec::new();
    for (_, outcome) in outcomes {
        match outcome? {
            Read::Counted(file, fresh) => {
                recounted += usize::from(fresh);
                counted.push(*file);
            }
            Read::NoWord => {}
            Read::LeftOut(source) => left_out.push(source),
        }
    }
    #[cfg(test)]
    FRESH_COUNTS.with(|count| count.set(count.get() + recounted));
    let _ = recounted;
    let whole = security.limits().whole_source;
    for source in left_out {
        let stats = &mut scan.parsed.stats;
        stats.error_count = Some(stats.error_count.unwrap_or(0).saturating_add(1));
        if stats.first_error.is_none() {
            stats.first_error = Some(format!(
                "{}: gone, unreadable or over the {whole} bytes a ranking reads whole since the search matched it; not ranked",
                source.display()
            ));
        }
    }
    Ok(counted)
}

/// `bytes` of the file at `source`, decoded and judged whole as a read of
/// it is: what the ranking counts and shows.
fn judged(
    bytes: &[u8],
    source: &Path,
    security: &ContentSecurity,
) -> Arc<octocode_runtime_base::security::JudgedText> {
    let raw = octocode_engine::text::decode(bytes).text;
    security.judge_source(&raw, source, |_| {
        octocode_runtime_base::security::JudgedText::judge(&raw, source, security)
    })
}

/// Each line of `judged` as a read serves it (1-based), with the byte
/// ranges of it the redaction wrote: no word there is the source's.
fn each_served_line(
    judged: &octocode_runtime_base::security::JudgedText,
    mut visit: impl FnMut(u32, &str, &[std::ops::Range<usize>]),
) {
    if judged.is_redacted() {
        let count = judged.raw().lines().count();
        for line in 1..=count {
            if let Some(text) = judged.lines(line, 1) {
                visit(
                    octocode_engine::num::saturating_u32(line),
                    &text,
                    &judged.written_in_line(line),
                );
            }
        }
    } else {
        for (text, line) in judged.raw().lines().zip(1_u32..) {
            visit(line, text, &[]);
        }
    }
}

/// Calls `visit` with each word of `text` outside `written` ([`words::spans`]):
/// its byte span and its lowercase spelling.
fn for_each_word(
    text: &str,
    written: &[std::ops::Range<usize>],
    mut visit: impl FnMut(std::ops::Range<usize>, &str),
) {
    let mut lower = String::new();
    for word in words::spans(text) {
        if written
            .iter()
            .any(|at| at.start < word.end && word.start < at.end)
        {
            continue;
        }
        let Some(spelled) = text.get(word.clone()) else {
            continue;
        };
        lower.clear();
        // An ASCII word lowers byte by byte, as `char::to_lowercase` would.
        if spelled.is_ascii() {
            lower.push_str(spelled);
            lower.make_ascii_lowercase();
        } else {
            lower.extend(spelled.chars().flat_map(char::to_lowercase));
        }
        visit(word, &words::fold(&lower));
    }
}

/// The counted files scored and ranked: score descending, ties by path.
/// The scope is every file the scan searched (`filesScanned`), its mean
/// length the bytes it searched over that count.
fn rank(
    question: &[String],
    demote_tests: bool,
    counted: Vec<Counted>,
    stats: &octocode_engine::types::TextSearchStats,
) -> Vec<Scored> {
    let files = stats
        .files_searched
        .unwrap_or(0)
        .max(octocode_engine::num::saturating_u32(counted.len()));
    let bytes = stats
        .bytes_searched
        .and_then(|bytes| u64::try_from(bytes).ok())
        .unwrap_or_else(|| counted.iter().map(|file| file.length).sum());
    let mean_length = if files == 0 {
        0.0
    } else {
        words::as_float(bytes) / f64::from(files)
    };
    let held_by = (0..question.len())
        .map(|at| {
            octocode_engine::num::saturating_u32(
                counted.iter().filter(|file| file.counts[at] > 0).count(),
            )
        })
        .collect::<Vec<_>>();
    let index = question
        .iter()
        .enumerate()
        .map(|(at, word)| (words::fold(word).into_owned(), at))
        .collect::<rustc_hash::FxHashMap<_, _>>();
    let mut scored = counted
        .into_iter()
        .map(|counted| {
            let path = signals::PathWords::of(&counted.shown, &index);
            // Each word's BM25F share: its body count, plus what its
            // declarations and the file's path add as occurrences.
            let mut shares = counted
                .counts
                .iter()
                .zip(&counted.declared)
                .zip(&held_by)
                .enumerate()
                .map(|(at, ((count, declared), held_by))| {
                    let effective = if *count == 0 {
                        0
                    } else {
                        count
                            .saturating_add(declared.saturating_mul(signals::DECLARATION_WEIGHT))
                            .saturating_add(path.extra(at))
                    };
                    words::contribution((effective, counted.length, mean_length), (*held_by, files))
                })
                .collect::<Vec<_>>();
            let held_together = counted.counts.iter().filter(|count| **count > 0).count();
            // Path words the body does not hold lift the file as context.
            let in_path = path.distinct();
            let factor = signals::Document {
                demoted: demote_tests
                    && octocode_engine::text::test_paths::is_test_path(&counted.shown),
                distinct: octocode_engine::num::saturating_u32(held_together),
                window: signals::widest_window(&counted.lines),
                in_path,
            }
            .factor(question.len());
            // One factor on every share: the shares still sum to the score.
            for share in &mut shares {
                *share *= factor;
            }
            Scored {
                score: shares.iter().sum(),
                shares,
                counted,
            }
        })
        .collect::<Vec<_>>();
    scored.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.counted.shown.cmp(&b.counted.shown))
    });
    scored
}

/// The ranking's snapshot: the request's search semantics under its root,
/// the scope's size, and each ranked file with the digest of the bytes
/// counted, in rank order. A later page that ranks otherwise restarts.
fn identity(
    build: &str,
    query: &LocalSearchQuery,
    root: &Path,
    ranked: &[Scored],
    stats: &octocode_engine::types::TextSearchStats,
) -> String {
    let files = ranked
        .iter()
        .map(|file| json!([file.counted.shown, hex::encode(file.counted.digest)]))
        .collect::<Vec<_>>();
    let digest = octocode_runtime_base::digest::json_sha256(&json!([
        super::super::cursor::query_key(query, root),
        stats.files_searched,
        stats.bytes_searched,
        files,
    ]));
    format!("{SNAPSHOT_SCHEME}{build}:{digest}")
}

/// The page `query` asks for, as the row every view settles: its files
/// with their best lines, the scope's coverage and leads, and the next
/// page's call.
fn settle(
    query: &LocalSearchQuery,
    (question, ranked, identity): (&[String], Vec<Scored>, String),
    scan: &Scanned,
    output_root: &Path,
    (paths, security, cancel): (&PathPolicy, &ContentSecurity, &impl CancellationCheck),
    joined: &LocalSearchQuery,
) -> Result<LocalSearchResult, ToolError> {
    let total = ranked.len();
    let limit = local_search_query::limit(query)
        .unwrap_or(usize::MAX)
        .max(1);
    let offset = local_search_query::scan_offset(query).map_or(0, |offset| offset as usize);
    let weights = word_weights(&ranked, question.len());
    // The page holds the ranked files from its offset that fit the call's
    // budget as published (at least one) and `limit`: each file's row is
    // built, priced with its path as the page names it, and kept while it
    // fits.
    let mut files = Vec::new();
    let mut notes = Vec::new();
    let mut used = 0usize;
    for file in ranked.iter().skip(offset).take(limit) {
        cancel.check().map_err(ToolError::cancelled)?;
        let mut shown = row(file, question, &weights, paths, security, query)?;
        // Each best line names the declaration around it, as a hit does.
        notes.extend(super::super::enclosing::annotate_enclosing(
            std::slice::from_mut(&mut shown),
            None,
            output_root,
            &|_| super::super::sources::Expected::Fresh,
            super::super::verify::Outlines::new(),
            security,
            None,
        ));
        let chars = published_chars(&shown, output_root, paths);
        if !files.is_empty() && used.saturating_add(chars) > scan.page_budget {
            break;
        }
        used = used.saturating_add(chars);
        files.push(shown);
    }
    let mut layout = Layout {
        list: true,
        shown: Vec::new(),
        more: false,
        total_items: 0,
        offset: 0,
        length: files.len(),
        row_unit: "files",
        out_of_range: false,
        merge_context: None,
        walk: None,
    };
    layout.placed(offset, total);
    let snapshot = (total > 0 && (local_search_query::snapshot(query).is_some() || layout.more))
        .then_some(identity.as_str());
    let next = build_next(
        query,
        layout.more.then_some(offset + layout.length),
        snapshot,
    )?;
    let expected = |_: &Path| super::super::sources::Expected::Fresh;
    let scope = PageScope {
        query,
        paths,
        output_root,
        expected_digest: &expected,
        security,
        cancel,
        judged: &scan.learned.judged,
        outlines: None,
    };
    let alternates = Alternates::new(joined, scan);
    let ranked_files = octocode_engine::num::saturating_u32(total);
    let page_facts = Page {
        root: &scan.validated.canonical,
        layout: &layout,
        scanned: &scan.parsed.stats,
        skipped: &scan.skipped,
        alternates: &alternates,
        total_files: ranked_files,
    };
    let continuation_missing = next.is_none();
    let mut result = settle_row(
        &scope,
        &page_facts,
        Annotated {
            files,
            shown_redacted: 0,
            notes,
        },
        next,
        continuation_missing,
    )?;
    // The files ranked are the files holding a word, not every file the
    // walk matched by spelling (`cached` holds `cache`), and the walk's
    // counts of those spellings are no count of words: a row states the
    // words each file holds, in `terms`.
    result.stats.total_occurrences = None;
    result.stats.matched_lines = None;
    result.stats.files_matched = ranked_files;
    if result.stats.matched_files.is_some() {
        result.stats.matched_files = Some(ranked_files);
    }
    for file in &mut result.files {
        let absolute = output_root.join(&file.path);
        file.path = paths
            .workspace_relative(&absolute)
            .unwrap_or_else(|| absolute.to_string_lossy().into_owned());
    }
    super::super::leads::add_window_reads(&mut result);
    result.source_snapshot = Some(identity);
    Ok(result)
}

/// Chars `file`'s row adds to its page as published: its JSON with the
/// path the page names it by (from the workspace), its declarations as
/// outline strings and its best lines as hit strings (as the response
/// stage writes them), and the comma after it.
fn published_chars(file: &SearchFile, output_root: &Path, paths: &PathPolicy) -> usize {
    use octocode_runtime_base::response::symbol_outline::{hit_text, outline_lines};
    let absolute = output_root.join(&file.path);
    let shown = paths
        .workspace_relative(&absolute)
        .unwrap_or_else(|| absolute.to_string_lossy().into_owned());
    let mut row = serde_json::to_value(file).unwrap_or_default();
    if let Some(Value::Array(declarations)) = row.get_mut("declarations") {
        *declarations = outline_lines(declarations)
            .into_iter()
            .map(Value::String)
            .collect();
    }
    if let Some(Value::Array(hits)) = row.get_mut("matches") {
        for hit in hits.iter_mut() {
            if let Some(text) = hit_text(hit) {
                *hit = Value::String(text);
            }
        }
    }
    let chars = octocode_engine::json_size::utf16_units_or(&row, 0);
    (chars + 1 + octocode_engine::json_size::string_body_units(&shown))
        .saturating_sub(octocode_engine::json_size::string_body_units(&file.path))
}

/// Each question word's weight in a line: its rarity among the ranked
/// files, so a line holding the rarer words is the better line.
fn word_weights(ranked: &[Scored], words: usize) -> Vec<f64> {
    let files = octocode_engine::num::saturating_u32(ranked.len());
    (0..words)
        .map(|at| {
            let held_by = ranked
                .iter()
                .filter(|file| file.counted.counts[at] > 0)
                .count();
            words::rarity(octocode_engine::num::saturating_u32(held_by), files)
        })
        .collect()
}

/// The row of one ranked file: its score, each word's share, and its best
/// lines read again as a read serves them. A file whose bytes changed since
/// they were counted restarts the request.
fn row(
    file: &Scored,
    question: &[String],
    weights: &[f64],
    paths: &PathPolicy,
    security: &ContentSecurity,
    query: &LocalSearchQuery,
) -> Result<SearchFile, ToolError> {
    let counted = &file.counted;
    validate_matched(paths, &counted.source)?;
    let bytes = super::super::sources::read_entry(&counted.source, security.limits().whole_source)
        .filter(|bytes| octocode_engine::digest::sha256_digest(bytes) == counted.digest)
        .ok_or_else(|| stale_snapshot(query))?;
    let judged = judged(&bytes, &counted.source, security);
    let mut matches = Vec::with_capacity(BEST_LINES);
    for (line, held) in best_lines(&counted.lines, weights, &judged) {
        let at = octocode_engine::num::saturating_usize(line);
        let Some(text) = judged.lines(at, 1) else {
            continue;
        };
        let written = judged.written_in_line(at);
        matches.push(shown_line(line, &text, &written, held, question));
    }
    // Every value is a cut of the one judgment of the file: judged, for the
    // output gate.
    security.note_judged_whole(&counted.source);
    for matched in &matches {
        security.show(&counted.source, &matched.value);
    }
    let mut terms = Map::new();
    for ((word, share), count) in question.iter().zip(&file.shares).zip(&counted.counts) {
        if *count > 0 {
            terms.insert(word.clone(), json!(words::rounded(*share)));
        }
    }
    Ok(SearchFile {
        path: counted.shown.clone(),
        sorted_at: None,
        ranked: Some(Ranked {
            score: words::rounded(file.score),
            terms,
        }),
        match_keys: Vec::new(),
        declarations: Vec::new(),
        matches: Some(matches),
        total_occurrences: None,
        // How many lines hold a question word: the rows show the best.
        total_matched_lines: Some(octocode_engine::num::saturating_u32(counted.lines.len())),
        term_counts: None,
        pagination: None,
        next: None,
        lines: None,
    })
}

/// The file's best lines, as many as [`BEST_LINES`], picked one at a time:
/// each is the line adding the most weight of question words the picks do
/// not hold yet, a declaration counting half again; a line repeating what
/// the picks hold ranks after lines adding a word, by its weight. Ties go
/// to the earlier line. Returned in file order.
fn best_lines(
    lines: &[(u32, u128)],
    weights: &[f64],
    judged: &octocode_runtime_base::security::JudgedText,
) -> Vec<(u32, u128)> {
    let weight = |held: u128| {
        weights
            .iter()
            .enumerate()
            .filter(|(at, _)| (held & (1_u128 << at)) != 0)
            .map(|(_, weight)| weight)
            .sum::<f64>()
    };
    let boost = |line: u32| {
        let at = octocode_engine::num::saturating_usize(line);
        if judged
            .lines(at, 1)
            .is_some_and(|text| signals::is_declaration(&text))
        {
            1.5
        } else {
            1.0
        }
    };
    // A line's weight, declaration boost included, computed once.
    let weighed = lines
        .iter()
        .map(|(line, held)| (*line, *held, weight(*held) * boost(*line)))
        .collect::<Vec<_>>();
    let mut covered = 0_u128;
    let mut picked: Vec<(u32, u128)> = Vec::with_capacity(BEST_LINES);
    while picked.len() < BEST_LINES {
        let next = weighed
            .iter()
            .filter(|(line, ..)| !picked.iter().any(|(taken, _)| taken == line))
            .map(|(line, held, whole)| {
                let fresh =
                    weight(*held & !covered) * (whole / weight(*held).max(f64::MIN_POSITIVE));
                // New words first; the line's whole weight breaks ties.
                (*line, *held, fresh * 1e6 + whole)
            })
            .max_by(|a, b| a.2.total_cmp(&b.2).then(b.0.cmp(&a.0)));
        let Some((line, held, _)) = next else { break };
        covered |= held;
        picked.push((line, held));
    }
    picked.sort_by_key(|(line, _)| *line);
    picked
}

/// One best line as a row: the line whole, or, past the length a row shows
/// whole, the window around its first question word with that word's
/// column, as a content row of a long line shows it.
fn shown_line(
    line: u32,
    text: &str,
    written: &[std::ops::Range<usize>],
    held: u128,
    question: &[String],
) -> SearchMatch {
    let longest = octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;
    let margin = octocode_tools_shared::source_view::extraction::MATCH_MARGIN;
    let mut first = None;
    if text.len() > longest {
        for_each_word(text, written, |span, word| {
            if first.is_none()
                && question
                    .iter()
                    .position(|asked| words::fold(asked) == word)
                    .is_some_and(|at| (held & (1_u128 << at)) != 0)
            {
                first = Some(span);
            }
        });
    }
    let window = first.and_then(|hit| {
        let start = floor_char(text, hit.start.saturating_sub(margin));
        let end = ceil_char(text, (hit.end + margin).min(text.len()));
        let column = text.get(..hit.start)?.encode_utf16().count() + 1;
        Some((
            text.get(start..end)?.to_owned(),
            Some(octocode_engine::num::saturating_u32(column)),
            Some(octocode_engine::num::saturating_u32(start)),
        ))
    });
    let (value, column, window_start) = window.unwrap_or_else(|| (text.to_owned(), None, None));
    SearchMatch {
        line,
        column,
        value,
        window_start,
        byte_offset: 0,
        match_len: 0,
        first_line: line,
        end_line: None,
        match_lines: None,
        match_spans: Vec::new(),
        count: None,
        enclosing: None,
        declaration: None,
    }
}

/// The char boundary at or before `at`.
fn floor_char(text: &str, mut at: usize) -> usize {
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The char boundary at or after `at`.
fn ceil_char(text: &str, mut at: usize) -> usize {
    while at < text.len() && !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

#[cfg(test)]
thread_local! {
    /// Candidate files this thread's rankings counted afresh, not read back
    /// from kept counts.
    static FRESH_COUNTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// Candidate files this thread's ranking scans hashed.
    static HASHED_CANDIDATES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// The saved-count writes this thread's rankings started.
    static SAVING: std::cell::RefCell<Vec<std::thread::JoinHandle<()>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Wait for the saved-count writes this thread's rankings started.
#[cfg(test)]
pub(crate) fn saved_counts_written() {
    for writing in SAVING.with(|saving| std::mem::take(&mut *saving.borrow_mut())) {
        let _ = writing.join();
    }
}

/// Candidate files the ranking scans on this thread hashed so far.
#[cfg(test)]
pub(crate) fn hashed_candidates_on_this_thread() -> usize {
    HASHED_CANDIDATES.with(std::cell::Cell::get)
}

/// Files the rankings on this thread counted afresh so far.
#[cfg(test)]
pub(crate) fn fresh_counts_on_this_thread() -> usize {
    FRESH_COUNTS.with(std::cell::Cell::get)
}

/// Drop the counts this process keeps in memory of the texts under
/// `root`, as a restart would: other tests' counts stay.
#[cfg(test)]
pub(crate) fn forget_counts_under(root: &Path) {
    let root = root.display().to_string();
    for key in COUNTS.contents().0 {
        if key
            .split_once('\u{0}')
            .is_some_and(|(_, path)| path.starts_with(&root))
        {
            COUNTS.evict(&key);
        }
    }
    for key in STAMPED.contents().0 {
        if key.starts_with(&root) {
            STAMPED.evict(&key);
        }
    }
}
