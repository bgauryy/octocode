//! The declarations a page's matches sit in, from the declaration outline
//! behind `symbols`: a file lists each declaration a shown match sits in
//! once (`declarations`; a member names its parent), and a match names it
//! by its index there (`enclosing`), so naming
//! the function of a hit or reading it (`line` to `endLine`) needs no
//! second call. A match that starts in a declaration's header, up to the
//! end of its name (the declaration itself, `export function f`), names
//! the declaration around that one. A file no outline reads (no extractor
//! for its grammar, unreadable, over the parse cap) lists none.
use octocode_engine::graph::GraphPosition;
use serde_json::{Value, json};

/// A source position: 1-based line, then the 0-based UTF-16 column within
/// it (the unit of a match's start).
pub(super) type At = (u32, u32);

/// One declaration of a file's outline.
struct Declared {
    name: String,
    kind: String,
    /// The name line.
    line: u32,
    /// The last line.
    end: u32,
    /// Where it starts and ends (exclusive), and where its name ends.
    from: At,
    to: At,
    name_end: At,
}

/// A shown file's declarations.
pub(super) struct Outline {
    declarations: Vec<Declared>,
}

/// `position` as an [`At`].
fn at(position: &GraphPosition) -> At {
    (position.line.saturating_add(1), position.character)
}

impl Outline {
    /// The outline of `text`, the source as its matches were read
    /// ([`super::super::source::parse_text`]), parsed with `parser` (an
    /// extension; `None`: the path's own); `None` when no extractor reads
    /// it.
    pub(super) fn of(text: &str, path: &str, parser: Option<&str>) -> Option<Self> {
        let document = octocode_tools_shared::declarations::document(
            &octocode_engine::text::analysis::AdmittedSource::from_text(text),
            path,
            parser,
        )?;
        let declarations = document
            .declarations
            .iter()
            .filter(|item| !item.name.is_empty())
            .map(|item| {
                let from = at(&item.range.start);
                Declared {
                    name: item.name.clone(),
                    kind: item.kind.clone(),
                    line: item.selection_range.start.line.saturating_add(1),
                    end: item.range.end.line.saturating_add(1).max(from.0),
                    from,
                    to: at(&item.range.end).max(from),
                    name_end: at(&item.selection_range.end),
                }
            })
            .collect();
        Some(Self { declarations })
    }

    /// The innermost declaration holding a match that starts at `start`,
    /// other than one whose header it starts in up to the end of its name.
    fn owner(&self, start: At) -> Option<usize> {
        self.declarations
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                d.from <= start && start < d.to && !(start.0 == d.line && start < d.name_end)
            })
            .min_by_key(|(_, d)| (std::cmp::Reverse(d.from), d.to))
            .map(|(index, _)| index)
    }

    /// The innermost declaration holding declaration `inner` (one whose
    /// range equals it holds nothing of it).
    fn parent(&self, inner: usize) -> Option<usize> {
        let inner = &self.declarations[inner];
        self.declarations
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                d.from <= inner.from && inner.to <= d.to && (d.from, d.to) != (inner.from, inner.to)
            })
            .min_by_key(|(_, d)| (std::cmp::Reverse(d.from), d.to))
            .map(|(index, _)| index)
    }

    /// The declaration a match that starts at `start` sits in; `None` when
    /// it sits in none.
    pub(super) fn owner_at(&self, start: At) -> Option<usize> {
        self.owner(start)
    }

    /// The declaration row a file lists: its name, kind, name line and last
    /// line, and, for a member, the declaration it is a member of
    /// (`parent`, `parentLine`), as `symbols` names a member listed outside
    /// its parent: the parent is listed only when a row sits in it.
    fn row(&self, index: usize) -> Value {
        let d = &self.declarations[index];
        let mut row = json!({"symbolName": d.name, "kind": d.kind, "line": d.line, "endLine": d.end.max(d.line)});
        if let Some(parent) = self.parent(index).map(|parent| &self.declarations[parent]) {
            row["parent"] = json!(parent.name);
            row["parentLine"] = json!(parent.line);
        }
        row
    }

    /// The characters declaration `index` takes in its file's
    /// `declarations`, with its comma: the line-first outline string the
    /// response stage lists it by
    /// ([`octocode_runtime_base::response::symbol_outline::outline_lines`]).
    pub(super) fn listed_chars(&self, index: usize) -> usize {
        listed_chars(&self.row(index))
    }

    /// Name the declaration each of `rows` (a file's shown match rows, by
    /// the start each was found at) sits in: each row's `enclosing`, and the
    /// file's `declarations` it indexes, each once, in the order the page's
    /// rows first point at them: only those, never the ones around them
    /// (a member names its parent instead, [`Self::row`]); `None` when no
    /// row sits in one.
    pub(super) fn annotate(&self, rows: &mut [(At, &mut Value)]) -> Option<Value> {
        let mut listed: Vec<usize> = Vec::new();
        for (start, row) in rows.iter_mut() {
            let Some(owner) = self.owner(*start) else {
                continue;
            };
            let index = listed
                .iter()
                .position(|known| *known == owner)
                .unwrap_or_else(|| {
                    listed.push(owner);
                    listed.len() - 1
                });
            row["enclosing"] = json!(index);
        }
        (!listed.is_empty())
            .then(|| Value::Array(listed.into_iter().map(|index| self.row(index)).collect()))
    }
}

/// What a page reads of a file it shows, besides its rows: its outline, and
/// the lines long enough to be read in byte windows
/// ([`octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE`]),
/// where a row states its column whether or not another starts there.
#[derive(Default)]
pub(super) struct FileView {
    pub(super) outline: Option<Outline>,
    pub(super) long_lines: std::collections::BTreeSet<u32>,
}

/// The view of the file a page shows as `file`, read as its matches were
/// (inline source is its own bytes); empty when it cannot be read or its
/// bytes are no longer the `scanned` digest its rows were matched in. Its
/// outline is `None` when no extractor reads its grammar.
pub(super) fn view_of(
    scope: &super::types::Scope,
    file: &std::path::Path,
    scanned: Option<&str>,
) -> FileView {
    let Some(bytes) = scope.parse_source(file).ok().flatten() else {
        return FileView::default();
    };
    if scanned.is_some_and(|digest| digest != octocode_engine::digest::sha256(&bytes)) {
        return FileView::default();
    }
    let Ok(text) = super::super::source::parse_text(file, &bytes) else {
        return FileView::default();
    };
    let parser = super::scan::parser_extension(scope, file);
    FileView {
        outline: Outline::of(
            &text,
            &file.to_string_lossy(),
            (!parser.is_empty()).then_some(parser.as_str()),
        ),
        long_lines: long_lines(&text),
    }
}

/// The 1-based lines of `text` long enough to be read in byte windows
/// ([`octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE`]).
fn long_lines(text: &str) -> std::collections::BTreeSet<u32> {
    text.split('\n')
        .enumerate()
        .filter(|(_, line)| {
            line.len() > octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE
        })
        .map(|(index, _)| octocode_engine::num::saturating_u32(index + 1))
        .collect()
}

/// What naming each match of a scanned `file` adds to the page that shows
/// it, as [`super::stream::cut_content`] prices it from the page's built
/// view: the declaration it sits in from the file's outline (the text and
/// parser its matches were read with, as [`view_of`] reads them), what
/// listing that declaration adds, and what its kept start column adds
/// ([`super::groups::column_chars_at`]; a row stating its end column, as
/// `capture_text` rows do, prices its range with it). So a scan window's
/// page starts are where its published pages end.
pub(super) fn match_names(
    file: &octocode_syntax::structural::NamedFile<'_>,
    capture_text: bool,
) -> Vec<octocode_syntax::structural::MatchName> {
    let outline = Outline::of(
        file.text,
        file.path,
        (!file.extension.is_empty()).then_some(file.extension),
    );
    let long = long_lines(file.text);
    let lines = file.starts.iter().map(|start| start.0).collect::<Vec<_>>();
    file.starts
        .iter()
        .enumerate()
        .map(|(index, start)| {
            let owner = outline.as_ref().and_then(|outline| {
                let owner = outline.owner(*start)?;
                Some((owner, outline.listed_chars(owner)))
            });
            octocode_syntax::structural::MatchName {
                owner: owner.map(|(owner, _)| octocode_engine::num::saturating_u32(owner)),
                listed: owner.map_or(0, |(_, listed)| {
                    octocode_engine::num::saturating_u32(listed)
                }),
                column: if capture_text {
                    0
                } else {
                    octocode_engine::num::saturating_u32(super::groups::column_chars_at(
                        &lines, index, start.1, &long,
                    ))
                },
            }
        })
        .collect()
}

/// The characters declaration `row` takes in a file's `declarations`, with
/// its comma, as the response lists it: one line-first outline string.
fn listed_chars(row: &Value) -> usize {
    octocode_runtime_base::response::symbol_outline::outline_lines(std::slice::from_ref(row))
        .first()
        .map_or_else(
            || octocode_engine::json_size::utf16_units(row).unwrap_or(0),
            |line| octocode_engine::json_size::utf16_units(&json!(line)).unwrap_or(0),
        )
        .saturating_add(1)
}

/// What naming its declaration adds to a match row: its `enclosing`
/// index, as the row's hit string states it (` (in 0)`), at one digit. A
/// scan window's pages ([`super::stream::PageFill`]) and a published page
/// ([`super::stream::cut_content`]) charge it, with each further digit and
/// the declaration the page lists the first time, alike
/// ([`match_names`]).
pub(super) const NAMED_ROW_CHARS: usize = " (in 0)".len();

/// What a row's `enclosing` index costs beyond its tag ([`NAMED_ROW_CHARS`])
/// when the row stays an object (`,"enclosing":0`): charged to such a row
/// with its own size, so every enclosing index is priced as published.
pub(super) const OBJECT_TAG_EXTRA_CHARS: usize = ",\"enclosing\":0".len() - NAMED_ROW_CHARS;

/// What a file's `declarations` list adds to each page its matches are on,
/// besides its entries.
pub(super) const DECLARATIONS_FIELD_CHARS: usize = ",\"declarations\":[]".len();

#[cfg(test)]
mod tests;
