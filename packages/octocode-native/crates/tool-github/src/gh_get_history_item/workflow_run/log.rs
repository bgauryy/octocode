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
use super::super::source::Source;
use super::super::{SCAN_PATH, validation};
use octocode_github::{ProviderError, RequestContext, RequestSpec};
use std::ops::Range;

/// Bytes the first range read of a log asks for: a log this long arrives
/// whole in one request; a longer one states its size, and its tail is read
/// next. A request size, never a limit on what is read.
const FIRST_READ_BYTES: usize = 1 << 20;

/// What a shown log leaves out, stated once on each row that shows one.
pub(super) const VIEW_NOTE: &str =
    "Logs leave out ANSI escapes and the timestamp GitHub starts each line with.";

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

/// One range read: where the bytes served start, the bytes, and the log's
/// size.
struct Served {
    start: usize,
    bytes: bytes::Bytes,
    total: usize,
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
    let first = fetch(
        source,
        (owner, repo),
        job,
        0..FIRST_READ_BYTES.min(limit),
        context,
    )
    .await?;
    let served = if first.start == 0 && first.bytes.len() >= first.total {
        first
    } else {
        let from = first.total.saturating_sub(limit);
        fetch(source, (owner, repo), job, from..first.total, context).await?
    };
    // A tail that starts inside a line starts at its first whole line.
    let skip = if served.start == 0 {
        0
    } else {
        memchr::memchr(b'\n', &served.bytes).map_or(served.bytes.len(), |at| at + 1)
    };
    let raw = String::from_utf8_lossy(&served.bytes[skip..]);
    let mut shown = shown(&raw);
    source.redact(&mut shown, SCAN_PATH)?;
    Ok(LogText {
        shown,
        unread_bytes: served.start + skip,
        total_bytes: served.total,
    })
}

/// The bytes of `job`'s log in `range`, by an HTTP range read of its signed
/// download. A server that ignores the range serves the whole log; an empty
/// log answers 416 to any range.
async fn fetch(
    source: &Source<'_>,
    (owner, repo): (&str, &str),
    job: u64,
    range: Range<usize>,
    context: &RequestContext,
) -> Result<Served, ProviderError> {
    let id = job.to_string();
    let url = source
        .endpoint()
        .rest(&["repos", owner, repo, "actions", "jobs", &id, "logs"])?;
    let mut spec = RequestSpec::download(url);
    let asked = format!("bytes={}-{}", range.start, range.end.saturating_sub(1))
        .parse()
        .map_err(|_| validation("a log byte range is not a header value"))?;
    spec.headers.insert("range", asked);
    let page = match source.execute(spec, context).await {
        Ok(page) => page,
        Err(error) if error.status == Some(416) => {
            return Ok(Served {
                start: 0,
                bytes: bytes::Bytes::new(),
                total: 0,
            });
        }
        Err(error) => return Err(error),
    };
    let ranged = (page.status == 206)
        .then(|| {
            page.headers
                .get("content-range")
                .and_then(|value| value.to_str().ok())
                .and_then(content_range)
        })
        .flatten();
    Ok(match ranged {
        Some((start, total)) => Served {
            start,
            total: total.unwrap_or(start + page.body.len()),
            bytes: page.body,
        },
        None => Served {
            start: 0,
            total: page.body.len(),
            bytes: page.body,
        },
    })
}

/// The first byte and the whole size a `Content-Range` (`bytes 0-99/1234`)
/// states; the size is `None` when the server does not know it (`*`).
fn content_range(value: &str) -> Option<(usize, Option<usize>)> {
    let (span, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let start = span.split_once('-')?.0.trim().parse().ok()?;
    Some((start, total.trim().parse().ok()))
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
        out.push_str(&line[kept..escape]);
        let end = escape_end(bytes, escape);
        at = end;
        kept = end;
    }
    out.push_str(&line[kept..]);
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
