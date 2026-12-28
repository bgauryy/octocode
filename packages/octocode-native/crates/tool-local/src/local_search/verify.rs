//! Secret safety of shown values: redaction of the scan, the re-read that
//! checks clipped values against their source bytes, and bounded line reads.
use crate::local_search::local_search_query;

use super::{cursor::*, layout::*};
use octocode_contract_types::LocalSearchQuery;
use octocode_engine::num::saturating_u32;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::response::result::ToolError;
use octocode_runtime_base::security::ContentSecurity;

mod decoded;
#[cfg(test)]
mod gone_tests;
#[cfg(test)]
mod grown_tests;
mod guard;
mod large;
pub mod lines;
mod redaction;
mod settle;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod torn_tests;
#[cfg(test)]
mod verification_tests;

pub(super) use guard::{
    MAX_PROBE_LINE_BYTES, RowShape, VERIFY_CANCEL_EVERY, VERIFY_CHUNK_BYTES, ValueCheck,
    Verification,
};
use guard::{guard_bytes_noting, guard_source_secrets_noting};
#[cfg(test)]
pub(super) use guard::{guard_read, guard_source_secrets};
#[cfg(test)]
pub(super) use lines::materialize;
use lines::visit_values;
pub(super) use lines::{VerifyReadError, materialize_noting, read_verification_lines};
pub(super) use settle::JudgedWindows;
#[cfg(test)]
pub(super) use settle::judged_on_this_thread;
// The special-file tests (unix-only) read the key-scan bytes directly.
#[cfg(all(test, unix))]
pub(super) use redaction::read_key_scan_bytes;
use redaction::redact_key_block_lines;
pub(super) use redaction::{check_key_scans, redact_scan, scan_inspector};

/// What a stored scan's file must still hash to (see `expected_digest`).
pub(super) type ExpectedDigest<'a> =
    dyn Fn(&std::path::Path) -> super::sources::Expected + Sync + 'a;

/// What every stage of one page reads besides the scan: the query, the read
/// policy, the root the rows name paths under, the bytes a stored scan's
/// checks must read, the secret scanner and the cancel.
pub(super) struct PageScope<'a, C> {
    pub(super) query: &'a LocalSearchQuery,
    pub(super) paths: &'a octocode_runtime_base::policy::path::PathPolicy,
    pub(super) output_root: &'a std::path::Path,
    pub(super) expected_digest: &'a ExpectedDigest<'a>,
    pub(super) security: &'a ContentSecurity,
    pub(super) cancel: &'a C,
    /// The scan's judged row windows (see [`JudgedWindows`]).
    pub(super) judged: &'a JudgedWindows,
    /// Where outlines outlive the process, when local results are saved.
    pub(super) outlines: Option<&'a super::enclosing::SavedOutlines>,
}

/// (path, line, column) of every match whose value secret redaction
/// changed: the returned text is then not verbatim source, and the row says
/// so via a `redactedMatches` warning.
pub(super) type Redacted = std::collections::HashSet<(String, u32, u32)>;

/// What a check of one file's shown rows found: (line, column) of each row
/// whose value shows text the redaction wrote (a [`Redacted`] row, whether
/// the check cut that text or the search had: a window or span of the text a
/// read serves, whose value the check keeps as it is), and whether it cut
/// the rows from one judgment of the whole source.
#[derive(Debug, Default)]
pub(in crate::local_search) struct HiddenRows {
    rows: std::sync::Mutex<Vec<(u32, u32)>>,
    whole: std::sync::atomic::AtomicBool,
}

impl HiddenRows {
    /// Notes `row` as showing text the redaction wrote.
    pub(super) fn note(&self, row: &octocode_engine::types::TextSearchMatch) {
        self.rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((row.line, row.column));
    }

    /// Notes that the check settled the rows against one judgment of the
    /// whole source, proved to be of the bytes their values were made from.
    pub(super) fn judged_whole(&self) {
        self.whole.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the rows were settled against one judgment of the whole
    /// source ([`Self::judged_whole`]).
    pub(super) fn of_whole_source(&self) -> bool {
        self.whole.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Each noted row of the file at `path`, as a [`Redacted`] entry.
    fn into_redacted(self, path: &str) -> impl Iterator<Item = (String, u32, u32)> + '_ {
        self.rows
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .into_iter()
            .map(move |(line, column)| (path.to_owned(), line, column))
    }
}

/// (path, line, column) of every match whose value redacting a fresh scan
/// withheld because its file changed during the call (see
/// [`lines::WithheldRows`]): a page that shows one is unverified.
pub(super) type Withheld = std::collections::HashSet<(String, u32, u32)>;

/// Whether a row in `rows` of `file` is `withheld`.
fn shows_withheld(
    withheld: &Withheld,
    file: &octocode_engine::types::TextSearchFile,
    rows: &[octocode_engine::types::TextSearchMatch],
) -> bool {
    !withheld.is_empty()
        && rows
            .iter()
            .any(|hit| withheld.contains(&(file.path.clone(), hit.line, hit.column)))
}

/// What redacting a fresh scan changed, so a later page of the same stored
/// scan replays it instead of sanitizing every value again. Sanitizing is a
/// pure function of a value and its source path; the only file input is a
/// key-block scan, so the record keeps the digest of each such read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Redaction {
    /// The root the scan's paths were made relative to.
    pub(super) output_root: std::path::PathBuf,
    /// Files whose snippets looked like key material (see [`KeyFile`]).
    pub(super) key_files: Vec<KeyFile>,
    /// Values the redaction replaced: file index, match index, new value.
    pub(super) changes: Vec<(usize, usize, String)>,
}

/// A file whose snippets looked like key material, and its key-block scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyFile {
    /// Its index in the scan, in scan order (a whole scan replays by it).
    pub(super) index: usize,
    /// Its row path.
    pub(super) path: String,
    /// The digest of the bytes the scan read (`None`: no read).
    pub(super) read: Option<super::sources::Digest>,
}

impl Redaction {
    /// Bytes the record adds to a stored scan.
    pub(super) fn weight(&self) -> usize {
        self.output_root.as_os_str().len()
            + self
                .key_files
                .iter()
                .map(|key| key.path.len() + 40)
                .sum::<usize>()
            + self
                .changes
                .iter()
                .map(|(_, _, value)| value.len() + 16)
                .sum::<usize>()
    }
}

/// A matched file must pass the read policy before a page reads it or shows
/// its rows. A file gone since the scan (an atomic save's temporary file,
/// renamed away) is no denial: nothing at its path is read, and the page that
/// shows its rows leaves them out ([`verify_shown`]).
pub(super) fn validate_matched(
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    source: &std::path::Path,
) -> Result<(), ToolError> {
    matched_gone(paths, source).map(drop)
}

/// Checks a matched file against the read policy: `Ok(true)` when the check
/// found nothing at its path (the scan matched a file there, so it was
/// removed or renamed since), `Ok(false)` when the policy admits it.
fn matched_gone(
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    source: &std::path::Path,
) -> Result<bool, ToolError> {
    #[cfg(test)]
    race(&BEFORE_VALIDATE, source);
    match paths.validate_read(source) {
        Ok(_) => Ok(false),
        Err(error)
            if error.code == octocode_runtime_base::policy::PolicyErrorCode::NotFound
                && !paths.names_several_entries(source) =>
        {
            Ok(true)
        }
        Err(error) => Err(ToolError::new(
            error.shared_code(),
            "Search encountered a path denied by the active path policy",
        )),
    }
}

/// Counts `source` among the files whose matched rows the page could not
/// serve (`why`): one gone since the scan, as the search counts a file gone
/// before it read it, or one changed during the call that no read reached
/// some matched lines of. The row states it as a file it could not read
/// (`fileErrors`, `partialReasons: filesSkipped`).
fn note_left_out(
    stats: &mut octocode_engine::types::TextSearchStats,
    source: &std::path::Path,
    why: impl FnOnce() -> String,
) {
    stats.error_count = Some(stats.error_count.unwrap_or(0).saturating_add(1));
    if stats.first_error.is_none() {
        stats.first_error = Some(format!("{}: {}", source.display(), why()));
    }
}

/// Takes a file gone since the scan out of the totals the scan counted: the
/// row's counts are of the files it can still show.
fn uncount(
    stats: &mut octocode_engine::types::TextSearchStats,
    gone: octocode_engine::types::FileCounts,
) {
    let less = |count: &mut Option<u32>, by: u32| {
        if let Some(count) = count.as_mut() {
            *count = count.saturating_sub(by);
        }
    };
    less(&mut stats.match_count, gone.occurrences);
    less(&mut stats.matched_lines, gone.lines);
    less(&mut stats.files_matched, 1);
}

/// Leaves `left_out` (indexes into `file.matches`) off the page: the rows
/// `rows` showed, without them.
fn leave_out(
    file: &mut octocode_engine::types::TextSearchFile,
    rows: std::ops::Range<usize>,
    left_out: &[usize],
) -> std::ops::Range<usize> {
    if left_out.is_empty() {
        return rows;
    }
    let before = left_out.iter().filter(|&&at| at < rows.start).count();
    let within = left_out.iter().filter(|&&at| rows.contains(&at)).count();
    let mut at = 0;
    file.matches.retain(|_| {
        let kept = !left_out.contains(&at);
        at += 1;
        kept
    });
    rows.start - before..rows.end - before - within
}

/// Outlines of the page's first shown files, keyed by source path, parsed
/// from the bytes their secret check read (`None`: no outline).
pub(super) type Outlines =
    std::collections::HashMap<std::path::PathBuf, Option<super::enclosing::Outline>>;

/// Re-read the shown files. A page from a stored scan shows each of its
/// files only while that file still hashes to the stored bytes; text views
/// prove it in the secret check, which reads the same bytes, and every
/// shown file with rows is outlined into `outlines`:
/// taken from the page cut's outlines (`cut`) when it parsed the file, else
/// parsed from the secret check's read. A row no earlier read of its
/// changed file reached shows its line as that read holds it. Rows a fresh
/// scan's file can no longer give text (the file is gone since the scan, or
/// no read of it reached their line) are left off the page, and the file is
/// counted in `parsed.stats` as one the page could not read
/// ([`note_left_out`]); a stored scan restarts. Returns whether some shown values were withheld or
/// redacted because their source changed during the call or could not be
/// re-read.
pub(super) fn verify_shown(
    scope: &PageScope<'_, impl CancellationCheck>,
    parsed: &mut octocode_engine::types::TextSearchResult,
    layout: &Layout,
    (redacted, withheld): (&mut Redacted, &Withheld),
    (cut, outlines): (&mut CutOutlines, &mut Outlines),
) -> Result<bool, ToolError> {
    let PageScope {
        query,
        output_root,
        expected_digest,
        security,
        ..
    } = *scope;
    if layout.list {
        let workers = octocode_tools_shared::workers::workers(layout.shown.len(), None);
        octocode_tools_shared::workers::try_each_parallel(&layout.shown, workers, |(index, _)| {
            let source = output_root.join(&parsed.files[*index].path);
            if let super::sources::Expected::Stored(stored) = expected_digest(&source)
                && (stored.is_none() || stored != super::sources::digest_file(&source).ok())
            {
                return Err(changed_since_scan(query));
            }
            Ok(())
        })?;
        return Ok(false);
    }
    if layout.shown.is_empty() {
        return Ok(false);
    }

    let mut seen_indices = std::collections::HashSet::with_capacity_and_hasher(
        layout.shown.len(),
        foldhash::fast::FixedState::default(),
    );
    let all_distinct = layout
        .shown
        .iter()
        .all(|(index, _)| seen_indices.insert(*index));
    let mut unverified = false;
    if !all_distinct {
        for (index, rows) in &layout.shown {
            let cut_file = cut.remove(index);
            let verified = verify_shown_one(
                scope,
                &mut parsed.files[*index],
                rows.clone(),
                cut_file,
                withheld,
            )?;
            apply_shown_verified(
                verified,
                parsed,
                security,
                outlines,
                redacted,
                &mut unverified,
            );
        }
        return Ok(unverified);
    }

    let empty_file = || octocode_engine::types::TextSearchFile {
        path: String::new(),
        match_count: 0,
        counted: octocode_engine::types::FileCounts::default(),
        matches: Vec::new(),
        source: None,
        term_counts: Vec::new(),
        sort_time: None,
    };
    let jobs: Vec<ShownJob> = layout
        .shown
        .iter()
        .enumerate()
        .map(|(pos, (index, rows))| ShownJob {
            pos,
            index: *index,
            rows: rows.clone(),
            file: std::mem::replace(&mut parsed.files[*index], empty_file()),
            cut_file: cut.remove(index),
        })
        .collect();
    let workers = octocode_tools_shared::workers::workers(jobs.len(), None);
    let first_err_pos = std::sync::atomic::AtomicUsize::new(usize::MAX);
    #[cfg(test)]
    let caller_tid = std::thread::current().id();
    let outcomes = octocode_tools_shared::workers::each_parallel(jobs, workers, |mut job| {
        if job.pos > first_err_pos.load(std::sync::atomic::Ordering::Relaxed) {
            return ShownSlotOutcome {
                index: job.index,
                file: job.file,
                verified: None,
                #[cfg(test)]
                off_thread_stats: (0, 0),
            };
        }
        #[cfg(test)]
        let (j0, s0) = (
            settle::judged_on_this_thread(),
            octocode_runtime_base::security::scanned_on_this_thread(),
        );
        let res = verify_shown_one(scope, &mut job.file, job.rows, job.cut_file, withheld);
        #[cfg(test)]
        let off_thread_stats = if std::thread::current().id() == caller_tid {
            (0, 0)
        } else {
            (
                settle::judged_on_this_thread().saturating_sub(j0),
                octocode_runtime_base::security::scanned_on_this_thread().saturating_sub(s0),
            )
        };
        if res.is_err() {
            first_err_pos.fetch_min(job.pos, std::sync::atomic::Ordering::Relaxed);
        }
        ShownSlotOutcome {
            index: job.index,
            file: job.file,
            verified: Some(res),
            #[cfg(test)]
            off_thread_stats,
        }
    });
    let mut verified_list = Vec::with_capacity(outcomes.len());
    for slot in outcomes {
        parsed.files[slot.index] = slot.file;
        #[cfg(test)]
        {
            settle::add_judged_on_this_thread(slot.off_thread_stats.0);
            octocode_runtime_base::security::add_scanned_on_this_thread(slot.off_thread_stats.1);
        }
        verified_list.push(slot.verified);
    }
    for item in verified_list.into_iter().flatten() {
        let verified = item?;
        apply_shown_verified(
            verified,
            parsed,
            security,
            outlines,
            redacted,
            &mut unverified,
        );
    }
    Ok(unverified)
}

struct ShownSlotOutcome {
    index: usize,
    file: octocode_engine::types::TextSearchFile,
    verified: Option<Result<ShownVerified, ToolError>>,
    #[cfg(test)]
    off_thread_stats: (usize, usize),
}

struct ShownJob {
    pos: usize,
    index: usize,
    rows: std::ops::Range<usize>,
    file: octocode_engine::types::TextSearchFile,
    cut_file: Option<CutFile>,
}

enum LeftOutNote {
    Gone(octocode_engine::types::FileCounts),
    Unreached(usize),
}

enum VerifiedOutline {
    Unchecked,
    Checked(Option<super::enclosing::Outline>),
}

struct ShownVerified {
    source: std::path::PathBuf,
    left_out: Option<LeftOutNote>,
    unverified: bool,
    note_whole: bool,
    outline: VerifiedOutline,
    redacted: Vec<(String, u32, u32)>,
}

fn verify_shown_one(
    scope: &PageScope<'_, impl CancellationCheck>,
    file: &mut octocode_engine::types::TextSearchFile,
    rows: std::ops::Range<usize>,
    cut_file: Option<CutFile>,
    withheld: &Withheld,
) -> Result<ShownVerified, ToolError> {
    let PageScope {
        query,
        output_root,
        expected_digest,
        security,
        cancel,
        ..
    } = *scope;
    let source = output_root.join(&file.path);
    // Nothing is read of a file the policy does not admit now. One gone
    // since the scan has nothing to read or show: a stored scan
    // restarts, and a fresh one leaves its rows out.
    if matched_gone(scope.paths, &source)? {
        if let super::sources::Expected::Stored(_) = expected_digest(&source) {
            return Err(changed_since_scan(query));
        }
        let end = rows.end.min(file.matches.len());
        file.matches.drain(rows.start.min(end)..end);
        return Ok(ShownVerified {
            source,
            left_out: Some(LeftOutNote::Gone(file.counted)),
            unverified: true,
            note_whole: false,
            outline: VerifiedOutline::Unchecked,
            redacted: Vec::new(),
        });
    }
    let hidden = HiddenRows::default();
    let check = ValueCheck {
        security,
        shape: RowShape::of(query),
        cancel,
        judged: Some(scope.judged),
        hidden: &hidden,
    };
    // Single `symlink_metadata` check when `cut_file` already holds bytes from
    // `outline_for_cut`, reused for both materialization and `guard_bytes_noting`
    // unless a test `BEFORE_CHECK` hook fires.
    let current_cut_stamp = cut_file.as_ref().and_then(|cf| {
        let expected_stamp = cf.stamp?;
        cf.bytes.as_ref()?;
        let stamp = std::fs::symlink_metadata(&source)
            .ok()
            .filter(|m| m.file_type().is_file())
            .and_then(|m| {
                octocode_engine::stamp::SourceStamp::settled(
                    &m,
                    octocode_engine::stamp::settle_clock(),
                )
            })?;
        (stamp == expected_stamp).then_some(stamp)
    });
    let materialize_from_cut = cut_file.as_ref().and_then(|cf| {
        current_cut_stamp?;
        let src = file.source?;
        let cut_digest = cf.digest?;
        let bytes = cf.bytes.as_ref()?;
        (bytes.len() as u64 == src.size && cut_digest == src.digest)
            .then(|| std::sync::Arc::clone(bytes))
    });
    // On a `STAMPED_OUTLINES` hit (`CutFile { bytes: None }`), perform ONE read
    // + ONE SHA-256 and reuse it for both deferred-row materialization and
    // `guard_bytes_noting`, eliminating the second disk open/read/hash.
    let stamped_hit_read: Option<(Vec<u8>, super::sources::Digest)> =
        if cut_file.as_ref().is_some_and(|cf| cf.bytes.is_none())
            && rows.start.min(file.matches.len()) < rows.end.min(file.matches.len())
        {
            cancel.check().map_err(ToolError::cancelled)?;
            super::sources::read_entry(&source, security.limits().whole_source)
                .filter(|b| b.len() <= security.limits().whole_source)
                .map(|b| {
                    let digest = octocode_engine::digest::sha256_digest(&b);
                    (b, digest)
                })
        } else {
            None
        };
    let materialize_slice: Option<&[u8]> = if let Some(cut_bytes) = materialize_from_cut.as_ref() {
        Some(cut_bytes.as_ref())
    } else if let Some((ref buf, buf_digest)) = stamped_hit_read {
        file.source
            .filter(|src| buf.len() as u64 == src.size && buf_digest == src.digest)
            .map(|_| buf.as_slice())
    } else {
        None
    };
    let (held, materialized_from_in_mem) = if let Some(in_mem_bytes) = materialize_slice {
        let mut wanted: Vec<usize> = rows
            .clone()
            .filter(|&index| {
                file.matches
                    .get(index)
                    .is_some_and(|hit| hit.deferred.is_some() && hit.value.is_empty())
            })
            .collect();
        wanted.sort_unstable_by_key(|&index| file.matches[index].line);
        if wanted.is_empty() {
            (lines::Withholding::default(), true)
        } else {
            let unreached = lines::rebuild_from_read(file, &wanted, in_mem_bytes);
            if unreached.is_empty() {
                (lines::Withholding::default(), true)
            } else {
                (materialize_noting(scope, file, rows.clone())?, false)
            }
        }
    } else {
        (materialize_noting(scope, file, rows.clone())?, false)
    };
    let mut file_redacted = Vec::new();
    for &index in &held.replaced {
        let matched = &file.matches[index];
        file_redacted.push((file.path.clone(), matched.line, matched.column));
    }
    cancel.check().map_err(ToolError::cancelled)?;
    #[cfg(any(test, feature = "test-support"))]
    let raced = before_check(&source);
    #[cfg(not(any(test, feature = "test-support")))]
    let raced = false;
    // The page's first files are outlined for enclosing names: read
    // each once, for its secret check, its outline, and the rows no
    // earlier read of a changed file reached.
    let len = file.matches.len();
    let shows_rows = rows.start.min(len) < rows.end.min(len);
    let cut_file = cut_file.filter(|_| shows_rows);
    let reusable_cut_bytes = cut_file.as_ref().and_then(|cf| {
        if !held.unreached.is_empty() {
            return None;
        }
        let expected_stamp = cf.stamp?;
        let bytes = cf.bytes.as_ref()?;
        if bytes.len() > security.limits().whole_source {
            return None;
        }
        let valid_stamp = if raced {
            std::fs::symlink_metadata(&source)
                .ok()
                .filter(|m| m.file_type().is_file())
                .and_then(|m| {
                    octocode_engine::stamp::SourceStamp::settled(
                        &m,
                        octocode_engine::stamp::settle_clock(),
                    )
                })
                .is_some_and(|post_stamp| post_stamp == expected_stamp)
        } else {
            current_cut_stamp == Some(expected_stamp)
        };
        valid_stamp.then(|| (std::sync::Arc::clone(bytes), cf.digest))
    });
    let stamped_hit_read =
        (!raced && shows_rows && held.unreached.is_empty() && materialized_from_in_mem)
            .then_some(stamped_hit_read)
            .flatten();
    let bytes = (shows_rows
        && reusable_cut_bytes.is_none()
        && stamped_hit_read.is_none()
        && (cut_file.is_none() || !held.unreached.is_empty()))
    .then(|| {
        super::sources::read_entry(
            &source,
            octocode_runtime_base::security::SourceLimits::REAL.whole_source,
        )
    })
    .flatten();
    // Bytes past what this scanner judges whole are judged as the file's
    // read streams them, not from the buffer.
    let whole = |bytes: &&Vec<u8>| bytes.len() <= security.limits().whole_source;
    // A row no earlier read reached shows its line as the check's read
    // holds it, which the check judges; a row that read does not reach
    // either has no text to show and is left out.
    let unreached = if let Some((ref buf, _)) = stamped_hit_read {
        lines::rebuild_from_read(file, &held.unreached, buf)
    } else if let Some(bytes) = bytes.as_ref().filter(whole) {
        lines::rebuild_from_read(file, &held.unreached, bytes)
    } else {
        held.unreached.clone()
    };
    let rows = &leave_out(file, rows, &unreached);
    let left_out = (!unreached.is_empty()).then_some(LeftOutNote::Unreached(unreached.len()));
    let end = rows.end.min(file.matches.len());
    let start = rows.start.min(end);
    let rows_withheld =
        !held.is_empty() || shows_withheld(withheld, file, &file.matches[start..end]);
    let mut unverified = rows_withheld;
    let expected = expected_digest(&source);
    let guarded = if let Some((cut_bytes, cut_digest)) = reusable_cut_bytes.as_ref() {
        guard_bytes_noting(
            file,
            &source,
            (cut_bytes.as_ref(), *cut_digest),
            expected,
            rows.clone(),
            &check,
        )
    } else if let Some((ref buf, buf_digest)) = stamped_hit_read {
        guard_bytes_noting(
            file,
            &source,
            (buf.as_slice(), Some(buf_digest)),
            expected,
            rows.clone(),
            &check,
        )
    } else if let Some(bytes) = bytes.as_ref().filter(whole) {
        guard_bytes_noting(
            file,
            &source,
            (bytes.as_slice(), None),
            expected,
            rows.clone(),
            &check,
        )
    } else {
        guard_source_secrets_noting(file, &source, expected, rows.clone(), &check)
    };
    let (verification, rewritten) = guarded.map_err(ToolError::cancelled)?;
    let note_whole =
        verification == Verification::Verified && hidden.of_whole_source() && !rows_withheld;
    match verification {
        Verification::Verified => {}
        Verification::Unverified => unverified = true,
        Verification::Changed => return Err(changed_since_scan(query)),
    }
    let outline = match (cut_file, bytes) {
        (Some(cf), _) => VerifiedOutline::Checked(cf.outline),
        (None, Some(bytes)) if start < end => {
            // A file whose parse panicked keeps its rows, without enclosing names.
            let parsed_outline = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                super::enclosing::outline_of(&bytes, None, &source, security, scope.outlines)
            }))
            .unwrap_or(None);
            VerifiedOutline::Checked(parsed_outline)
        }
        (None, _) => VerifiedOutline::Unchecked,
    };
    for offset in rewritten {
        let matched = &file.matches[start + offset];
        file_redacted.push((file.path.clone(), matched.line, matched.column));
    }
    file_redacted.extend(hidden.into_redacted(&file.path));
    Ok(ShownVerified {
        source,
        left_out,
        unverified,
        note_whole,
        outline,
        redacted: file_redacted,
    })
}

fn apply_shown_verified(
    verified: ShownVerified,
    parsed: &mut octocode_engine::types::TextSearchResult,
    security: &ContentSecurity,
    outlines: &mut Outlines,
    redacted: &mut Redacted,
    unverified: &mut bool,
) {
    match verified.left_out {
        Some(LeftOutNote::Gone(counted)) => {
            note_left_out(&mut parsed.stats, &verified.source, || {
                "gone since the search matched it".to_owned()
            });
            uncount(&mut parsed.stats, counted);
        }
        Some(LeftOutNote::Unreached(count)) => {
            note_left_out(&mut parsed.stats, &verified.source, || {
                format!(
                    "changed while the page read it; {count} matched line(s) no read reached were left out"
                )
            });
        }
        None => {}
    }
    if verified.note_whole {
        security.note_judged_whole(&verified.source);
    }
    if let VerifiedOutline::Checked(outline) = verified.outline {
        outlines.insert(verified.source, outline);
    }
    *unverified |= verified.unverified;
    redacted.extend(verified.redacted);
}

/// Tests: one write per registered source, made after a page rebuilt the
/// source's values and before its secret check reads it, as a writer racing
/// the call makes it.
#[cfg(any(test, feature = "test-support"))]
pub type CheckRace = (std::path::PathBuf, Box<dyn FnOnce() + Send>);

/// Tests: the writes [`before_check`] makes, by canonical source path.
#[cfg(any(test, feature = "test-support"))]
pub static BEFORE_CHECK: std::sync::Mutex<Vec<CheckRace>> = std::sync::Mutex::new(Vec::new());

/// Tests: the writes made before a page first checks a matched file against
/// the read policy, by canonical source path.
#[cfg(test)]
pub(super) static BEFORE_VALIDATE: std::sync::Mutex<Vec<CheckRace>> =
    std::sync::Mutex::new(Vec::new());

/// Tests: makes the write registered for `source` in [`BEFORE_CHECK`], once,
/// returning whether a registered write fired.
#[cfg(any(test, feature = "test-support"))]
fn before_check(source: &std::path::Path) -> bool {
    race(&BEFORE_CHECK, source)
}

/// Tests: makes the write registered for `source` in `races`, once, returning
/// whether a registered write fired.
#[cfg(any(test, feature = "test-support"))]
fn race(races: &std::sync::Mutex<Vec<CheckRace>>, source: &std::path::Path) -> bool {
    let due = {
        let mut races = races
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        races
            .iter()
            .position(|(path, _)| path == source)
            .map(|at| races.remove(at).1)
    };
    if let Some(write) = due {
        write();
        true
    } else {
        false
    }
}

/// Outlines the files a page cut prices names by (see
/// [`super::layout::NamePricing`]), each read within the parse cap once the
/// read policy passes it and parsed in parallel; each parsed outline is
/// kept in `cut` for the page's shown files. A file the policy denies or
/// that cannot be read is unread (its rows reserve). A stored scan's file
/// that no longer hashes to the bytes it matched restarts, as on the page
/// that shows it, so a continuation never cuts other pages.
pub(super) fn outline_for_cut(
    scope: &PageScope<'_, impl CancellationCheck>,
    files: &[(usize, &octocode_engine::types::TextSearchFile)],
    cut: &mut CutOutlines,
    prepared_cut: Option<&PreparedOutlines>,
) -> Result<Vec<(usize, FilePrice)>, ToolError> {
    use octocode_engine::stamp::SourceStamp;
    static STAMPED_OUTLINES: octocode_tools_shared::page_memo::PageMemo<(
        SourceStamp,
        super::sources::Digest,
        Option<super::enclosing::Outline>,
    )> = octocode_tools_shared::page_memo::PageMemo::reusable();

    if files.is_empty() {
        return Ok(Vec::new());
    }
    let declaring = super::enclosing::declaring_symbol(scope.query);
    let settle_now = octocode_engine::stamp::settle_clock();
    let whole_limit = octocode_runtime_base::security::SourceLimits::REAL.whole_source;
    let mut out = Vec::with_capacity(files.len());
    let mut remaining = Vec::new();
    if let Some(prepared) = prepared_cut {
        let mut map = prepared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for &(index, file) in files {
            let source = scope.output_root.join(&file.path);
            match map.remove(&source) {
                Some(FreshRead::Read(cut_file)) => {
                    let price = FilePrice::of(file, cut_file.outline.as_ref(), declaring);
                    cut.insert(index, *cut_file);
                    out.push((index, price));
                }
                Some(FreshRead::Unread) => {}
                None => remaining.push((index, file)),
            }
        }
    } else {
        remaining.extend_from_slice(files);
    }
    if remaining.is_empty() {
        return Ok(out);
    }
    let workers = octocode_tools_shared::workers::workers(remaining.len(), None);
    let mut work = remaining;

    let resolved = octocode_tools_shared::workers::try_each_parallel(
        &mut work,
        workers,
        |&mut (index, file)| -> Result<Option<(usize, CutFile, FilePrice)>, ToolError> {
            scope.cancel.check().map_err(ToolError::cancelled)?;
            let source = scope.output_root.join(&file.path);
            if validate_matched(scope.paths, &source).is_err() {
                return Ok(None);
            }
            let expected = (scope.expected_digest)(&source);
            let source_key = source.to_string_lossy();
            if let Some((cached_stamp, cached_digest, cached_outline)) =
                STAMPED_OUTLINES.get(source_key.as_ref(), "", Clone::clone)
                && let Some(stamp) = std::fs::symlink_metadata(&source)
                    .ok()
                    .filter(|m| m.file_type().is_file())
                    .and_then(|m| SourceStamp::settled(&m, settle_now))
                && cached_stamp == stamp
            {
                if let super::sources::Expected::Stored(stored) = expected
                    && stored != Some(cached_digest)
                {
                    return Err(changed_since_scan(scope.query));
                }
                let price = FilePrice::of(file, cached_outline.as_ref(), declaring);
                let cut_file = CutFile {
                    stamp: Some(stamp),
                    digest: Some(cached_digest),
                    outline: cached_outline,
                    bytes: None,
                };
                return Ok(Some((index, cut_file, price)));
            }

            let Some(read_source) = read_regular_for_cut(&source, whole_limit) else {
                return Ok(None);
            };
            let bytes = read_source.bytes;
            let read_settled = SourceStamp::settled(&read_source.metadata, settle_now)
                .filter(|stamp| stamp.size == bytes.len() as u64);
            let digest = if matches!(expected, super::sources::Expected::Stored(_))
                || read_settled.is_some()
            {
                Some(octocode_engine::digest::sha256_digest(&bytes))
            } else {
                None
            };
            if let super::sources::Expected::Stored(stored) = expected
                && stored != digest
            {
                return Err(changed_since_scan(scope.query));
            }
            let outline = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                super::enclosing::outline_of(
                    &bytes,
                    digest,
                    &source,
                    scope.security,
                    scope.outlines,
                )
            }))
            .unwrap_or(None);

            if let (Some(stamp), Some(digest)) = (read_settled, digest) {
                let weight = std::mem::size_of::<(SourceStamp, super::sources::Digest)>()
                    + outline
                        .as_ref()
                        .map_or(0, super::enclosing::Outline::weight);
                STAMPED_OUTLINES.put(
                    source_key.into_owned(),
                    String::new(),
                    weight,
                    (stamp, digest, outline.clone()),
                );
            }
            let price = FilePrice::of(file, outline.as_ref(), declaring);
            let keep_bytes =
                read_settled.is_some() && bytes.len() <= scope.security.limits().whole_source;
            let cut_file = CutFile {
                stamp: read_settled,
                digest: read_settled.and(digest),
                outline,
                bytes: keep_bytes.then(|| std::sync::Arc::<[u8]>::from(bytes)),
            };
            Ok(Some((index, cut_file, price)))
        },
    )?;

    for item in resolved.into_iter().flatten() {
        let (index, cut_file, price) = item;
        cut.insert(index, cut_file);
        out.push((index, price));
    }
    Ok(out)
}

/// The price [`outline_for_cut`] gives the names of a fresh scan's `file`,
/// outlined now on this thread: a traversal stream prices each file it
/// commits by it, so its page fills where the cut ends
/// ([`super::layout::page_fill`]). Keeps any settled `CutFile` in `prepared`
/// so `outline_for_cut` and `verify_shown` reuse the same read without
/// reopening or re-hashing the file.
pub(super) fn stream_price(
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    output_root: &std::path::Path,
    security: &ContentSecurity,
    saved: Option<&super::enclosing::SavedOutlines>,
    file: &octocode_engine::types::TextSearchFile,
    (prepared, declaring): (&PreparedOutlines, Option<&str>),
) -> FilePrice {
    let source = output_root.join(&file.path);
    let mut map = prepared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !map.contains_key(&source) {
        drop(map);
        let read = fresh_outline(paths, &source, security, saved);
        map = prepared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.entry(source.clone()).or_insert(read);
    }
    match map.get(&source) {
        Some(FreshRead::Read(cut_file)) => {
            FilePrice::of(file, cut_file.outline.as_ref(), declaring)
        }
        Some(FreshRead::Unread) | None => FilePrice::Unread,
    }
}

/// Outlines the fresh scan's file at `path` (as the stream names it) ahead
/// of its commit, on the thread that searched it, so [`stream_price`] finds
/// the outline kept and the commit, which runs in walk order, parses
/// nothing. Only a file of an outlined language is read.
pub(super) fn prepare_outline(
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    output_root: &std::path::Path,
    security: &ContentSecurity,
    saved: Option<&super::enclosing::SavedOutlines>,
    path: &str,
    prepared: &PreparedOutlines,
) {
    let source = output_root.join(path);
    if super::enclosing::outlined_language(&source) {
        let read = fresh_outline(paths, &source, security, saved);
        prepared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(source, read);
    }
}

/// What [`prepare_outline`] read of each file a stream searched, keyed by
/// resolved path (`output_root.join(path)`), until [`outline_for_cut`] takes
/// it for the page cut: one read serves pricing, cut, materialization, and
/// secret verification.
pub(crate) type PreparedOutlines =
    std::sync::Arc<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, FreshRead>>>;

/// A fresh scan's file as a page cut reads it for its outline.
pub(crate) enum FreshRead {
    /// The policy denies it or it cannot be read: its rows reserve.
    Unread,
    /// [`CutFile`] carrying the outline, settled stamp, digest, and bytes
    /// read once for pricing, cut, and secret verification.
    Read(Box<CutFile>),
}

/// The outline and settled read of a fresh scan's file at `source`, read
/// within the parse cap once the read policy passes it.
fn fresh_outline(
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    source: &std::path::Path,
    security: &ContentSecurity,
    saved: Option<&super::enclosing::SavedOutlines>,
) -> FreshRead {
    use octocode_engine::stamp::SourceStamp;
    if validate_matched(paths, source).is_err() {
        return FreshRead::Unread;
    }
    let whole_limit = octocode_runtime_base::security::SourceLimits::REAL.whole_source;
    let Some(read_source) = read_regular_for_cut(source, whole_limit) else {
        return FreshRead::Unread;
    };
    let bytes = read_source.bytes;
    let settle_now = octocode_engine::stamp::settle_clock();
    let read_settled = SourceStamp::settled(&read_source.metadata, settle_now)
        .filter(|stamp| stamp.size == bytes.len() as u64);
    let digest = read_settled.map(|_| octocode_engine::digest::sha256_digest(&bytes));
    let outline = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        super::enclosing::outline_of(&bytes, digest, source, security, saved)
    }))
    .unwrap_or(None);
    let keep_bytes = read_settled.is_some() && bytes.len() <= security.limits().whole_source;
    FreshRead::Read(Box::new(CutFile {
        stamp: read_settled,
        digest,
        outline,
        bytes: keep_bytes.then(|| std::sync::Arc::<[u8]>::from(bytes)),
    }))
}

/// What [`outline_for_cut`] read and parsed of a candidate page file, so
/// [`verify_shown`] can reuse a settled read without reopening the file.
#[derive(Clone)]
pub(crate) struct CutFile {
    stamp: Option<octocode_engine::stamp::SourceStamp>,
    digest: Option<super::sources::Digest>,
    outline: Option<super::enclosing::Outline>,
    bytes: Option<std::sync::Arc<[u8]>>,
}

/// Outlines and settled reads a page cut prepared, by file index (see
/// [`outline_for_cut`]).
pub(super) type CutOutlines = std::collections::HashMap<usize, CutFile, foldhash::fast::FixedState>;

#[cfg(test)]
static CUT_READS_BY_PATH: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, usize>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

#[cfg(test)]
fn cut_reads_of(source: &std::path::Path) -> usize {
    CUT_READS_BY_PATH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(source)
        .copied()
        .unwrap_or(0)
}

fn read_regular_for_cut(
    source: &std::path::Path,
    whole_limit: usize,
) -> Option<octocode_engine::text::Source> {
    #[cfg(test)]
    {
        *CUT_READS_BY_PATH
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(source.to_path_buf())
            .or_default() += 1;
    }
    octocode_engine::text::read_regular(source, octocode_engine::num::saturating_u64(whole_limit))
        .ok()
}
