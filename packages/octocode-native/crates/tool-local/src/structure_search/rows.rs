//! Listing rows, the one row shape `tree` and `files` share: how a walked
//! entry becomes a row, how rows sort, group and cost on a page, their line
//! counts and independently readable entry identities.
use octocode_runtime_base::response::result::ToolError;
use serde_json::{Value, json};

use octocode_contract_types::{StructureSearchSort, StructureSearchView};
use octocode_engine::types::{FileKind, FileSystemEntry};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::security::ContentSecurity;

mod line_counts;
mod window;

#[cfg(test)]
pub(super) use line_counts::line_count_reads;
pub(super) use line_counts::{FILE_OPEN_WORKERS, Lines, count_lines_with_index};
pub(super) use window::{Ranking, digest_entry, rows_of};

/// What a listed entry is: anything that is neither a directory nor a
/// symlink lists as a file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EntryKind {
    File,
    Directory,
    Symlink,
}

impl From<FileKind> for EntryKind {
    fn from(kind: FileKind) -> Self {
        match kind {
            FileKind::Directory => Self::Directory,
            FileKind::Symlink => Self::Symlink,
            FileKind::File | FileKind::Other => Self::File,
        }
    }
}

/// One listed entry.
pub(super) struct Row {
    /// Directory the entry is listed under, relative to the listed path
    /// (`""` is the path itself).
    pub(super) dir: String,
    pub(super) kind: EntryKind,
    /// The entry relative to the listed path.
    pub(super) path: String,
    /// Redaction replaced part of [`Self::path`]: the row shows redacted text.
    pub(super) redacted: bool,
    /// The engine's name, which the name sort ranks by.
    pub(super) name: String,
    pub(super) size: i64,
    pub(super) modified: f64,
    /// What the entry text states: the content size ([`content_size`]), the
    /// line count the walk read (a line sort's key), the walk's time, and
    /// the key a rank lists by. The text is built for the rows a page shows
    /// ([`Self::entry`], [`Self::ranked`]), not for every walked row.
    stated: Stated,
    /// The walked entry, for the continuation pages' change check.
    pub(super) source: std::path::PathBuf,
    /// The stamp of the walk's `lstat`; `None` when it read none (a view that
    /// shows only names).
    pub(super) stamp: Option<octocode_engine::stamp::SourceStamp>,
}

/// The fields a row's entry text is built from ([`entry_text`]).
#[derive(Clone, Copy)]
struct Stated {
    size: Option<i64>,
    lines: Option<Lines>,
    /// Whole epoch milliseconds.
    modified_ms: Option<i64>,
    key: Option<crate::structure_search::files::SortKey>,
}

impl Row {
    /// What of the row a snapshot binds: what its page shows and cuts by.
    /// The entry texts are functions of these fields ([`Self::entry`],
    /// [`Self::ranked`]), so the fields bind them without building them.
    pub(super) fn shown(&self) -> impl serde::Serialize + '_ {
        let Stated {
            size,
            lines,
            modified_ms,
            key,
        } = self.stated;
        (
            (&self.dir, &self.path, self.kind as u8),
            (size, Lines::class(lines), Lines::count(lines), modified_ms),
            key.map(|key| key as u8),
        )
    }

    /// The name the entry text starts with: the last part of its listed
    /// path.
    pub(super) fn display_name(&self) -> &str {
        self.path
            .rsplit_once('/')
            .map_or(self.path.as_str(), |(_, name)| name)
    }

    /// The entry text inside its directory group ([`entry_text`]).
    pub(super) fn entry(&self) -> String {
        let Stated {
            size,
            lines,
            modified_ms,
            ..
        } = self.stated;
        // The line sort's own key, counted for every file it ranks, is
        // available to the details view without another read.
        entry_text(self.display_name(), self.kind, size, lines, modified_ms)
    }

    /// The entry text of the names-only view: its name and kind, and under
    /// a size, line or time rank the one value it ranks by, so the order is
    /// readable without the details view.
    pub(super) fn ranked(&self) -> String {
        use crate::structure_search::files::SortKey as Key;
        let Stated {
            size,
            lines,
            modified_ms,
            key,
        } = self.stated;
        entry_text(
            self.display_name(),
            self.kind,
            size.filter(|_| key == Some(Key::Bytes)),
            lines.filter(|_| key == Some(Key::TotalLines)),
            modified_ms.filter(|_| key == Some(Key::ModifiedAt)),
        )
    }

    /// The listed directory itself, which is the listing, never one of its
    /// rows.
    fn is_root_dir(entry: &FileSystemEntry, root: &std::path::Path) -> bool {
        entry.entry_type == FileKind::Directory
            && (entry.relative_path.is_empty() || std::path::Path::new(&entry.path) == root)
    }

    /// The path a walked entry is listed under, as delivered: relative to the
    /// walked root (`""` is the root itself, which a file root lists by its
    /// name), redacted, and whether redaction replaced any of it.
    fn listed_path(
        e: &FileSystemEntry,
        root: &std::path::Path,
        security: &ContentSecurity,
    ) -> (String, bool) {
        Self::path_override(e, root, security).unwrap_or_else(|| (e.relative_path.clone(), false))
    }

    /// None means the walk already owns exactly the path we can show and sort by.
    fn path_override(
        e: &FileSystemEntry,
        root: &std::path::Path,
        security: &ContentSecurity,
    ) -> Option<(String, bool)> {
        use std::borrow::Cow;
        let is_root = e.relative_path.is_empty() || std::path::Path::new(&e.path) == root;
        let relative = if is_root {
            root.file_name().unwrap_or_default().to_string_lossy()
        } else {
            Cow::Borrowed(e.relative_path.as_str())
        };
        match security.sanitize_text(&relative, None).content {
            Cow::Borrowed(_) => is_root.then(|| (relative.into_owned(), false)),
            Cow::Owned(text) => Some((text, true)),
        }
    }

    /// The row of a walked entry listed under `path` ([`Self::listed_path`]),
    /// ranked by `key` (`None`: walk order).
    fn of(
        e: &FileSystemEntry,
        (path, redacted): (String, bool),
        lines: Option<Lines>,
        key: Option<crate::structure_search::files::SortKey>,
    ) -> Self {
        let kind = EntryKind::from(e.entry_type);
        let dir = path
            .rsplit_once('/')
            .map_or_else(String::new, |(dir, _)| dir.to_owned());
        let modified_ms = e.modified_ms();
        let size = content_size(e);
        Self {
            dir,
            kind,
            path,
            redacted,
            name: e.name.clone(),
            size: size.unwrap_or(0),
            modified: modified_ms.unwrap_or(0.0),
            stated: Stated {
                size,
                lines,
                // Whole epoch milliseconds, shown as an ISO 8601 instant.
                modified_ms: modified_ms
                    .map(|modified| octocode_runtime_base::num::i64_of_f64(modified.round())),
                key,
            },
            source: std::path::PathBuf::from(&e.path),
            stamp: e.stamp,
        }
    }

    /// The modification time an entry states, to the second
    /// (`YYYY-MM-DDTHH:MM:SSZ`).
    pub(super) fn time(&self) -> String {
        octocode_runtime_base::civil_date::iso8601_secs(
            octocode_runtime_base::num::i64_of_f64(self.modified.round()).div_euclid(1_000),
        )
    }

    /// Whether the text `view` shows ([`Self::shown_as`]) states the row's
    /// time ([`Self::time`]): a details entry's, a paths entry's under a time
    /// rank.
    pub(super) fn states_time(&self, view: StructureSearchView) -> bool {
        self.stated.modified_ms.is_some()
            && (view == StructureSearchView::Details
                || self.stated.key == Some(crate::structure_search::files::SortKey::ModifiedAt))
    }

    /// The entry text `view` shows before a page reads its details.
    pub(super) fn shown_as(&self, view: StructureSearchView) -> String {
        match view {
            StructureSearchView::Paths => self.ranked(),
            StructureSearchView::Details => self.entry(),
        }
    }
}

/// A non-directory entry's size. A directory's own length is its entry table,
/// not content: it is neither shown nor ranked (`sort:size` puts directories
/// last).
fn content_size(entry: &FileSystemEntry) -> Option<i64> {
    entry
        .size
        .filter(|_| EntryKind::from(entry.entry_type) != EntryKind::Directory)
}

/// Files, directories and file bytes of listing rows (`summary`): a
/// non-directory row is a file; bytes are regular files' (a symlink's own
/// length is no content).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Tally {
    pub(super) files: usize,
    pub(super) dirs: usize,
    pub(super) bytes: u64,
}

impl Tally {
    fn add(&mut self, kind: EntryKind, size: i64) {
        match kind {
            EntryKind::Directory => self.dirs += 1,
            EntryKind::Symlink => self.files += 1,
            EntryKind::File => {
                self.files += 1;
                self.bytes += u64::try_from(size).unwrap_or(0);
            }
        }
    }

    /// The tally of `rows`.
    pub(super) fn of_rows(rows: &[Row]) -> Self {
        let mut tally = Self::default();
        for row in rows {
            tally.add(row.kind, row.size);
        }
        tally
    }

    /// The tally of the walked `entries` at `indexes`, as their rows count.
    pub(super) fn of_entries(
        entries: &[FileSystemEntry],
        indexes: impl IntoIterator<Item = usize>,
    ) -> Self {
        let mut tally = Self::default();
        for entry in indexes.into_iter().filter_map(|at| entries.get(at)) {
            tally.add(
                EntryKind::from(entry.entry_type),
                content_size(entry).unwrap_or(0),
            );
        }
        tally
    }

    /// This tally and `other`'s together.
    pub(super) fn with(self, other: Self) -> Self {
        Self {
            files: self.files + other.files,
            dirs: self.dirs + other.dirs,
            bytes: self.bytes + other.bytes,
        }
    }
}

/// The rows of a page as its requested view shows them, each with its
/// directory: `shown` are their texts before the page reads details
/// ([`super::fit::Pricing`]); paths keeps names and kinds; with `detail`,
/// file line counts are read, for this page only, and each file's text is
/// built with them.
pub(super) fn page_entries(
    rows: &[Row],
    shown: Vec<String>,
    view: StructureSearchView,
    detail: Option<&PathPolicy>,
    cancel: &dyn CancellationCheck,
    index_store: Option<&dyn octocode_engine::search::trigram_index::IndexPersistence>,
) -> Result<Vec<(String, String)>, ToolError> {
    let Some(paths) = detail.filter(|_| view == StructureSearchView::Details) else {
        return Ok(rows
            .iter()
            .zip(shown)
            .map(|(row, text)| (row.dir.clone(), text))
            .collect());
    };
    let files = rows
        .iter()
        .map(|row| (row.kind != EntryKind::Directory).then_some(row.source.as_path()))
        .collect::<Vec<_>>();
    let (lines, _) = count_lines_with_index(&files, paths, cancel, None, index_store)?;
    Ok(rows
        .iter()
        .zip(shown)
        .zip(lines)
        .map(|((row, text), lines)| {
            let entry = if row.kind == EntryKind::Directory {
                text
            } else {
                entry_text(
                    row.display_name(),
                    row.kind,
                    Some(row.size),
                    lines.and_then(Lines::shown_in_details),
                    Some(octocode_runtime_base::num::i64_of_f64(row.modified.round())),
                )
            };
            (row.dir.clone(), entry)
        })
        .collect())
}

/// How many rows from the first share the time a details page of them
/// states once (`modifiedAt`, its entries leaving it out: [`without_time`]):
/// two or more, all in the first row's second; 0 when fewer than two do.
/// Any page of those rows states it; a page listing a row past them states
/// each entry's own.
pub(super) fn shared_prefix(rows: &[Row], view: StructureSearchView) -> usize {
    let mut shared = SharedTime::new(view);
    let mut prefix = 0;
    for (at, row) in rows.iter().enumerate() {
        shared.add(row);
        if shared.shares() {
            prefix = at + 1;
        } else if at > 0 {
            break;
        }
    }
    prefix
}

/// Whether the rows added so far, one at a time, share the time a details
/// page of them states once ([`shared_prefix`]).
pub(super) struct SharedTime {
    view: StructureSearchView,
    rows: usize,
    /// The first row's second, while every later row states the same one.
    first: Option<i64>,
    agree: bool,
}

impl SharedTime {
    pub(super) fn new(view: StructureSearchView) -> Self {
        Self {
            view,
            rows: 0,
            first: None,
            agree: true,
        }
    }

    pub(super) fn add(&mut self, row: &Row) {
        let second = octocode_runtime_base::num::i64_of_f64(row.modified.round()).div_euclid(1_000);
        match self.first {
            None => self.first = Some(second),
            Some(first) => self.agree &= first == second,
        }
        self.rows += 1;
    }

    /// Whether a page of the rows added so far states their time once.
    pub(super) fn shares(&self) -> bool {
        self.view == StructureSearchView::Details
            && self.rows >= 2
            && self.agree
            && self.first.is_some_and(|first| first > 0)
    }
}

/// `entry` ([`entry_text`]) without its time field when that is `time`: the
/// time is an entry's last field.
pub(super) fn without_time(entry: &str, time: &str) -> String {
    if let Some(rest) = entry.strip_suffix(&format!(", {time})")) {
        return format!("{rest})");
    }
    entry
        .strip_suffix(&format!(" ({time})"))
        .unwrap_or(entry)
        .to_owned()
}

/// Group a window's rows (cut from `sort`ed rows) as the page lists them.
/// Walk order (`traversal`) groups by directory: the listed path's own
/// entries first, then each directory once, in walk order (the sort is
/// stable). Ranked sorts, `path` included (the default: a whole-scope rank by
/// path, where `memory.rs` < `memory/tests.rs` < `tests.rs` interleaves a
/// directory with its subdirectory), keep their global rank order exactly;
/// [`listed`] then names each directory once for `path` ranks and lists
/// the other ranks flat.
///
/// Every listed directory keeps its own `name/` row in every view, beside
/// any `{dir, files}` group it heads: a group header is the parent of the
/// rows under it, which a filtered listing shows whether or not the
/// directory itself was selected, so only the row says it was.
pub(super) fn group(rows: &mut [Row], sort: &StructureSearchSort) {
    if super::files::is_traversal(sort) {
        rows.sort_by(|a, b| std::path::Path::new(&a.dir).cmp(std::path::Path::new(&b.dir)));
    }
}

/// Whether `sort` lists its page flat ([`listed`]): a name, size, line or
/// time rank, whose order is the answer and leaves no directory's entries
/// together. Walk order and the `path` rank keep directories together, so
/// they list `{dir, files}` groups.
pub(super) fn lists_flat(sort: &StructureSearchSort) -> bool {
    use crate::structure_search::files::SortKey as Key;
    !matches!(super::files::sort_key(sort), None | Some(Key::Path))
}

/// A flat listing's entry: the entry text a group states, its name spelled
/// as a row path (`prefix` being the listed path as rows name it,
/// [`super::flat_prefix`]), so the path runs unchanged as another local
/// tool's `path`.
fn flat_entry(prefix: &str, dir: &str, entry: &str) -> String {
    match super::group_dir(prefix, dir).as_str() {
        "." => entry.to_owned(),
        dir => format!("{dir}/{entry}"),
    }
}

/// The page's rows as the response lists them. Grouped (walk order and the
/// `path` sort: the order is only a way to name files): one `{dir, files}`
/// group per directory, in the order each first appears, so a directory the
/// rank returns to joins its group; `dir` is workspace-relative (the listed
/// path's own entries included, `prefix` being its spelling), so
/// `dir + "/" + name` is a path a local tool takes. `flat` ([`lists_flat`],
/// holding the listed path as rows name it): each entry alone, in rank
/// order, its name the entry's own row path, the form localSearch and
/// structureSearch rows take. [`super::fit`] prices the form the response names
/// ([`super::publish::named_rows`]).
pub(super) fn listed(rows: &[(String, String)], prefix: &str, flat: Option<&str>) -> Vec<Value> {
    use octocode_runtime_base::response::groups::{Entry, Order, groups};
    if let Some(flat) = flat {
        return rows
            .iter()
            .map(|(dir, entry)| json!(flat_entry(flat, dir, entry)))
            .collect();
    }
    groups(
        rows.iter().map(|(dir, entry)| Entry {
            dir: super::group_dir(prefix, dir),
            item: json!(entry),
        }),
        Order::Merged,
    )
}

/// One listed entry inside its directory group: the name, `/` after a
/// directory, then ` (<fields>)` naming, in this order and as they apply,
/// the size in bytes (every non-directory entry), `symlink`, the line count
/// ([`Lines::field`]) and the modification time `<YYYY-MM-DDTHH:MM:SSZ>`
/// (UTC; left out when the page states the one every entry shares,
/// [`shared_prefix`]). Each field says what it is by its place and form: the
/// bytes come first, a line count says `lines` (or `binary`, `unreadable`),
/// the time is the one ISO instant; a paths view's one sort
/// value is the field its `sort.by` names. The fields never contain ` (`, so
/// the last ` (` of an entry ending in `)` opens them, whatever the name
/// holds.
pub(super) fn entry_text(
    name: &str,
    kind: EntryKind,
    size: Option<i64>,
    line_count: Option<Lines>,
    modified_ms: Option<i64>,
) -> String {
    #[cfg(test)]
    ENTRY_TEXTS.with(|built| built.set(built.get() + 1));
    let mut fields = Vec::new();
    if let Some(size) = size {
        fields.push(size.to_string());
    }
    if kind == EntryKind::Symlink {
        fields.push("symlink".to_owned());
    }
    if let Some(lines) = line_count {
        fields.push(lines.field());
    }
    if let Some(modified) = modified_ms {
        // To the second, as every timestamp a tool states: a listing dates a
        // file, and `sort` ranks by the full time.
        fields.push(octocode_runtime_base::civil_date::iso8601_secs(
            modified.div_euclid(1_000),
        ));
    }
    octocode_tools_shared::root_read::entry_text(name, kind == EntryKind::Directory, &fields)
}

#[cfg(test)]
thread_local! {
    /// Entry texts built on this thread ([`entry_text`]).
    static ENTRY_TEXTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Entry texts built on this thread so far.
#[cfg(test)]
pub(super) fn entry_texts_built() -> usize {
    ENTRY_TEXTS.with(std::cell::Cell::get)
}
