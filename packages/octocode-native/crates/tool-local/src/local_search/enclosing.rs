//! Enclosing declarations of search hits, from the same declaration outline
//! behind structureSearch `symbols`.
//!
//! A hit row names the innermost declaration around its line as
//! `declarations: [{symbolName, kind, line, endLine}]` on the file and an
//! `enclosing` index on the hit (`line` is the name line; its attribute and
//! doc lines before it are a structureSearch `symbols` read away); the
//! declarations holding that one (a method's class, an impl's module) are
//! listed before it, outermost first, so every declaration holding a hit
//! is named,
//! so a caller can cite or address the function a hit sits in without
//! reading it: `symbolName` + `line` anchor lspSearch, `line`–`endLine` is a
//! localFetch range. Containment is by (line, byte), so on a one-line
//! (minified) file each hit names the declaration its byte sits in. A hit
//! on a declaration's name line up to the end of its name names the
//! declaration around that one. Every hit row inside a declaration names
//! it, so no row reads as having none. A declaration search (`fn foo`)
//! names the owners of declaring hits only.
//!
//! A hit whose matched bytes cover a declaration's name, or part of it,
//! declares it, wherever the match starts (`struct Histogram {` and
//! `Histogram` alike), and so does a match inside its head that ends before
//! the name (`export`, `pub fn`): the file lists that declaration too and
//! the hit names
//! it by a `declaration` index, so its `line`–`endLine` is the range that
//! reads it. The outline is the one source of that fact: a hit the outline
//! cannot place (a local binding, a language without an extractor, a file
//! over [`ENCLOSING_MAX_BYTES`]) carries no `declaration`.
//!
//! A Markdown file's outline is its sections
//! ([`octocode_tools_shared::source_view::sections`], the ranges a
//! `block:true` read returns): a hit names the innermost section holding
//! it alone, a hit on a heading line the section that heading opens, so
//! one entry per hit states the range that reads its section.

use super::types::*;
use octocode_runtime_base::security::ContentSecurity;

mod match_keys;
pub(super) use match_keys::KeyPaths;
mod saved;
pub use saved::SavedOutlines;

/// A source position: 1-based line, then the UTF-8 byte within it (the
/// unit of a hit's `byte_offset`).
type At = (u32, u32);

/// One declaration of a file's outline, 1-based lines.
#[derive(Clone)]
struct Declaration {
    kind: compact_str::CompactString,
    name: compact_str::CompactString,
    /// The name line.
    line: u32,
    /// The last line.
    end: u32,
    /// Where the declaration starts and ends (exclusive), and where its
    /// name starts and ends: what [`Outline::owner`] and
    /// [`Outline::declared`] compare a hit with.
    from: At,
    to: At,
    name_from: At,
    name_end: At,
}

const _: () = assert!(std::mem::size_of::<Declaration>() <= 88);

#[derive(Clone)]
pub(super) struct Outline {
    declarations: Box<[Declaration]>,
    /// Indices into `declarations` sorted by `(from, Reverse(to))`, supporting
    /// `O(log D)` interval queries in [`Self::owner`].
    by_from: Box<[u32]>,
    /// Running prefix maximum of `declarations[by_from[i]].to` so backward
    /// scans stop as soon as no earlier declaration can still reach `hit`.
    prefix_max_to: Box<[At]>,
    /// Immediate enclosing declaration index for each declaration (precomputed
    /// once in `O(D log D)` so [`Self::chain_indexes`] is `O(depth)`).
    parent: Box<[Option<u32>]>,
    /// Indices into `declarations` sorted by `(line, name_from)` for `O(log D)`
    /// line-based lookups in [`Self::named`], [`Self::declared`], and section
    /// heading checks.
    by_line: Box<[u32]>,
    /// True when any declaration's `name_end.0 > name_from.0` (multiline name).
    has_multiline_name: bool,
    /// The declarations are a Markdown file's sections ([`Self::sections`]):
    /// a hit names one of them, never the sections around it.
    sections: bool,
    /// The parse behind it read the whole text (no deadline or cancel cut
    /// it short): only such an outline is saved ([`SavedOutlines`]).
    whole: bool,
    /// The lines that open several declarations, in order.
    crowded: Box<[u32]>,
    /// Whether each declaration's name line, opening it alone, tells its name
    /// ([`octocode_engine::search::tells_name`]), by index: the line a hit
    /// opening it there shows, so its entry lists span and kind alone
    /// ([`listed_chars_spelled`]).
    spelled: Box<[bool]>,
}

/// Outlines by the digest of the text they outline and its path, so a text
/// a page, a later page or a repeat already outlined is not parsed again.
/// A process that has none reads a [`SavedOutlines`] entry first.
static OUTLINES: octocode_tools_shared::page_memo::PageMemo<std::sync::Arc<Outline>> =
    octocode_tools_shared::page_memo::PageMemo::reusable();

impl Outline {
    /// The outline of `source` holding `declarations`, with the facts read
    /// from its text once ([`Self::spelled`]).
    fn new(source: &str, declarations: Box<[Declaration]>, sections: bool, whole: bool) -> Self {
        let starts = saved::line_starts(source);
        let mut lines = declarations.iter().map(|d| d.line).collect::<Vec<_>>();
        lines.sort_unstable();
        let mut crowded = lines
            .windows(2)
            .filter(|pair| pair[0] == pair[1])
            .map(|pair| pair[0])
            .collect::<Vec<_>>();
        crowded.dedup();
        let spelled = declarations
            .iter()
            .map(|declaration| {
                // No line is read twice: a bundle opens them all on one.
                if crowded.binary_search(&declaration.line).is_ok() {
                    return false;
                }
                #[cfg(test)]
                NAME_LINES_READ.with(|count| count.set(count.get() + 1));
                let line = (declaration.line as usize).checked_sub(1);
                line.and_then(|line| {
                    let start = *starts.get(line)?;
                    let end = starts.get(line + 1).map_or(source.len(), |next| next - 1);
                    source.get(start..end)
                })
                .is_some_and(|text| octocode_engine::search::tells_name(text, &declaration.name))
            })
            .collect();
        let count = declarations.len();
        let mut by_from: Vec<u32> = (0..count)
            .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
            .collect();
        by_from.sort_unstable_by(|&a, &b| {
            let da = &declarations[a as usize];
            let db = &declarations[b as usize];
            da.from
                .cmp(&db.from)
                .then_with(|| db.to.cmp(&da.to))
                .then_with(|| a.cmp(&b))
        });
        let mut prefix_max_to: Vec<At> = Vec::with_capacity(count);
        let mut running_max: At = (0, 0);
        for &idx in &by_from {
            let to = declarations[idx as usize].to;
            if to > running_max {
                running_max = to;
            }
            prefix_max_to.push(running_max);
        }
        // Compute immediate enclosing holder for each declaration using a
        // monotonic stack over `by_from` (outermost-first order).
        let mut parent: Vec<Option<u32>> = vec![None; count];
        if !sections {
            let mut stack: Vec<u32> = Vec::new();
            for &idx in &by_from {
                let cur = &declarations[idx as usize];
                while let Some(&top) = stack.last() {
                    let holder = &declarations[top as usize];
                    if holder.to < cur.to {
                        stack.pop();
                    } else {
                        break;
                    }
                }
                // Walk up any identical-span peers on the stack to find the
                // nearest strictly larger holder.
                let holder = stack.iter().rev().copied().find(|&top| {
                    let h = &declarations[top as usize];
                    h.from <= cur.from && cur.to <= h.to && (h.from, h.to) != (cur.from, cur.to)
                });
                parent[idx as usize] = holder;
                stack.push(idx);
            }
        }
        let mut by_line: Vec<u32> = (0..count)
            .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
            .collect();
        by_line.sort_unstable_by(|&a, &b| {
            let da = &declarations[a as usize];
            let db = &declarations[b as usize];
            da.line
                .cmp(&db.line)
                .then_with(|| da.name_from.cmp(&db.name_from))
                .then_with(|| a.cmp(&b))
        });
        let has_multiline_name = declarations
            .iter()
            .any(|d| d.name_end.0 > d.name_from.0 || d.line != d.name_from.0);
        Self {
            declarations,
            by_from: by_from.into_boxed_slice(),
            prefix_max_to: prefix_max_to.into_boxed_slice(),
            parent: parent.into_boxed_slice(),
            by_line: by_line.into_boxed_slice(),
            has_multiline_name,
            sections,
            whole,
            crowded: crowded.into_boxed_slice(),
            spelled,
        }
    }

    /// Whether declaration `index`'s name line tells its name: a hit opening
    /// it on that line lists it by span and kind alone.
    pub(super) fn spelled(&self, index: usize) -> bool {
        self.spelled.get(index).copied().unwrap_or(false)
    }

    /// Whether `line` opens several declarations (`const a = 1, b = 2`,
    /// `[state, setState]`, a one-line body with members): a kind beside the
    /// line does not say which one a hit there declares.
    pub(super) fn opens_several(&self, line: u32) -> bool {
        self.crowded.binary_search(&line).is_ok()
    }

    /// The heap this outline holds.
    pub(super) fn weight(&self) -> usize {
        let str_heap = |s: &compact_str::CompactString| {
            if s.is_heap_allocated() {
                s.capacity()
            } else {
                0
            }
        };
        std::mem::size_of::<Self>()
            + self.declarations.len() * std::mem::size_of::<Declaration>()
            + std::mem::size_of_val(&*self.by_from)
            + std::mem::size_of_val(&*self.prefix_max_to)
            + std::mem::size_of_val(&*self.parent)
            + std::mem::size_of_val(&*self.by_line)
            + self.spelled.len()
            + std::mem::size_of_val(&*self.crowded)
            + self
                .declarations
                .iter()
                .map(|item| str_heap(&item.kind) + str_heap(&item.name))
                .sum::<usize>()
    }

    /// The outline of `source`; `None` when no extractor supports the file
    /// and it is no Markdown file ([`Self::sections`]).
    /// It reads the typed declarations document of one fresh parse
    /// ([`octocode_tools_shared::declarations::file_document`]), owned by this
    /// request and never a JSON round trip.
    pub(super) fn of(source: &str, canonical_path: &str) -> Option<Self> {
        #[cfg(test)]
        FRESH_OUTLINES.with(|count| count.set(count.get() + 1));
        let Some(document) =
            octocode_tools_shared::declarations::file_document(source, canonical_path)
        else {
            return Self::sections(source, canonical_path);
        };
        // Graph positions count UTF-16 columns on `\n` lines; hits count
        // bytes on the same lines.
        let index = octocode_engine::text::LineIndex::tree_sitter(source);
        let at = |position: &octocode_engine::graph::GraphPosition| -> At {
            let byte = index.position_to_byte(source, position.line, position.character);
            let line_start = index
                .line_start(position.line as usize)
                .map_or(0, octocode_engine::num::saturating_u32);
            (
                position.line.saturating_add(1),
                byte.saturating_sub(line_start),
            )
        };
        let declarations = document
            .declarations
            .iter()
            .filter(|item| !item.name.is_empty())
            .map(|item| {
                let start = item.range.start.line.saturating_add(1);
                let from = at(&item.range.start);
                Declaration {
                    kind: item.kind.as_str().into(),
                    name: item.name.as_str().into(),
                    line: item.selection_range.start.line.saturating_add(1),
                    end: item.range.end.line.saturating_add(1).max(start),
                    from,
                    to: at(&item.range.end).max(from),
                    name_from: at(&item.selection_range.start),
                    name_end: at(&item.selection_range.end),
                }
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let deadline = document
            .diagnostics
            .iter()
            .any(|note| note.code == octocode_engine::graph::GraphFactCode::ParseDeadline);
        let stopped = octocode_engine::deep_stack::current_stop()
            .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Relaxed));
        Some(Self::new(
            source,
            declarations,
            false,
            !deadline && !stopped,
        ))
    }

    /// The outline of a Markdown file: its sections, the ones a block read
    /// widens to ([`octocode_tools_shared::source_view::sections`]). A
    /// section's name is its whole heading line, so any hit on that line
    /// declares it.
    fn sections(source: &str, canonical_path: &str) -> Option<Self> {
        use octocode_engine::num::saturating_u32;
        let declarations =
            octocode_tools_shared::source_view::sections::sections(source, canonical_path)?
                .into_iter()
                .filter(|section| !section.name.is_empty())
                .map(|section| {
                    let (line, end) = (saturating_u32(section.line), saturating_u32(section.end));
                    Declaration {
                        kind: octocode_tools_shared::declarations::SECTION_KIND.into(),
                        name: section.name.into(),
                        line,
                        end,
                        from: (line, 0),
                        to: (end.saturating_add(1), 0),
                        name_from: (line, 0),
                        name_end: (line.saturating_add(1), 0),
                    }
                })
                .collect::<Vec<_>>()
                .into_boxed_slice();
        Some(Self::new(source, declarations, true, true))
    }

    /// The innermost declaration whose range holds the hit at `byte` of
    /// `line`, other than one whose header the hit sits in up to its name
    /// (its index in the outline). A hit at a declaration's end is past it;
    /// an empty range holds the hits of its own line. A hit on a Markdown
    /// heading has none: the section it declares is its one entry.
    pub(super) fn owner(&self, line: u32, byte: u32) -> Option<usize> {
        let hit = (line, byte);
        if self.sections
            && self
                .by_line
                .binary_search_by_key(&line, |&idx| self.declarations[idx as usize].line)
                .is_ok()
        {
            return None;
        }
        let upper = self
            .by_from
            .partition_point(|&idx| self.declarations[idx as usize].from <= hit);
        let mut best: Option<(std::cmp::Reverse<At>, At, usize)> = None;
        let mut i = upper;
        while i > 0 {
            i -= 1;
            if self.prefix_max_to[i] < (line, 0) {
                break;
            }
            let idx = self.by_from[i] as usize;
            let d = &self.declarations[idx];
            let holds = d.from <= hit && (hit < d.to || (d.from == d.to && line == d.to.0));
            if holds && !(line == d.line && hit < d.name_end) {
                let key = (std::cmp::Reverse(d.from), d.to, idx);
                if best.is_none_or(|best_key| key < best_key) {
                    best = Some(key);
                }
            }
        }
        best.map(|(_, _, idx)| idx)
    }

    /// Declaration `owner` after the declarations holding it, outermost
    /// first: a method after its class. A declaration whose range equals
    /// the owner's is not a holder of it. A Markdown section is listed
    /// alone: its range reads it, and the sections around it are a read of
    /// the file's outline away.
    pub(super) fn chain(&self, owner: usize) -> Vec<super::types::Enclosing> {
        self.chain_indexes(owner)
            .into_iter()
            .filter_map(|index| self.label(index))
            .collect()
    }

    /// [`Self::chain`] by outline index: what a page cut charges a row's
    /// names by ([`super::layout::FilePrice`]).
    pub(super) fn chain_indexes(&self, owner: usize) -> Vec<usize> {
        if owner >= self.declarations.len() {
            return Vec::new();
        }
        if self.sections {
            return vec![owner];
        }
        let mut chain = vec![owner];
        let mut cur = owner;
        while let Some(holder) = self.parent.get(cur).copied().flatten() {
            let holder_idx = holder as usize;
            if chain.len() > self.declarations.len() {
                break;
            }
            chain.push(holder_idx);
            cur = holder_idx;
        }
        chain.reverse();
        chain
    }

    /// Declaration `owner`: its name, kind, name line and last line, so a
    /// read of it needs no outline first.
    pub(super) fn label(&self, owner: usize) -> Option<super::types::Enclosing> {
        let declaration = self.declarations.get(owner)?;
        Some(super::types::Enclosing {
            symbol_name: declaration.name.as_str().to_owned(),
            kind: declaration.kind.as_str().to_owned(),
            line: declaration.line,
            end_line: declaration.end.max(declaration.line),
        })
    }

    /// The innermost declaration holding the hit at `byte` of `line`
    /// ([`Self::owner`]).
    #[cfg(test)]
    pub(super) fn enclosing(&self, line: u32, byte: u32) -> Option<super::types::Enclosing> {
        self.label(self.owner(line, byte)?)
    }

    /// Whether `line` is the name line of a declaration named `name`.
    pub(super) fn declares(&self, name: &str, line: u32) -> bool {
        self.named(name, line).is_some()
    }

    /// The declaration named `name` on name line `line` (its index in the
    /// outline).
    fn named(&self, name: &str, line: u32) -> Option<usize> {
        let start = self
            .by_line
            .partition_point(|&idx| self.declarations[idx as usize].line < line);
        let mut best: Option<usize> = None;
        for &idx in &self.by_line[start..] {
            let d = &self.declarations[idx as usize];
            if d.line != line {
                break;
            }
            if d.name == name {
                let idx = idx as usize;
                if best.is_none_or(|b| idx < b) {
                    best = Some(idx);
                }
            }
        }
        best
    }

    /// The declaration the hit declares (its index in the outline): the
    /// one whose name the matched bytes, `len` from `byte` of `line`, cover
    /// or reach into, the first such name on the line; else, for a match
    /// inside a head that ends before its name (a modifier or keyword alone),
    /// the innermost declaration whose head holds it. A hit of no known
    /// length is the byte it starts at.
    pub(super) fn declared(&self, line: u32, byte: u32, len: u32) -> Option<usize> {
        let (from, to) = ((line, byte), (line, byte.saturating_add(len.max(1))));
        if !self.has_multiline_name {
            let start = self
                .by_line
                .partition_point(|&idx| self.declarations[idx as usize].line < line);
            let mut name_hit: Option<(usize, At)> = None;
            let mut head_hit: Option<(usize, At)> = None;
            for &idx in &self.by_line[start..] {
                let d = &self.declarations[idx as usize];
                if d.line != line {
                    break;
                }
                if d.name_from < to && from < d.name_end {
                    if name_hit.is_none_or(|(_, best)| d.name_from < best) {
                        name_hit = Some((idx as usize, d.name_from));
                    }
                } else if name_hit.is_none()
                    && d.name_from.0 == line
                    && d.from <= from
                    && to <= d.name_from
                    && head_hit.is_none_or(|(_, best)| d.from >= best)
                {
                    head_hit = Some((idx as usize, d.from));
                }
            }
            return name_hit.or(head_hit).map(|(idx, _)| idx);
        }
        self.declarations
            .iter()
            .enumerate()
            .filter(|(_, d)| d.name_from < to && from < d.name_end)
            .min_by_key(|(_, d)| d.name_from)
            .or_else(|| {
                // A match inside a head before its name (`pub fn`,
                // `export function`): the innermost head holding it.
                self.declarations
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| d.name_from.0 == line && d.from <= from && to <= d.name_from)
                    .max_by_key(|(_, d)| d.from)
            })
            .map(|(index, _)| index)
    }
}

/// The symbol a declaration search of `query` names (`fn foo`: `foo`),
/// of which only the rows declaring it name their owners
/// ([`row_owners`]); `None` for any other search, and for one whose pattern
/// does not read as written (case-insensitive, PCRE2 or inverted).
pub(super) fn declaring_symbol(query: &octocode_contract_types::LocalSearchQuery) -> Option<&str> {
    use super::local_search_query;
    let pattern = local_search_query::pattern(query);
    (local_search_query::case_mode(query) != octocode_contract_types::CaseMode::Insensitive
        && local_search_query::regex_mode(query) != octocode_contract_types::RegexEngine::Pcre2
        && local_search_query::invert_match(query) != Some(true)
        && declaration_search(pattern))
    .then(|| searched_symbol(pattern))
    .flatten()
}

/// Whether the search names a declaration (`fn foo`, `pub fn foo`,
/// `class Foo`) rather than a bare identifier.
pub(super) fn declaration_search(search_text: &str) -> bool {
    searched_symbol(search_text).is_some() && search_text.trim().contains(char::is_whitespace)
}

/// The identifier a search names: a bare identifier, or the name a
/// declaration head declares ([`octocode_engine::search::declared_name`]:
/// `fn foo`, `pub(crate) fn foo`, `export default class Foo`), read by the
/// walk that marks a hit line `declaration`; a head written up to its
/// signature's opening (`pub fn foo(`) names `foo`.
pub(super) fn searched_symbol(search_text: &str) -> Option<&str> {
    let text = search_text.trim();
    let name = if text.contains(char::is_whitespace) {
        octocode_engine::search::declared_name(text)?
    } else {
        text
    };
    let mut chars = name.chars();
    let first = chars.next()?;
    ((first.is_alphabetic() || first == '_' || first == '$')
        && chars.all(octocode_engine::text::is_ident_char))
    .then_some(name)
}

/// Chars a hit string's `in` tag (its `enclosing`) adds besides its index,
/// with the `, ` before it ([`octocode_runtime_base::response::symbol_outline::hit_text`]).
pub(super) const ENCLOSING_FIELD_CHARS: usize = ", in ".len();

/// Chars a hit string's `declares` tag (its `declaration`) adds besides its
/// index, with the `, ` before it.
pub(super) const DECLARATION_FIELD_CHARS: usize = ", declares ".len();

/// Chars a hit string's tag group adds beyond its tags, each priced with a
/// `, ` before it: ` (` and `)`, less the first tag's `, `.
pub(super) const TAG_GROUP_CHARS: usize = " ()".len() - ", ".len();

/// Serialized chars a file entry's `declarations` list adds besides its
/// entries, each of which [`listed_chars`] prices with a comma: one comma
/// fewer than its entries hold.
pub(super) const DECLARATIONS_FIELD_CHARS: usize = ",\"declarations\":[]".len() - 1;

/// Count the UTF-16 code units a JSON-encoded string fragment occupies
/// (without surrounding quotes), zero-allocation.
fn json_escaped_utf16_units(s: &str) -> usize {
    let mut units = 0usize;
    for ch in s.chars() {
        units += match ch {
            '"' | '\\' | '\x08' | '\x0c' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6, // `\u00XX`
            c => c.len_utf16(),
        };
    }
    units
}

fn decimal_digits(mut n: u32) -> usize {
    let mut d = 1usize;
    while n >= 10 {
        n /= 10;
        d += 1;
    }
    d
}

/// Serialized chars one declaration takes in its file's `declarations`,
/// with its comma: the line-first outline string the response stage lists
/// it by (`response::hoist`, formed by
/// [`octocode_runtime_base::response::symbol_outline::outline_lines`], the
/// function this prices through), which is the form every reply carries.
/// A declaration that would not form a string is priced as the object it
/// would stay.
pub(super) fn listed_chars(declaration: &super::types::Enclosing) -> usize {
    // Fast zero-allocation path for standard declarations (`end_line >= line`
    // and symbol names that cannot look like a trailing `(tag)` group).
    if declaration.end_line >= declaration.line && !declaration.symbol_name.ends_with(')') {
        let mut units = 2usize; // opening + closing JSON quotes
        units += decimal_digits(declaration.line);
        if declaration.end_line > declaration.line {
            units += 1 + decimal_digits(declaration.end_line);
        }
        units += 1; // ':'
        units += json_escaped_utf16_units(&declaration.kind);
        if !declaration.symbol_name.is_empty() {
            units += 1 + json_escaped_utf16_units(&declaration.symbol_name);
        }
        return units.saturating_add(1);
    }
    use octocode_engine::json_size::utf16_units_or;
    let object = || utf16_units_or(declaration, usize::MAX);
    let Ok(row) = serde_json::to_value(declaration) else {
        return object();
    };
    let lines =
        octocode_runtime_base::response::symbol_outline::outline_lines(std::slice::from_ref(&row));
    match lines.as_slice() {
        [line] => utf16_units_or(line, usize::MAX),
        _ => object(),
    }
    .saturating_add(1)
}

/// Serialized chars a declaration takes in its file's `declarations` when a
/// hit opens it on its own line and that line tells its name:
/// the response stage lists it by span and kind alone (`"11-23:function"`,
/// [`octocode_runtime_base::response::hoist`]), so its name is the hit's.
/// [`listed_chars`] otherwise, as for a declaration that would not form a
/// string.
pub(super) fn listed_chars_spelled(declaration: &super::types::Enclosing) -> usize {
    let end = declaration.end_line.max(declaration.line);
    let mut units = 2usize; // JSON quotes
    units += decimal_digits(declaration.line);
    if end > declaration.line {
        units += 1 + decimal_digits(end);
    }
    units += 1; // ':'
    units += json_escaped_utf16_units(&declaration.kind);
    let named = listed_chars(declaration);
    units.saturating_add(1).min(named)
}

/// What a page cut reserves per hit row of a file it has not outlined (a
/// later page's, or one it could not read; see
/// [`super::layout::NamePricing`]) for its `enclosing` name: its tag (a
/// one-digit index, opening the row's tag group) and one listed declaration
/// ([`listed_chars`]) of a typical size, a
/// `function` with four-digit lines and a name of
/// [`TYPICAL_NAME_CHARS`]. A longer name still goes on its row; the page
/// runs that much over budget.
pub(super) static ENCLOSING_RESERVE_CHARS: std::sync::LazyLock<usize> =
    std::sync::LazyLock::new(|| {
        ENCLOSING_FIELD_CHARS
            + TAG_GROUP_CHARS
            + 1
            + listed_chars(&super::types::Enclosing {
                symbol_name: "n".repeat(TYPICAL_NAME_CHARS),
                kind: "function".to_owned(),
                // A span over several lines, as most functions state it
                // (`1000-1040:function …`).
                line: 1000,
                end_line: 1040,
            })
    });

/// The symbol name length [`ENCLOSING_RESERVE_CHARS`] reserves for.
const TYPICAL_NAME_CHARS: usize = 18;

/// The current outline of a shown file, or `None` when it is too large,
/// unreadable, unsupported, or no longer the bytes a stored scan matched.
pub(super) fn shown_outline(
    source: &std::path::Path,
    expected: super::sources::Expected,
    security: &ContentSecurity,
    saved: Option<&SavedOutlines>,
) -> Option<super::enclosing::Outline> {
    let (bytes, digest) = shown_bytes_with_digest(source, expected)?;
    outline_of(&bytes, digest, source, security, saved)
}

/// The current bytes of a shown file within the parse cap (and their SHA-256
/// when already computed for a stored-scan verification), or `None` when it is
/// larger, unreadable, no longer a regular file, or no longer the bytes a
/// stored scan matched.
fn shown_bytes_with_digest(
    source: &std::path::Path,
    expected: super::sources::Expected,
) -> Option<(Vec<u8>, Option<[u8; 32]>)> {
    let limit = octocode_runtime_base::security::SourceLimits::REAL.whole_source;
    let bytes = super::sources::read_entry(source, limit)?;
    let digest = if let super::sources::Expected::Stored(stored) = expected {
        let computed = octocode_engine::digest::sha256_digest(&bytes);
        if stored != Some(computed) {
            return None;
        }
        Some(computed)
    } else {
        None
    };
    Some((bytes, digest))
}

/// The current bytes of a shown file within the parse cap, or `None` when
/// it is larger, unreadable, no longer a regular file (a FIFO or link
/// swapped in since the walk), or no longer the bytes a stored scan matched.
pub(super) fn shown_bytes(
    source: &std::path::Path,
    expected: super::sources::Expected,
) -> Option<Vec<u8>> {
    shown_bytes_with_digest(source, expected).map(|(bytes, _)| bytes)
}

/// Largest file outlined for `enclosing` names. Parsing is linear (a 4.5 MB
/// generated Rust file took 1 s of a 1.2 s search, 2026-10-08) and files this
/// large are almost always generated; their hits keep no enclosing name.
pub(super) const ENCLOSING_MAX_BYTES: usize = 1024 * 1024;

/// The outline of a shown file's `bytes`, read within the parse cap; none
/// for a file over [`ENCLOSING_MAX_BYTES`]. When `known_digest` is provided,
/// reuses it instead of hashing `bytes` again. A text this process has not
/// outlined is read from `saved` before it is parsed, and saved there once
/// parsed.
pub(super) fn outline_of(
    bytes: &[u8],
    known_digest: Option<[u8; 32]>,
    source: &std::path::Path,
    security: &ContentSecurity,
    saved: Option<&SavedOutlines>,
) -> Option<super::enclosing::Outline> {
    if bytes.len() > ENCLOSING_MAX_BYTES {
        return None;
    }
    let digest = match known_digest {
        Some(raw) => hex::encode(raw),
        None => octocode_engine::digest::sha256(bytes),
    };
    let path = source.to_string_lossy();
    if let Some(kept) = OUTLINES.get(&digest, &path, |kept| Outline::clone(kept)) {
        return Some(kept);
    }
    let limit = octocode_runtime_base::security::SourceLimits::REAL.whole_source;
    let text = security.decode_source_bytes(bytes, limit).ok()?;
    let loaded = saved.and_then(|saved| saved.load(&digest, &path, &text));
    let outline = match loaded {
        Some(outline) => outline,
        None => {
            let outline = Outline::of(&text, &path)?;
            if let Some(saved) = saved {
                saved.save(&digest, &path, &text, &outline);
            }
            outline
        }
    };
    let outline = std::sync::Arc::new(outline);
    OUTLINES.put(
        digest,
        path.into_owned(),
        outline.weight(),
        std::sync::Arc::clone(&outline),
    );
    Some(Outline::clone(&outline))
}

/// Lines a shown row stands for: every hit line of a merged block, or every
/// line a match spanning several covers.
pub(super) fn row_lines(row: &SearchMatch) -> Vec<u32> {
    match (&row.match_lines, row.end_line) {
        (Some(lines), _) => lines.clone(),
        (None, Some(last)) => (row.line..=last.max(row.line)).collect(),
        (None, None) => vec![row.line],
    }
}

/// Name the enclosing declaration of every hit row of a page's files, and
/// the declaration a hit declares. A file lists each declaration once and a
/// hit names them by index.
/// Each file is parsed once. The page cut charged the names' size, so a
/// name is never traded for budget; rows of a file over 1 MiB are counted
/// in the returned note, never dropped silently.
pub(super) fn annotate_enclosing(
    files: &mut [SearchFile],
    declaring: Option<&str>,
    output_root: &std::path::Path,
    expected: &dyn Fn(&std::path::Path) -> super::sources::Expected,
    mut outlines: super::verify::Outlines,
    security: &ContentSecurity,
    saved: Option<&SavedOutlines>,
) -> Option<String> {
    let mut names = Vec::with_capacity(files.len());
    let mut oversized_rows = 0usize;
    for file in files.iter() {
        let Some(matches) = file.matches.as_ref().filter(|rows| !rows.is_empty()) else {
            names.push(Vec::new());
            continue;
        };
        let source = output_root.join(&file.path);
        // The secret check already read and outlined most shown files.
        let outline = match outlines.remove(&source) {
            Some(outline) => outline,
            None => shown_outline(&source, expected(&source), security, saved),
        };
        let Some(outline) = outline else {
            // Only a file whose language has declarations lost them to its
            // size (a 3 MiB `uv.lock` never had any).
            if outlined_language(&source)
                && std::fs::metadata(&source)
                    .is_ok_and(|meta| meta.len() > ENCLOSING_MAX_BYTES as u64)
            {
                oversized_rows += matches.len();
            }
            names.push(Vec::new());
            continue;
        };
        names.push(
            row_owners(&outline, matches, declaring)
                .into_iter()
                .zip(row_declared(&outline, matches))
                .collect(),
        );
    }
    for (file, names) in files.iter_mut().zip(names) {
        let mut declarations = Vec::new();
        for (row, (owners, (declared, one_of_several))) in
            file.matches.iter_mut().flatten().zip(names)
        {
            row.enclosing = owners_of(&mut declarations, owners);
            row.declaration = declared_of(&mut declarations, declared, one_of_several);
        }
        file.declarations = declarations;
    }

    (oversized_rows > 0).then(|| {
        format!(
            "Enclosing declarations (enclosing) and the ones hits declare (declaration) are not named in files over 1 MiB; {} there {} none.",
            hit_rows(oversized_rows),
            have(oversized_rows)
        )
    })
}

/// `1 hit row`, `3 hit rows`.
fn hit_rows(rows: usize) -> String {
    format!("{rows} hit {}", if rows == 1 { "row" } else { "rows" })
}

pub(super) fn have(rows: usize) -> &'static str {
    if rows == 1 { "has" } else { "have" }
}

/// Whether `source`'s language has a declaration outline (by extension),
/// or it is a Markdown file, outlined by its sections.
pub(super) fn outlined_language(source: &std::path::Path) -> bool {
    source
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            octocode_syntax::signatures::languages::find_entry(&extension.to_ascii_lowercase())
                .is_some()
        })
        || octocode_tools_shared::source_view::sections::sectioned(&source.to_string_lossy())
}

/// Each row's enclosing declaration, on every row inside one: so no row
/// reads as having none. With `declaring` (a declaration search), only rows that declare
/// that symbol are named.
/// A row's `enclosing`, from the owner of each of its hits (one per
/// matched line of a merged window), each owner listed in `declarations`
/// after the declarations holding it (its chain, the owner last):
/// one index when its hits share one, an index per hit when every hit has
/// one and they differ. A window of which only some hits sit in a
/// declaration names its first hit's, as a one-hit row does, and lists
/// the others.
fn owners_of(
    declarations: &mut Vec<super::types::Enclosing>,
    owners: Vec<Option<Vec<super::types::Enclosing>>>,
) -> Option<super::types::Owners> {
    use super::types::Owners;
    let indexes = owners
        .into_iter()
        .map(|chain| {
            chain?
                .into_iter()
                .map(|declaration| index_of(declarations, declaration))
                .last()
        })
        .collect::<Vec<_>>();
    let first = *indexes.first()?;
    if indexes.iter().all(|index| *index == first) {
        return first.map(Owners::One);
    }
    match indexes.iter().copied().collect::<Option<Vec<_>>>() {
        Some(every) => Some(Owners::PerLine(every)),
        None => first.map(Owners::One),
    }
}

/// `name`'s index in `declarations`, listing it there the first time.
fn index_of(declarations: &mut Vec<super::types::Enclosing>, name: super::types::Enclosing) -> u32 {
    let index = declarations
        .iter()
        .position(|known| *known == name)
        .unwrap_or_else(|| {
            declarations.push(name);
            declarations.len() - 1
        });
    octocode_engine::num::saturating_u32(index)
}

/// A row's `declaration`, from the declarations its hits declare, each
/// listed in `declarations`: one index, or one per declaring hit, in
/// order. `one_of_several`: the row does not tell which declaration it is
/// ([`super::types::Declared::Each`] of one).
fn declared_of(
    declarations: &mut Vec<super::types::Enclosing>,
    declared: Vec<super::types::Enclosing>,
    one_of_several: bool,
) -> Option<super::types::Declared> {
    use super::types::Declared;
    let mut indexes = declared
        .into_iter()
        .map(|declaration| index_of(declarations, declaration))
        .collect::<Vec<_>>();
    indexes.dedup();
    match indexes.as_slice() {
        [] => None,
        [one] if !one_of_several => Some(Declared::One(*one)),
        _ => Some(Declared::Each(indexes)),
    }
}

/// The declarations each row's hits declare ([`Outline::declared`]), in
/// hit order, and whether the row leaves open which one that is: it shows a
/// part of its line, or the line opens several.
pub(super) fn row_declared(
    outline: &super::enclosing::Outline,
    rows: &[SearchMatch],
) -> Vec<(Vec<super::types::Enclosing>, bool)> {
    rows.iter()
        .map(|row| {
            let declared = hits_of(row)
                .filter_map(|(line, (byte, len))| outline.declared(line, byte, len))
                .filter_map(|index| outline.label(index))
                .collect::<Vec<_>>();
            let one_of_several = !declared.is_empty()
                && (row.window_start.is_some()
                    || declared.iter().any(|one| outline.opens_several(one.line)));
            (declared, one_of_several)
        })
        .collect()
}

pub(super) fn row_owners(
    outline: &super::enclosing::Outline,
    rows: &[SearchMatch],
    declaring: Option<&str>,
) -> Vec<Vec<Option<Vec<super::types::Enclosing>>>> {
    rows.iter()
        .map(|row| {
            let named = declaring.is_none_or(|symbol| {
                row_lines(row)
                    .iter()
                    .any(|line| outline.declares(symbol, *line))
            });
            if !named {
                return vec![None];
            }
            hits_of(row)
                .map(|(line, (byte, _))| {
                    outline
                        .owner(line, byte)
                        .map(|owner| outline.chain(owner))
                        .filter(|chain| !chain.is_empty())
                })
                .collect()
        })
        .collect()
}

/// Each hit of `row`, by line and the bytes of it the hit covers (where it
/// starts, and how many): every hit a merged window holds, or the row's
/// one hit (a match spanning lines starts on its first).
fn hits_of(row: &SearchMatch) -> impl Iterator<Item = (u32, (u32, u32))> + '_ {
    let merged = row
        .match_lines
        .as_deref()
        .filter(|lines| lines.len() == row.match_spans.len() && lines.len() > 1);
    let one = merged
        .is_none()
        .then_some((row.line, (row.byte_offset, row.match_len)));
    merged
        .into_iter()
        .flat_map(|lines| lines.iter().copied().zip(row.match_spans.iter().copied()))
        .chain(one)
}

#[cfg(test)]
thread_local! {
    /// Outlines this test thread parsed ([`Outline::of`]), not read back.
    static FRESH_OUTLINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Name lines this test thread's outlines read ([`Outline::new`]).
    static NAME_LINES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
