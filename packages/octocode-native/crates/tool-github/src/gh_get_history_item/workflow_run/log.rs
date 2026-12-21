//! A job's log as a run read shows it: read by byte range from its end, so
//! no log is refused for its size; each line without the timestamp GitHub
//! starts it with and without ANSI escapes (half a log's characters, none
//! of them evidence), stated once on the row; redacted whole before any
//! window is cut from it.
//!
//! Windows are char spans of the shown text that start at a line when one
//! fits. The first ends at the log's last `##[error]` line (the failure,
//! not the cleanup steps after it); the walk then reads back to the start,
//! then over the text after the failure from the end, so walking every
//! window reads each shown char once.
use super::super::SCAN_PATH;
use super::super::source::Source;
use octocode_github::{ProviderError, ProviderErrorKind, RequestContext};
use serde_json::Value;
use std::ops::Range;

/// Bytes the first range read of a log asks for: a log this long arrives
/// whole in one request; a longer one states its size, and its tail is read
/// next. A request size, never a limit on what is read.
const FIRST_READ_BYTES: usize = 1 << 20;

/// The display rule of every log window.
pub(super) const VIEW_NOTE: &str = "Timestamps and ANSI escapes omitted.";

/// How a log window states its run: the log endpoint takes only the job id,
/// so the run is the one the job names ([`octocode_github`]'s job read).
pub(super) struct RunOf {
    pub(super) run: u64,
    /// What the caller must know of `run`: it is not the one asked for, or
    /// nothing confirmed it.
    pub(super) note: Option<String>,
}

impl RunOf {
    pub(super) fn of(asked: u64, job_id: u64, job: Option<&Value>) -> Self {
        let named = job
            .and_then(|job| job.get("run_id"))
            .and_then(Value::as_u64);
        let note = match named {
            Some(run) if run == asked => None,
            Some(run) => Some(format!(
                "Job {job_id} is of run {run}, not of the runId sent ({asked}): runId corrected."
            )),
            None => Some(format!(
                "Fetched by jobId: that run {asked} is the job's is unverified."
            )),
        };
        Self {
            run: named.unwrap_or(asked),
            note,
        }
    }
}

/// How long GitHub can keep the logs of a run: 90 days at most for a public
/// repository on its cloud, up to 400 for any other
/// (<https://docs.github.com/en/organizations/managing-organization-settings/configuring-the-retention-period-for-github-actions-artifacts-and-logs-in-your-organization>).
/// On 2026-12-17 the logs of cli/cli, vitejs/vite, nodejs/node and
/// rust-lang/cargo were gone from 91 days back and served from 89 days on.
#[derive(Clone, Copy)]
pub(super) struct Retention {
    days: i64,
    now: i64,
}

impl Retention {
    pub(super) fn of(run: &Value, cloud: bool, now: i64) -> Self {
        let public = run.pointer("/repository/private").and_then(Value::as_bool) == Some(false);
        Self {
            days: if cloud && public { 90 } else { 400 },
            now,
        }
    }

    /// Whether `job` ended so long ago that no setting keeps its log; a day
    /// over the limit, since GitHub deletes by the day.
    pub(super) fn expired(self, job: &Value) -> bool {
        job.get("completed_at")
            .and_then(Value::as_str)
            .and_then(octocode_runtime_base::civil_date::parse_rfc3339)
            .is_some_and(|(ended, _)| self.now - ended > (self.days + 1) * 86_400)
    }

    /// Why the failed jobs of a page offer no log.
    pub(super) fn note(self) -> String {
        format!(
            "Failed jobs without next.log ended over {} days ago, the longest GitHub keeps this repository's logs: those are expired.",
            self.days
        )
    }
}

/// The line GitHub marks a step's failure with.
const ERROR_MARK: &str = "##[error]";

/// A job's log as it is shown: the whole log, or, past the body limit, its
/// tail from its first whole line.
pub(super) struct LogText {
    /// The shown, redacted text.
    pub(super) shown: String,
    /// Bytes of the log before the shown tail (0: the whole log is shown).
    pub(super) unread_bytes: usize,
    /// The log's size in bytes as GitHub serves it.
    pub(super) total_bytes: usize,
}

impl LogText {
    /// The warning a tail-only log states: what stays unread, and why.
    pub(super) fn unread_warning(&self, job: u64, limit: usize) -> Option<String> {
        (self.unread_bytes > 0).then(|| {
            format!(
                "Job {job}'s log is {} bytes, past the {limit}-byte read limit: its first {} bytes stay unread; its windows walk the rest.",
                self.total_bytes, self.unread_bytes
            )
        })
    }
}

/// Lookbehind bytes read before a tail slice so multi-line secrets (such as PEM
/// private-key blocks) whose header precedes `from` are redacted across the
/// slice boundary.
const REDACT_LOOKBEHIND_BYTES: usize = 4 * 1024;

/// GitHub serves a public repository's job log to any signed-in caller and
/// answers an anonymous one 403 "Must have admin rights to Repository", which
/// names a right nobody needs: without a credential the refusal is the
/// missing token, so the row's recovery is to sign in. A log past its
/// retention answers 410 with the body "Server Error": the ids are right, and
/// the failure says what GitHub's words do not.
fn refusal(error: ProviderError, job: u64, context: &RequestContext) -> ProviderError {
    if error.status == Some(410) {
        return ProviderError {
            message: format!(
                "The log of job {job} has expired: GitHub deletes a job's log after its retention period (90 days by default)."
            )
            .into_boxed_str(),
            ..error
        };
    }
    if error.kind != ProviderErrorKind::Permission || context.resolved_credential().is_some() {
        return error;
    }
    let mut refused = ProviderError::new(
        ProviderErrorKind::Authentication,
        "job logs need a token; this call ran without one.",
    );
    refused.status = error.status;
    refused
}

/// `job`'s log, shown and redacted ([module docs](self)): read whole when it
/// fits the body limit, else its last `limit` bytes.
pub(super) async fn read(
    source: &Source<'_>,
    (owner, repo): (&str, &str),
    job: u64,
    context: &RequestContext,
) -> Result<LogText, ProviderError> {
    let limit = context.budget.max_body_bytes.max(1);
    let first = source
        .job_log_range(owner, repo, job, 0..FIRST_READ_BYTES.min(limit), context)
        .await
        .map_err(|error| refusal(error, job, context))?;
    let cached_head =
        (first.start == 0 && first.bytes.len() < first.total).then(|| first.bytes.clone());
    let served = if first.start == 0 && first.bytes.len() >= first.total {
        first
    } else {
        let from = first.total.saturating_sub(limit);
        source
            .job_log_range(owner, repo, job, from..first.total, context)
            .await?
    };
    // A tail that starts inside a line starts at its first whole line.
    let skip = if served.start == 0 {
        0
    } else {
        memchr::memchr(b'\n', &served.bytes).map_or(served.bytes.len(), |at| at + 1)
    };
    let unread_bytes = served.start + skip;
    let raw = String::from_utf8_lossy(&served.bytes[skip..]);
    let mut shown = shown(&raw);
    if unread_bytes > 0 && !shown.is_empty() {
        let prefix_shown = lookbehind_prefix(
            source,
            (owner, repo),
            job,
            served.start,
            &served.bytes[..skip],
            cached_head.as_deref(),
            limit,
            context,
        )
        .await?;
        source.redact_tail(&prefix_shown, &mut shown, SCAN_PATH)?;
    } else {
        source.redact(&mut shown, SCAN_PATH)?;
    }
    Ok(LogText {
        shown,
        unread_bytes,
        total_bytes: served.total,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal helper threads job coordinates and cached head bytes"
)]
async fn lookbehind_prefix(
    source: &Source<'_>,
    (owner, repo): (&str, &str),
    job: u64,
    served_start: usize,
    leading_skipped: &[u8],
    cached_head: Option<&[u8]>,
    limit: usize,
    context: &RequestContext,
) -> Result<String, ProviderError> {
    let mut raw_prefix = Vec::new();
    let want_before_served = REDACT_LOOKBEHIND_BYTES
        .saturating_sub(leading_skipped.len())
        .min(limit)
        .min(served_start);
    let look_from = served_start - want_before_served;
    if want_before_served > 0 {
        if let Some(head) = cached_head.and_then(|bytes| bytes.get(look_from..served_start)) {
            raw_prefix.extend_from_slice(head);
        } else {
            let earlier = source
                .job_log_range(owner, repo, job, look_from..served_start, context)
                .await?;
            if earlier.start <= look_from {
                let offset = look_from - earlier.start;
                let end = offset
                    .saturating_add(want_before_served)
                    .min(earlier.bytes.len());
                if let Some(slice) = earlier.bytes.get(offset..end) {
                    raw_prefix.extend_from_slice(slice);
                }
            } else {
                raw_prefix.extend_from_slice(&earlier.bytes);
            }
        }
    }
    raw_prefix.extend_from_slice(leading_skipped);
    // Align a mid-file lookbehind start to its first whole line so partial
    // timestamps cannot obscure line-start key headers.
    let aligned = if look_from > 0 {
        match memchr::memchr(b'\n', &raw_prefix) {
            Some(at) if at + 1 < raw_prefix.len() => &raw_prefix[at + 1..],
            _ => raw_prefix.as_slice(),
        }
    } else {
        raw_prefix.as_slice()
    };
    Ok(shown(&String::from_utf8_lossy(aligned)))
}

/// `raw` as a reader is shown it: a leading byte-order mark, each line's
/// timestamp and every ANSI escape left out.
pub(super) fn shown(raw: &str) -> String {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut out = String::with_capacity(raw.len());
    for line in raw.split_inclusive('\n') {
        let line = line.get(stamp_len(line)..).unwrap_or(line);
        push_without_escapes(&mut out, line);
    }
    out
}

/// Bytes of the `2026-12-04T04:40:01.1234567Z ` stamp GitHub starts a log
/// line with; 0 when the line has none.
fn stamp_len(line: &str) -> usize {
    let bytes = line.as_bytes();
    let digits = |range: Range<usize>| {
        bytes
            .get(range)
            .is_some_and(|run| run.iter().all(u8::is_ascii_digit))
    };
    let at = |index: usize, byte: u8| bytes.get(index) == Some(&byte);
    let stamped = digits(0..4)
        && at(4, b'-')
        && digits(5..7)
        && at(7, b'-')
        && digits(8..10)
        && at(10, b'T')
        && digits(11..13)
        && at(13, b':')
        && digits(14..16)
        && at(16, b':')
        && digits(17..19);
    if !stamped {
        return 0;
    }
    let mut end = 19;
    if at(end, b'.') {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
    }
    if !at(end, b'Z') {
        return 0;
    }
    end += 1;
    if at(end, b' ') {
        end += 1;
    }
    end
}

/// Appends `line` less its ANSI escape sequences: CSI (`ESC [` parameters,
/// intermediates, a final byte), OSC (`ESC ]` to BEL or `ESC \`), and any
/// other two-byte escape. ESC is ASCII, so no UTF-8 sequence is split.
fn push_without_escapes(out: &mut String, line: &str) {
    let bytes = line.as_bytes();
    let mut at = 0;
    let mut kept = 0;
    while let Some(found) = memchr::memchr(0x1b, &bytes[at..]) {
        let escape = at + found;
        out.push_str(line.get(kept..escape).unwrap_or_default());
        let end = escape_end(bytes, escape);
        at = end;
        kept = end;
    }
    out.push_str(line.get(kept..).unwrap_or_default());
}

/// Where the escape sequence starting at `escape` (an ESC byte) ends.
fn escape_end(bytes: &[u8], escape: usize) -> usize {
    let after = escape + 1;
    match bytes.get(after) {
        Some(b'[') => {
            let mut end = after + 1;
            while bytes
                .get(end)
                .is_some_and(|byte| (0x20..=0x3f).contains(byte))
            {
                end += 1;
            }
            if bytes
                .get(end)
                .is_some_and(|byte| (0x40..=0x7e).contains(byte))
            {
                end += 1;
            }
            end
        }
        Some(b']') => {
            let mut end = after + 1;
            while let Some(byte) = bytes.get(end) {
                match byte {
                    0x07 => return end + 1,
                    0x1b if bytes.get(end + 1) == Some(&b'\\') => return end + 2,
                    b'\n' => return end,
                    _ => end += 1,
                }
            }
            end
        }
        Some(byte) if (0x20..=0x7e).contains(byte) => after + 1,
        _ => after,
    }
}

/// Where each window of a shown log sits and what reads on from it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Walk {
    /// Chars in the shown log.
    len: usize,
    /// Where the failure ends: after the last `##[error]` line, else the
    /// log's end (chars).
    failure_end: usize,
}

/// One window: its chars `start..end`, and the `offset` that reads the next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Window {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) next: Option<usize>,
}

impl Walk {
    pub(super) fn of(shown: &str) -> Self {
        let (mut len, mut failure_end) = (0, None);
        for line in shown.split_inclusive('\n') {
            len += line.chars().count();
            if line.starts_with(ERROR_MARK) {
                failure_end = Some(len);
            }
        }
        Self {
            len,
            failure_end: failure_end.unwrap_or(len),
        }
    }

    /// The window a read at `offset` shows, at most `budget` chars: with no
    /// offset, the one that ends at the failure; an offset is the end of the
    /// window it reads. Windows before the failure's end never start before
    /// the log's start, those after it never before the failure's end; the
    /// failure part walks back to the start, then the rest from the end.
    pub(super) fn window(&self, shown: &str, offset: Option<usize>, budget: usize) -> Window {
        let budget = budget.max(1);
        let (floor, end) = match offset {
            Some(offset) if offset > self.failure_end => (self.failure_end, offset.min(self.len)),
            Some(offset) => (0, offset),
            None => (0, self.failure_end),
        };
        let start = super::window_start(shown, floor, end, budget);
        let next = if start > floor {
            Some(start)
        } else if floor == 0 && self.failure_end < self.len {
            Some(self.len)
        } else {
            None
        };
        Window { start, end, next }
    }
}
