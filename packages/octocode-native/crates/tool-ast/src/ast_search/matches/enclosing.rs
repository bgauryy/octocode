//! The declarations a page's matches sit in, from the declaration outline
//! behind `symbols`: a file lists each declaration around its shown matches
//! once (`declarations`, outermost first: a method after its class), and a
//! match names the innermost by its index there (`enclosing`), so naming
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
    /// ([`super::super::source::matched_text`]), parsed with `parser` (an
    /// extension; `None`: the path's own); `None` when no extractor reads
    /// it.
    pub(super) fn of(text: &str, path: &str, parser: Option<&str>) -> Option<Self> {
        let document = octocode_tools_shared::declarations::document(text, path, parser)?;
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

    /// `owner` after the declarations holding it, outermost first; one
    /// whose range equals the owner's holds nothing of it.
    fn chain(&self, owner: usize) -> Vec<usize> {
        let inner = &self.declarations[owner];
        let mut holders = self
            .declarations
            .iter()
            .enumerate()
            .filter(|(index, d)| {
                *index != owner
                    && d.from <= inner.from
                    && inner.to <= d.to
                    && (d.from, d.to) != (inner.from, inner.to)
            })
            .collect::<Vec<_>>();
        holders.sort_by_key(|(_, d)| (d.from, std::cmp::Reverse(d.to)));
        holders
            .into_iter()
            .map(|(index, _)| index)
            .chain([owner])
            .collect()
    }

    /// The declarations a match that starts at `start` names, outermost
    /// first, the one it sits in last; `None` when it sits in none.
    pub(super) fn chain_at(&self, start: At) -> Option<Vec<usize>> {
        self.owner(start).map(|owner| self.chain(owner))
    }

    /// The declaration row a file lists: its name, kind, name line and last
    /// line.
    fn row(&self, index: usize) -> Value {
        let d = &self.declarations[index];
        json!({"symbolName": d.name, "kind": d.kind, "line": d.line, "endLine": d.end.max(d.line)})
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
    /// file's `declarations` they index, each once; `None` when no row sits
    /// in one.
    pub(super) fn annotate(&self, rows: &mut [(At, &mut Value)]) -> Option<Value> {
        let mut listed: Vec<usize> = Vec::new();
        for (start, row) in rows.iter_mut() {
            let Some(owner) = self.owner(*start) else {
                continue;
            };
            let mut index = 0;
            for declaration in self.chain(owner) {
                index = listed
                    .iter()
                    .position(|known| *known == declaration)
                    .unwrap_or_else(|| {
                        listed.push(declaration);
                        listed.len() - 1
                    });
            }
            row["enclosing"] = json!(index);
        }
        (!listed.is_empty())
            .then(|| Value::Array(listed.into_iter().map(|index| self.row(index)).collect()))
    }
}

/// The outline of the file a page shows as `file`, read as its matches were
/// (inline source is its own bytes); `None` when it cannot be read, no
/// extractor reads its grammar, or its bytes are no longer the `scanned`
/// digest its rows were matched in.
pub(super) fn outline_of(
    scope: &super::types::Scope,
    file: &std::path::Path,
    scanned: Option<&str>,
) -> Option<Outline> {
    let bytes = scope.parse_source(file).ok().flatten()?;
    if scanned.is_some_and(|digest| digest != octocode_engine::digest::sha256(&bytes)) {
        return None;
    }
    let text = super::super::source::matched_text(file, &bytes).ok()?;
    let parser = super::scan::parser_extension(scope, file);
    Outline::of(
        &text,
        &file.to_string_lossy(),
        (!parser.is_empty()).then_some(parser.as_str()),
    )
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

/// What naming its declaration typically adds to a match row: its
/// `enclosing` index. A scan window's page starts charge it to every row
/// ([`super::stream::PageFill`]), as they charge each file on a page
/// [`NAMED_FILE_CHARS`]: the scan prices rows before any outline is read,
/// so a window holds about what its published pages show. A published page
/// prices its names exactly ([`super::stream::cut_content`]): when they
/// cost more it ends sooner and the window's next page shows the rest; when
/// less, it ends at the window's end.
pub(super) const NAMED_ROW_CHARS: usize = ",\"enclosing\":0".len();

/// What a file's page typically lists of its declarations: one `function`
/// with four-digit lines and an 18-character name, as the response lists
/// it ([`NAMED_ROW_CHARS`]).
pub(super) static NAMED_FILE_CHARS: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
    listed_chars(
        &json!({"symbolName": "n".repeat(18), "kind": "function", "line": 1000, "endLine": 1000}),
    )
});

/// What a file's `declarations` list adds to each page its matches are on,
/// besides its entries.
pub(super) const DECLARATIONS_FIELD_CHARS: usize = ",\"declarations\":[]".len();

#[cfg(test)]
mod tests;
