//! The judged source behind a row that names its file: read once a request,
//! through the read policy, and judged whole ([`octocode_runtime_base::security::JudgedText`]).
//! Every tool that shows text of a local source cuts it from here by
//! position, so a search hit, an AST node, an LSP snippet and a read of the
//! same lines show the same redaction. What the pass made of a text is kept
//! by the text's digest ([`judged`]), so a text is scanned once while its
//! pass is kept, whichever row, page, request or tool asks next.
use crate::page_memo::PageMemo;
use foldhash::HashMap;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::security::{ContentSecurity, JudgedText, WholePass};
use octocode_security::Edits;
use serde_json::Value;
use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

/// What the whole-source pass made of a text it changed
/// ([`WholePass`]), as the store keeps it; `None` for a
/// pass that replaced nothing.
type Pass = Option<Kept>;

#[derive(Clone)]
struct Kept {
    /// The text a read serves.
    clean: Arc<str>,
    /// What the pass replaced, by position.
    edits: Arc<Edits>,
    /// `clean` is the scanner's own text ([`WholePass::scanned`]).
    scanned: bool,
}

/// The pass of every source a tool judged whole, kept by the digest of the
/// text judged, the path it was judged at and the scanner's limits: all a
/// pass reads. A source's text is judged once while its pass is kept, across
/// rows, pages, requests and tools; a file whose text changed has another
/// digest and is judged again. A kept pass holds no source text, and a pass
/// that replaced nothing holds nothing. Weighed against the one process
/// budget, in memory only ([`PageMemo`]): eviction or expiry costs a scan.
static PASSES: PageMemo<Pass> = PageMemo::reusable();

/// The whole-source pass over `raw`, the decoded text of the file at `path`
/// whose bytes hash to `digest`: the one kept of this text at this path
/// ([`PASSES`]), else a scan now ([`JudgedText::pass`]), whose pass is then
/// kept.
fn pass(raw: &str, digest: &[u8; 32], path: &Path, security: &ContentSecurity) -> Pass {
    let key = format!("{}\n{}", hex::encode(digest), path.to_string_lossy());
    let policy = format!("{:?}", security.limits());
    if let Some(pass) = PASSES.get(&key, &policy, Clone::clone) {
        return pass;
    }
    let kept = |pass: WholePass| Kept {
        clean: Arc::from(pass.clean),
        edits: Arc::new(pass.edits),
        scanned: pass.scanned,
    };
    let pass: Pass = JudgedText::pass(raw, path, security).map(kept);
    let weight = pass
        .as_ref()
        .map_or(0, |kept| kept.clean.len() + kept.edits.heap_bytes());
    PASSES.put(key, policy, weight, pass.clone());
    pass
}

/// `raw`, the decoded text of the file at `path` whose bytes hash to
/// `digest`, judged whole ([`JudgedText`]): by the pass kept of this text at
/// this path ([`PASSES`]), else by a scan now, whose pass is then kept.
pub fn judged(raw: &str, digest: &[u8; 32], path: &Path, security: &ContentSecurity) -> JudgedText {
    let pass = pass(raw, digest, path, security);
    JudgedText::judged_as(
        raw,
        path,
        pass.as_ref().map(|kept| (&*kept.clean, &*kept.edits)),
    )
}

/// What `security` makes of `raw`, the decoded text of the file at `path`
/// with no private-key block in it, scanned whole
/// ([`ContentSecurity::sanitize_text`]): the text a read of the source cuts
/// its windows from, `raw` itself when the scan left it as it is. It is the
/// text of the one pass every tool's rows of this source are cut from
/// ([`pass`]), so a second read of an unchanged file scans nothing. A pass
/// that did not say what it replaced kept no text of the scanner's: the
/// text is then scanned for this read.
pub(crate) fn scanned_whole_stamped<'a>(
    raw: &'a str,
    path: &Path,
    settled: Option<octocode_engine::stamp::SourceStamp>,
    security: &ContentSecurity,
) -> std::borrow::Cow<'a, str> {
    match stamped_pass(raw, path, settled, security, None) {
        None => raw.into(),
        Some(kept) if kept.scanned => kept.clean.to_string().into(),
        Some(_) => security.sanitize_text(raw, Some(path)).content,
    }
}

/// What a search's whole read of a local source found, kept by the digest
/// of the file's bytes, the path it was judged at and the scanner's limits,
/// as [`PASSES`] keeps a text's pass: a later search of the same bytes
/// proves them by their digest and reads no line of them for a scan. It
/// holds no text of the source.
static WHOLE_SOURCES: PageMemo<WholeSource> = PageMemo::reusable();
static STAMPED_WHOLE_LINES: PageMemo<(octocode_engine::stamp::SourceStamp, usize)> =
    PageMemo::reusable();

/// A local source a search read whole ([`WHOLE_SOURCES`]).
#[derive(Clone, Copy)]
pub struct WholeSource {
    /// How many lines the read found.
    pub lines: usize,
    /// The digest of the text the read judged (its lines, as the search
    /// decoded them), when the pass replaced any of it: the key its pass is
    /// kept by ([`judged`]). `None` when the pass replaced nothing, so its
    /// rows show their own bytes.
    pub redacted_text: Option<[u8; 32]>,
}

/// What a whole read of the source at `path` whose bytes hash to `bytes`
/// found ([`keep_whole_source`]), when one is kept.
pub fn whole_source(
    bytes: &[u8; 32],
    path: &Path,
    security: &ContentSecurity,
) -> Option<WholeSource> {
    let key = format!("{}\n{}", hex::encode(bytes), path.to_string_lossy());
    WHOLE_SOURCES.get(&key, &format!("{:?}", security.limits()), |found| *found)
}

/// Keep what a whole read of the source at `path` whose bytes hash to
/// `bytes` found.
pub fn keep_whole_source(
    bytes: &[u8; 32],
    path: &Path,
    security: &ContentSecurity,
    found: WholeSource,
) {
    let key = format!("{}\n{}", hex::encode(bytes), path.to_string_lossy());
    let policy = format!("{:?}", security.limits());
    WHOLE_SOURCES.put(key, policy, std::mem::size_of::<WholeSource>(), found);
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(meta) = std::fs::symlink_metadata(&canonical)
        && let Some(stamp) = octocode_engine::stamp::SourceStamp::settled(
            &meta,
            octocode_engine::stamp::settle_clock(),
        )
        && stamp.inode != 0
    {
        STAMPED_WHOLE_LINES.put(
            canonical.to_string_lossy().into_owned(),
            String::new(),
            std::mem::size_of::<(octocode_engine::stamp::SourceStamp, usize)>(),
            (stamp, found.lines),
        );
    }
}

/// Known line count for a settled workspace file already read into
/// [`WHOLE_SOURCES`] or [`STAMPED_JUDGED_SOURCES`], avoiding redundant file
/// opens when `structureSearch` ranks or renders line counts.
#[must_use]
pub fn known_settled_lines(
    canonical_path: &Path,
    stamp: octocode_engine::stamp::SourceStamp,
) -> Option<usize> {
    if stamp.inode == 0 {
        return None;
    }
    let key = canonical_path.to_str()?;
    if let Some(Some(lines)) = STAMPED_WHOLE_LINES.get(key, "", |&(cached_stamp, lines)| {
        (cached_stamp == stamp).then_some(lines)
    }) {
        return Some(lines);
    }
    STAMPED_JUDGED_SOURCES
        .get(key, "", |entry| {
            (entry.stamp == stamp && entry.digest.is_none())
                .then(|| octocode_engine::text::LineCount::of(entry.raw.raw().as_bytes()))
        })
        .flatten()
}

/// [`judged`] of a text whose digest is not known yet.
pub fn judged_text(raw: &str, path: &Path, security: &ContentSecurity) -> JudgedText {
    judged_text_stamped(raw, path, None, security)
}

/// [`judged_text`] with an optional settled [`octocode_engine::stamp::SourceStamp`]
/// so unchanged workspace files skip SHA-256 hashing and regex rescanning across
/// `localSearch`, `astSearch`, `lspSearch`, and `localFetch`.
pub fn judged_text_stamped(
    raw: &str,
    path: &Path,
    settled: Option<octocode_engine::stamp::SourceStamp>,
    security: &ContentSecurity,
) -> JudgedText {
    let found = stamped_pass(raw, path, settled, security, None);
    JudgedText::judged_as(
        raw,
        path,
        found.as_ref().map(|kept| (&*kept.clean, &*kept.edits)),
    )
}

#[derive(Clone)]
struct StampedPass {
    stamp: octocode_engine::stamp::SourceStamp,
    raw_len: usize,
    /// Content digest required on filesystems without reliable inode + ctime
    /// identity (`stamp.inode == 0`), `None` when `inode != 0`.
    digest: Option<[u8; 32]>,
    limits: octocode_runtime_base::security::SourceLimits,
    pass: Pass,
}

#[derive(Clone)]
struct StampedJudgedSource {
    stamp: octocode_engine::stamp::SourceStamp,
    raw_len: usize,
    digest: Option<[u8; 32]>,
    limits: octocode_runtime_base::security::SourceLimits,
    raw: Arc<JudgedText>,
    shown: Arc<JudgedText>,
}

/// Settled-stamp shortcut over [`PASSES`] so repeated local tool calls on
/// unchanged workspace files skip SHA-256 hashing and hex key formatting.
static STAMPED_PASSES: PageMemo<StampedPass> = PageMemo::reusable();

/// Settled-stamp shortcut over decoded [`JudgedText`] so AST / LSP row judging
/// reuses sources already read and judged during the same call or across calls
/// without re-opening unchanged files.
static STAMPED_JUDGED_SOURCES: PageMemo<StampedJudgedSource> = PageMemo::reusable();

fn inodeless_digest(stamp: octocode_engine::stamp::SourceStamp, raw: &[u8]) -> Option<[u8; 32]> {
    (stamp.inode == 0).then(|| octocode_engine::digest::sha256_digest(raw))
}

/// The digest of `raw`: the one `read` holds when `raw` is decoded in place
/// from it, else hashed now.
fn digest_of(raw: &[u8], read: Option<&octocode_engine::digest::LazyDigest<'_>>) -> [u8; 32] {
    read.and_then(|read| read.of(raw))
        .unwrap_or_else(|| octocode_engine::digest::sha256_digest(raw))
}

/// The pass of `raw` at `path`, kept by its settled stamp. `read`, when
/// given, is the read `raw` was decoded from: a text decoded in place shares
/// the read's digest, so the bytes are hashed once.
fn stamped_pass(
    raw: &str,
    path: &Path,
    settled: Option<octocode_engine::stamp::SourceStamp>,
    security: &ContentSecurity,
    read: Option<&octocode_engine::digest::LazyDigest<'_>>,
) -> Pass {
    let limits = security.limits();
    let required_digest = settled
        .filter(|stamp| stamp.inode == 0)
        .map(|_| digest_of(raw.as_bytes(), read));
    if let Some(stamp) = settled
        && let Some(key) = path.to_str()
        && let Some(Some(pass_hit)) = STAMPED_PASSES.get(key, "", |entry| {
            (entry.stamp == stamp
                && entry.raw_len == raw.len()
                && entry.digest == required_digest
                && entry.limits == limits)
                .then(|| entry.pass.clone())
        })
    {
        return pass_hit;
    }
    let digest = required_digest.unwrap_or_else(|| digest_of(raw.as_bytes(), read));
    let found = pass(raw, &digest, path, security);
    if let Some(stamp) = settled {
        let key = path.to_string_lossy().into_owned();
        let weight = std::mem::size_of::<StampedPass>()
            + found
                .as_ref()
                .map_or(0, |kept| kept.clean.len() + kept.edits.heap_bytes());
        STAMPED_PASSES.put(
            key,
            String::new(),
            weight,
            StampedPass {
                stamp,
                raw_len: raw.len(),
                digest: required_digest,
                limits,
                pass: found.clone(),
            },
        );
    }
    found
}

/// [`judged_text`] backed by [`STAMPED_JUDGED_SOURCES`] and [`STAMPED_PASSES`]
/// when `path` is a settled workspace file, avoiding redundant SHA-256 hashing
/// and secret rescanning across tools.
pub fn judged_text_cached_at(
    raw: &str,
    path: &Path,
    security: &ContentSecurity,
) -> Arc<JudgedText> {
    let limits = security.limits();
    let settled = std::fs::symlink_metadata(path).ok().and_then(|meta| {
        octocode_engine::stamp::SourceStamp::settled(&meta, octocode_engine::stamp::settle_clock())
    });
    let required_digest = settled.and_then(|stamp| inodeless_digest(stamp, raw.as_bytes()));
    if let Some(stamp) = settled
        && let Some(key) = path.to_str()
        && let Some(Some(hit)) = STAMPED_JUDGED_SOURCES.get(key, "", |entry| {
            (entry.stamp == stamp
                && entry.raw_len == raw.len()
                && entry.digest == required_digest
                && entry.limits == limits)
                .then(|| Arc::clone(&entry.raw))
        })
    {
        return hit;
    }
    let computed = Arc::new(judged_text_stamped(raw, path, settled, security));
    if let Some(stamp) = settled {
        let shown = Arc::new(computed.as_shown());
        let weight = raw.len().saturating_mul(4).saturating_add(256);
        STAMPED_JUDGED_SOURCES.put(
            path.to_string_lossy().into_owned(),
            String::new(),
            weight,
            StampedJudgedSource {
                stamp,
                raw_len: raw.len(),
                digest: required_digest,
                limits,
                raw: Arc::clone(&computed),
                shown,
            },
        );
    }
    computed
}

/// [`judged_text`] when its pass replaced any of `raw`; `None` when it
/// replaced nothing, so no judgment (which owns a copy of `raw`) is made
/// for a caller that serves such a text as it is.
pub fn redacted_text(raw: &str, path: &Path, security: &ContentSecurity) -> Option<JudgedText> {
    redacted_text_stamped(raw, path, None, security, None)
}

/// [`redacted_text`] with an optional settled [`octocode_engine::stamp::SourceStamp`]
/// so unchanged files skip re-hashing `raw` across repeated searches, and the
/// `read` `raw` was decoded from, whose digest a text decoded in place shares.
pub fn redacted_text_stamped(
    raw: &str,
    path: &Path,
    settled: Option<octocode_engine::stamp::SourceStamp>,
    security: &ContentSecurity,
    read: Option<&octocode_engine::digest::LazyDigest<'_>>,
) -> Option<JudgedText> {
    let kept = stamped_pass(raw, path, settled, security, read)?;
    Some(JudgedText::judged_as(
        raw,
        path,
        Some((&kept.clean, &kept.edits)),
    ))
}

/// The sources a row's files name, each read and judged once.
pub struct RowSources<'a> {
    paths: &'a PathPolicy,
    security: &'a ContentSecurity,
    read: RefCell<HashMap<String, Option<Arc<JudgedText>>>>,
    /// Placeholders this request's cuts put in its rows.
    redacted: std::cell::Cell<usize>,
    /// The rows' positions count the text a read shows of each source, and
    /// their texts are cut from it ([`JudgedText::as_shown`]).
    shown: bool,
}

impl<'a> RowSources<'a> {
    pub fn new(paths: &'a PathPolicy, security: &'a ContentSecurity) -> Self {
        Self {
            paths,
            security,
            read: RefCell::default(),
            redacted: std::cell::Cell::new(0),
            shown: false,
        }
    }

    /// [`Self::new`] for rows whose positions and texts count the text a
    /// read shows of their source (astSearch matches that text): each source
    /// is judged as that text, its placeholders shown as themselves.
    pub fn as_shown(paths: &'a PathPolicy, security: &'a ContentSecurity) -> Self {
        Self {
            shown: true,
            ..Self::new(paths, security)
        }
    }

    /// The judged source of the file a row names as `shown`. `None` when the
    /// read policy refuses it, it cannot be read, or it is larger than a
    /// source judged whole: its rows are then left to the output gate.
    pub fn source(&self, shown: &str) -> Option<Arc<JudgedText>> {
        if let Some(known) = self.read.borrow().get(shown) {
            return known.clone();
        }
        let judged = self.paths.validate_read(shown).ok().and_then(|validated| {
            let limits = self.security.limits();
            let path = &validated.canonical;
            let settled = std::fs::symlink_metadata(path).ok().and_then(|meta| {
                (meta.len() <= limits.whole_source_bytes()).then(|| {
                    octocode_engine::stamp::SourceStamp::settled(
                        &meta,
                        octocode_engine::stamp::settle_clock(),
                    )
                })?
            });
            if let Some(stamp) = settled
                && stamp.inode != 0
                && let Some(key) = path.to_str()
                && let Some(Some(cached)) = STAMPED_JUDGED_SOURCES.get(key, "", |entry| {
                    (entry.stamp == stamp && entry.digest.is_none() && entry.limits == limits).then(
                        || {
                            if self.shown {
                                Arc::clone(&entry.shown)
                            } else {
                                Arc::clone(&entry.raw)
                            }
                        },
                    )
                })
            {
                self.security.note_judged_whole(path);
                return Some(cached);
            }
            let bytes = crate::source::read_bounded(path, limits.whole_source).ok()?;
            let text = octocode_engine::text::decode(&bytes).text;
            let required_digest =
                settled.and_then(|stamp| inodeless_digest(stamp, text.as_bytes()));
            if let Some(stamp) = settled
                && stamp.inode == 0
                && let Some(key) = path.to_str()
                && let Some(Some(cached)) = STAMPED_JUDGED_SOURCES.get(key, "", |entry| {
                    (entry.stamp == stamp
                        && entry.raw_len == text.len()
                        && entry.digest == required_digest
                        && entry.limits == limits)
                        .then(|| {
                            if self.shown {
                                Arc::clone(&entry.shown)
                            } else {
                                Arc::clone(&entry.raw)
                            }
                        })
                })
            {
                self.security.note_judged_whole(path);
                return Some(cached);
            }
            let raw_judged = if settled.is_some() {
                let judged_arc = Arc::new(judged_text_stamped(&text, path, settled, self.security));
                self.security.note_judged_whole(path);
                judged_arc
            } else {
                self.security.judge_source(&text, path, |digest| {
                    judged(&text, digest, path, self.security)
                })
            };
            let shown_judged = Arc::new(raw_judged.as_shown());
            if let Some(stamp) = settled {
                let weight = text.len().saturating_mul(4).saturating_add(256);
                STAMPED_JUDGED_SOURCES.put(
                    path.to_string_lossy().into_owned(),
                    String::new(),
                    weight,
                    StampedJudgedSource {
                        stamp,
                        raw_len: text.len(),
                        digest: required_digest,
                        limits,
                        raw: Arc::clone(&raw_judged),
                        shown: Arc::clone(&shown_judged),
                    },
                );
            }
            Some(if self.shown { shown_judged } else { raw_judged })
        });
        self.read
            .borrow_mut()
            .insert(shown.to_owned(), judged.clone());
        judged
    }

    /// Replace the string at `leaf` by what `source` shows of it, a fragment
    /// that starts on the 1-based `line` at the 0-based `column` (see
    /// [`JudgedText::fragment`]), and record it as shown. `suffix` is text
    /// the runtime wrote after the fragment (a clip marker).
    pub fn judge_leaf(
        &self,
        leaf: &mut Value,
        source: &JudgedText,
        (line, column): (usize, Option<usize>),
        suffix: &str,
    ) {
        let Some(text) = leaf.as_str() else {
            return;
        };
        let body = text.strip_suffix(suffix).unwrap_or(text);
        let (shown, judged) = source.fragment(line, column, body);
        if !judged {
            return;
        }
        let changed = shown != body;
        let shown = if suffix.is_empty() || body.len() == text.len() {
            shown.into_owned()
        } else {
            format!("{shown}{suffix}")
        };
        self.put(leaf, source, shown, changed);
    }

    /// Replace the name at `leaf` (a declaration's, a symbol's) by what
    /// `source` shows of it. A name is an identifier: at `at`, its 1-based
    /// line and 0-based column, it is the source's own bytes there, hidden
    /// only where the pass replaced bytes of the name itself
    /// ([`JudgedText::cut`]), whatever the rest of its line holds. A name
    /// that is not the source's text at that place, or states none (a
    /// display name, a name another row declares), is a fact with no place:
    /// each value the pass replaced shows in it as its placeholder
    /// ([`JudgedText::scrubbed`]), and a name that holds none is left to the
    /// output gate.
    pub fn judge_name(&self, leaf: &mut Value, source: &JudgedText, at: Option<(usize, usize)>) {
        let Some(text) = leaf.as_str() else {
            return;
        };
        let placed = at.and_then(|(line, column)| source.place(line, Some(column), text));
        let shown = match placed {
            Some(at) => source.cut(at).into_owned(),
            None => match source.scrubbed(text) {
                Some(scrubbed) => scrubbed,
                None => return,
            },
        };
        let changed = shown != text;
        self.put(leaf, source, shown, changed);
    }

    /// Put `shown`, what `source` shows of the text at `leaf`, there, and
    /// record it as shown.
    pub fn put(&self, leaf: &mut Value, source: &JudgedText, shown: String, changed: bool) {
        if changed {
            let before = leaf
                .as_str()
                .map_or(0, octocode_runtime_base::security::placeholders);
            self.redacted.set(
                self.redacted.get()
                    + octocode_runtime_base::security::placeholders(&shown).saturating_sub(before),
            );
        } else if self.shown && source.is_redacted() {
            // The shown text's placeholders stand in the leaf already.
            self.redacted
                .set(self.redacted.get() + octocode_runtime_base::security::placeholders(&shown));
        }
        self.security.show(source.path(), &shown);
        if changed {
            *leaf = Value::String(shown);
        }
    }

    /// Marks `data` redacted, when a cut of this request replaced any of its
    /// text ([`octocode_runtime_base::security::mark_redacted`]).
    pub fn warn(&self, data: &mut Value) {
        if self.redacted.take() > 0 {
            octocode_runtime_base::security::mark_redacted(data);
        }
    }
}

/// A 1-based JSON number as a line, or a 1-based column as a 0-based one.
pub fn number(value: &Value) -> Option<usize> {
    value.as_u64().and_then(|n| usize::try_from(n).ok())
}

#[cfg(test)]
mod tests;
