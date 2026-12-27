//! One scanned blob: its keyword hits, their anchor, the listed lines and the declaration a hit names.
use super::scoring::{LoweredLines, covering_window, goal_terms, hit_score};
use octocode_engine::graph::GraphFactDeclaration;
use octocode_engine::num::saturating_u32;
use octocode_runtime_base::response::numbered::{Mark, push_row};
use octocode_tools_shared::source_view::extraction::MATCH_MARGIN;
use octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;
use std::borrow::Cow;
use std::cell::OnceCell;

// Allocate memo slots only for blocks touched by the keyword or goal scan.
const BLOCK_LINES: usize = 128;
type Block<'a> = OnceCell<Vec<OnceCell<Cow<'a, str>>>>;

pub(super) struct Lowered<'a> {
    raw: &'a [&'a str],
    blocks: Vec<Block<'a>>,
}

impl<'a> Lowered<'a> {
    pub(super) fn new(raw: &'a [&'a str]) -> Self {
        let blocks = raw.chunks(BLOCK_LINES).map(|_| OnceCell::new()).collect();
        Self { raw, blocks }
    }
}

impl LoweredLines for Lowered<'_> {
    fn len(&self) -> usize {
        self.raw.len()
    }

    fn line(&self, index: usize) -> &str {
        let block = index / BLOCK_LINES;
        let lines = self.blocks[block].get_or_init(|| {
            let len = (self.raw.len() - block * BLOCK_LINES).min(BLOCK_LINES);
            (0..len).map(|_| OnceCell::new()).collect()
        });
        lines[index % BLOCK_LINES].get_or_init(|| {
            let line = self.raw[index];
            if line
                .bytes()
                .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
            {
                Cow::Borrowed(line)
            } else {
                Cow::Owned(line.to_lowercase())
            }
        })
    }
}

/// Bound an optional matchString anchor; hit evidence itself remains complete.
const MAX_DECLARATION_ANCHOR_CHARS: usize = 200;

/// Source lines listed before and after each hit line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::gh_search_code) struct Window {
    pub(in crate::gh_search_code) before: usize,
    pub(in crate::gh_search_code) after: usize,
}

/// One line holding a keyword.
pub(super) struct Hit {
    /// Its 0-based line index.
    pub(super) index: usize,
    /// The byte of its first keyword in the lowercase line.
    pub(super) at: usize,
    /// It holds every keyword.
    pub(super) every: bool,
    /// How well it fits the goal ([`hit_score`]).
    pub(super) score: (usize, usize),
}

impl Hit {
    /// Its 1-based line number.
    pub(super) fn number(&self) -> u32 {
        saturating_u32(self.index + 1)
    }
}

/// One scanned blob: its lines, as read and lowercased, the private-key
/// blocks no listed line may show, and the declarations its grammar
/// outlines on its keyword lines ([`hit_declarations`]; none for a file
/// type without an outline), sorted by name line.
pub(super) struct Blob<'a> {
    /// The file byte its text starts at, when the text is the file's own
    /// bytes: only then does a window's byte name the line's
    /// ([`Windowed::from`](super::Windowed)).
    pub(super) base: Option<usize>,
    pub(super) raw: &'a [&'a str],
    pub(super) lowered: Lowered<'a>,
    /// Its lines in the shared sealed view
    /// (`source_view::prepare::sealed_view`): judged with the whole blob, so
    /// no listed window shows a value whose secrecy lies outside it. Line N
    /// is source line N.
    pub(super) clean: Vec<&'a str>,
    pub(super) key_blocks: Vec<(u32, u32)>,
    pub(super) declared: Vec<&'a GraphFactDeclaration>,
}

/// What a hit line states about the read around it, as the outline states
/// it (`view:"symbols"`): the block declaration the line declares, or, in a
/// Markdown file, the innermost section holding it. The read of
/// `line..=end_line` returns it whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gh_search_code) struct Declared {
    /// The hit line it is listed for (1-based): a row lists it with that hit.
    pub(in crate::gh_search_code) hit: u32,
    /// Its name line (1-based): the hit line of a declaration, the heading
    /// line of a section.
    pub(in crate::gh_search_code) line: u32,
    /// Its last line (1-based).
    pub(in crate::gh_search_code) end_line: u32,
    pub(in crate::gh_search_code) kind: String,
    pub(in crate::gh_search_code) name: String,
}

impl Declared {
    /// Several hits can point at the same declaration. The hit number
    /// is deliberately absent from its identity.
    pub(in crate::gh_search_code) fn key(&self) -> (u32, u32, &str, &str) {
        (self.line, self.end_line, &self.kind, &self.name)
    }
}

/// The `kind` a Markdown section is listed by, as localSearch lists it.
const SECTION_KIND: &str = "section";

/// Whether a declaration spans more than one line: only then does a read
/// of it return more than its own line.
fn is_block(declared: &GraphFactDeclaration) -> bool {
    declared.range.end.line > declared.range.start.line
}

/// The declarations of an outline (`declarations`, in outline order) whose
/// name line is a `found` keyword line (the only lines a hit is scored or
/// anchored on), by name line, outline order within one line. They borrow
/// the outline: the rest of it is never copied.
pub(super) fn hit_declarations<'a>(
    declarations: &'a [GraphFactDeclaration],
    found: &[Found],
) -> Vec<&'a GraphFactDeclaration> {
    let mut declared: Vec<&GraphFactDeclaration> = declarations
        .iter()
        .filter(|declared| {
            found
                .binary_search_by_key(&(name_line(declared) - 1), |&(index, _, _)| index)
                .is_ok()
        })
        .collect();
    declared.sort_by_key(|declared| name_line(declared));
    declared
}

/// A declaration's 1-based name line.
fn name_line(declared: &GraphFactDeclaration) -> usize {
    declared.selection_range.start.line as usize + 1
}

/// A keyword line before scoring: its 0-based index, the byte of its first
/// keyword in the lowercase line and that keyword's length.
pub(super) type Found = (usize, usize, usize);

impl Blob<'_> {
    /// The declaration whose name the keyword at byte `at` of line `index`
    /// is: its name line is the hit line, and the name ends past `at`. A
    /// binary search finds the line's declarations, so scoring every hit
    /// costs no pass over the whole outline.
    pub(super) fn declares(&self, index: usize, at: usize) -> Option<&GraphFactDeclaration> {
        let lower = self.lowered.line(index);
        let from = self
            .declared
            .partition_point(|declared| name_line(declared) < index + 1);
        self.declared[from..]
            .iter()
            .copied()
            .take_while(|declared| name_line(declared) == index + 1)
            .find(|declared| {
                let name = declared.name.to_lowercase();
                !name.is_empty()
                    && lower
                        .find(&name)
                        .is_some_and(|start| start + name.len() > at)
            })
    }

    /// The block declaration each of `hits` declares ([`Self::declares`], the
    /// rule that scores and anchors a hit), in hit order: one whose name the
    /// listed line still shows, so no entry names what the sealed view or a
    /// private-key block hides.
    pub(super) fn declared_blocks(&self, hits: &[Hit]) -> Vec<Declared> {
        hits.iter()
            .filter_map(|hit| {
                let declared = self
                    .declares(hit.index, hit.at)
                    .filter(|declared| is_block(declared))?;
                let shown = !self.in_key_block(hit.number())
                    && self.clean[hit.index].contains(declared.name.as_str());
                shown.then(|| Declared {
                    hit: hit.number(),
                    line: hit.number(),
                    end_line: declared.range.end.line.saturating_add(1),
                    kind: declared.kind.clone(),
                    name: declared.name.clone(),
                })
            })
            .collect()
    }

    /// The innermost of a Markdown file's `sections` holding each of `hits`
    /// (the shared outline a `block:true` read widens to), in hit order: a
    /// section of more than one line whose heading the listed view still
    /// shows. Hits of one section each list it; a row states it once.
    pub(super) fn sections_of(
        &self,
        hits: &[Hit],
        sections: &[octocode_tools_shared::source_view::sections::Section],
    ) -> Vec<Declared> {
        hits.iter()
            .filter_map(|hit| {
                let section = octocode_tools_shared::source_view::sections::innermost(
                    sections,
                    hit.index + 1,
                )
                .filter(|section| section.end > section.line && !section.name.is_empty())?;
                let line = saturating_u32(section.line);
                let shown = !self.in_key_block(line)
                    && self
                        .clean
                        .get(section.line - 1)
                        .is_some_and(|heading| heading.contains(section.name.as_str()));
                shown.then(|| Declared {
                    hit: hit.number(),
                    line,
                    end_line: saturating_u32(section.end),
                    kind: SECTION_KIND.to_owned(),
                    name: section.name.clone(),
                })
            })
            .collect()
    }

    /// Every keyword line of `text`, in file order, unscored. Uses a single
    /// byte-level automaton on ASCII text and ASCII lines so non-matching
    /// lines never materialize lowercase strings.
    pub(super) fn find(
        text: &str,
        lowered: &Lowered<'_>,
        needles: &[String],
        ascii_matcher: Option<&regex::bytes::Regex>,
    ) -> Vec<Found> {
        if lowered.len() == 0 {
            return Vec::new();
        }
        if text.is_ascii()
            && let Some(matcher) = ascii_matcher
        {
            let base = text.as_ptr() as usize;
            let mut cursor = 0usize;
            let mut last = None;
            let mut found = Vec::new();
            for matched in matcher.find_iter(text.as_bytes()) {
                let start = matched.start();
                cursor += lowered.raw[cursor..]
                    .partition_point(|line| (line.as_ptr() as usize - base) <= start);
                let index = cursor.saturating_sub(1);
                if last == Some(index) || index >= lowered.len() {
                    continue;
                }
                last = Some(index);
                let lower = lowered.line(index);
                if let Some((at, needle)) = needles
                    .iter()
                    .filter_map(|needle| lower.find(needle.as_str()).map(|at| (at, needle)))
                    .min()
                {
                    found.push((index, at, needle.len()));
                }
            }
            return found;
        }
        (0..lowered.len())
            .filter_map(|index| {
                if let Some(matcher) = ascii_matcher
                    && lowered.raw[index].is_ascii()
                    && !matcher.is_match(lowered.raw[index].as_bytes())
                {
                    return None;
                }
                let lower = lowered.line(index);
                let (at, needle) = needles
                    .iter()
                    .filter_map(|needle| lower.find(needle.as_str()).map(|at| (at, needle)))
                    .min()?;
                Some((index, at, needle.len()))
            })
            .collect()
    }

    /// The `found` keyword lines, scored against the goal; a line holds
    /// every term when it holds each of `all` and, when `any` is set, one
    /// of `any`.
    pub(super) fn hits(
        &self,
        found: Vec<Found>,
        needles: &[String],
        (all, any): (&[String], &[String]),
        goal: &str,
    ) -> Vec<Hit> {
        let terms = goal_terms(goal, needles, &self.lowered);
        found
            .into_iter()
            .map(|(index, at, length)| {
                let line = self.lowered.line(index);
                Hit {
                    index,
                    at,
                    every: all.iter().all(|term| line.contains(term.as_str()))
                        && (any.is_empty() || any.iter().any(|term| line.contains(term.as_str()))),
                    score: hit_score(
                        &self.lowered,
                        index,
                        at + length,
                        self.declares(index, at).is_some(),
                        &terms,
                    ),
                }
            })
            .collect()
    }

    pub(super) fn in_key_block(&self, number: u32) -> bool {
        self.key_blocks
            .iter()
            .any(|&(start, end)| (start..=end).contains(&number))
    }

    /// The hit a cut row's listing centers on, as its line number (0: none):
    /// the best-scoring line holding every keyword when any exist; else the
    /// first hit of the smallest window holding every keyword (one opened by
    /// a declaration first); else the best-scoring keyword line.
    pub(super) fn anchor(&self, hits: &[Hit], needles: &[String]) -> u32 {
        let any_every = hits.iter().any(|hit| hit.every);
        let window = (!any_every && needles.len() > 1)
            .then(|| {
                covering_window(hits, &self.lowered, needles, |start| {
                    self.declared_head(&hits[start]).is_some()
                })
            })
            .flatten();
        if let Some((start, _)) = window {
            return hits[start].number();
        }
        let mut best: Option<(u32, _)> = None;
        for hit in hits.iter().filter(|hit| !any_every || hit.every) {
            if best.is_none_or(|(_, score)| hit.score > score) {
                best = Some((hit.number(), hit.score));
            }
        }
        best.map_or(0, |(number, _)| number)
    }

    /// Every keyword line with its `window` of context, from the sealed view
    /// before response pagination. Overlapping windows merge: a line lists once.
    /// A line too long for a byte page is listed as windows of it
    /// ([`line_windows`]), and its number goes to the second list: its
    /// row's read reads it whole. Each snippet, a run of consecutive lines,
    /// drops the indentation its lines share ([`shared_indentation`]), here,
    /// so a listing is kept, priced and cut as it is shown.
    pub(super) fn listing(
        &self,
        hits: &[Hit],
        window: Window,
        needles: &[String],
    ) -> (Vec<String>, Vec<super::Windowed>) {
        let mut lines: Vec<(usize, Mark)> = Vec::with_capacity(hits.len());
        // The first line not yet listed: hits ascend, so windows only advance.
        let mut next = 0;
        for hit in hits {
            let from = hit.index.saturating_sub(window.before).max(next);
            let to = hit
                .index
                .saturating_add(window.after)
                .min(self.raw.len().saturating_sub(1));
            for index in from..=to {
                // A hit line is a selected row, a line its window adds a
                // context row.
                let mark = if hits.binary_search_by_key(&index, |hit| hit.index).is_ok() {
                    Mark::Selected
                } else {
                    Mark::Context
                };
                lines.push((index, mark));
            }
            next = next.max(to + 1);
        }
        let mut listed = Vec::with_capacity(lines.len());
        let mut windowed = Vec::new();
        for snippet in lines.chunk_by(|(line, _), (after, _)| line + 1 == *after) {
            let snippet = snippet
                .iter()
                .map(|&(index, mark)| {
                    let text = self.shown(index);
                    let windows = line_windows(&text, needles);
                    Shown {
                        index,
                        mark,
                        text,
                        windows,
                    }
                })
                .collect::<Vec<_>>();
            // A window states columns of its source line and may start inside
            // it: beside one, every line keeps the indentation it is read by.
            let shared = if snippet.iter().any(|line| line.windows.is_some()) {
                ""
            } else {
                shared_indentation(snippet.iter().map(|line| line.text.as_ref()))
            };
            for line in &snippet {
                self.list(line, shared, &mut listed, &mut windowed);
            }
        }
        (listed, windowed)
    }

    /// `line` as listed: one numbered row (`"<number>:<text>"`, `-` for
    /// a context line, [`push_row`]) less the indentation its snippet
    /// `shared`, or, for a line longer than a byte
    /// page, one `"<number>:<text> (col N)"` entry per
    /// window of it ([`line_windows`]), N the 1-based column (UTF-16 units)
    /// of the window's first hit, as a localSearch hit states its own: `col`
    /// means a hit's column in every hit string. The keyword locates that
    /// hit in the window; a window with no keyword in view (the line's head)
    /// states no column.
    fn list(
        &self,
        line: &Shown<'_>,
        shared: &str,
        listed: &mut Vec<String>,
        windowed: &mut Vec<super::Windowed>,
    ) {
        let Shown {
            index,
            mark,
            text: shown,
            windows,
        } = line;
        let number = saturating_u32(index + 1);
        let Some(windows) = windows else {
            let text = shown.get(common_prefix(shown, shared)..).unwrap_or(shown);
            let mut entry = String::with_capacity(text.len() + 8);
            push_row(&mut entry, number, *mark, text);
            listed.push(entry);
            return;
        };
        // The byte of the line the first window starts at: exact only when
        // the listed text is the line's own bytes, read from the file's own.
        let from = self
            .base
            .filter(|_| *shown == self.raw[*index])
            .zip(windows.first())
            .map(|(_, (range, _))| u64::try_from(range.start).unwrap_or(u64::MAX));
        windowed.push(super::Windowed { line: number, from });
        for (range, first_hit) in windows {
            let text = shown.get(range.clone()).unwrap_or_default();
            let mut entry = String::with_capacity(text.len() + 16);
            push_row(&mut entry, number, *mark, text);
            if let Some(hit) = first_hit {
                let column =
                    octocode_engine::text::utf8_offsets::byte_to_utf16_offset(shown, *hit) + 1;
                entry.push_str(&format!(" (col {column})"));
            }
            listed.push(entry);
        }
    }

    /// The placeholders `listed` lines show beyond the source lines they
    /// number: the values this listing redacted.
    pub(super) fn redactions(&self, listed: &[String]) -> usize {
        listed
            .iter()
            .filter_map(|line| {
                let row = octocode_runtime_base::response::numbered::numbered_row(line)?;
                let shown = row.text;
                let raw = self
                    .raw
                    .get(usize::try_from(row.line).ok()?.checked_sub(1)?)?;
                Some(
                    octocode_runtime_base::security::placeholders(shown)
                        .saturating_sub(octocode_runtime_base::security::placeholders(raw)),
                )
            })
            .sum()
    }

    /// One line's text as listed: hidden in a private-key block, its sealed
    /// view otherwise.
    fn shown(&self, index: usize) -> std::borrow::Cow<'_, str> {
        if self.in_key_block(saturating_u32(index + 1)) {
            octocode_runtime_base::security::hide_key_line(self.raw[index]).into()
        } else {
            self.clean[index].into()
        }
    }

    /// The hit line as a `matchString` when its keyword is the name of a
    /// block declaration the grammar outlines (a `matchString` + `block`
    /// read then returns the whole declaration), the line is short and
    /// unique in the file, and the sealed view leaves it unchanged.
    pub(super) fn declared_head(&self, hit: &Hit) -> Option<String> {
        self.declares(hit.index, hit.at)
            .filter(|declared| is_block(declared))?;
        let head = self.raw[hit.index].trim();
        if head.is_empty() || head.chars().count() > MAX_DECLARATION_ANCHOR_CHARS {
            return None;
        }
        let needle = head.to_lowercase();
        let needle_ascii = needle.is_ascii();
        let matches = (0..self.lowered.len())
            .filter(|&index| {
                let raw = self.raw[index];
                if needle_ascii && raw.is_ascii() {
                    raw.as_bytes()
                        .windows(needle.len())
                        .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
                } else {
                    self.lowered.line(index).contains(&needle)
                }
            })
            .take(2)
            .count();
        if matches != 1 {
            return None;
        }
        (self.clean[hit.index] == self.raw[hit.index]).then(|| head.to_owned())
    }
}

/// One line to list: its index, whether it is a hit, its sealed text and,
/// for a line longer than a byte page, its windows ([`line_windows`]).
struct Shown<'a> {
    index: usize,
    mark: Mark,
    text: Cow<'a, str>,
    windows: Option<Vec<LineWindow>>,
}

/// The bytes of a line one window shows, and its first hit's byte.
type LineWindow = (std::ops::Range<usize>, Option<usize>);

/// The spaces and tabs every one of `lines` starts with, character for
/// character. A blank line has no indentation of its own, so it is not asked.
fn shared_indentation<'a>(lines: impl Iterator<Item = &'a str>) -> &'a str {
    lines
        .filter_map(|line| {
            let text = line.trim_start_matches([' ', '\t']);
            line.strip_suffix(text).filter(|_| !text.is_empty())
        })
        .reduce(|shared, own| shared.get(..common_prefix(shared, own)).unwrap_or_default())
        .unwrap_or_default()
}

/// How many leading bytes `text` has in common with the ASCII `indentation`.
fn common_prefix(text: &str, indentation: &str) -> usize {
    text.bytes()
        .zip(indentation.bytes())
        .take_while(|(own, shared)| own == shared)
        .count()
}

/// The windows a line too long for one byte page is listed as, each with
/// the byte its first keyword hit starts at: `None` for a line of at most
/// [`MIN_BYTE_PAGE`] bytes, listed whole. Else the line's text
/// [`MATCH_MARGIN`] bytes on each side of each keyword in it
/// (case-insensitive), on character boundaries, overlapping and touching
/// windows joined, as a localSearch row shows such a line
/// (`octocode_engine::types::RowWindow`); a line with no keyword in view (a
/// context line, or one whose keyword the sealed view hides) shows its first
/// [`MATCH_MARGIN`] bytes, with no hit. `None` too when the windows join
/// into the whole line.
pub(super) fn line_windows(text: &str, needles: &[String]) -> Option<Vec<LineWindow>> {
    if text.len() <= MIN_BYTE_PAGE {
        return None;
    }
    // Lowercase copies whose bytes are the line's place each hit; a full
    // lowercase only for a non-ASCII keyword, and only when it keeps the
    // line's byte places.
    let ascii = text.to_ascii_lowercase();
    let lower = needles
        .iter()
        .any(|needle| !needle.is_ascii())
        .then(|| text.to_lowercase())
        .filter(|lower| lower.len() == text.len());
    let mut found = needles
        .iter()
        .filter(|needle| !needle.is_empty())
        .flat_map(|needle| {
            let haystack = if needle.is_ascii() {
                Some(ascii.as_str())
            } else {
                lower.as_deref()
            };
            haystack
                .into_iter()
                .flat_map(move |haystack| haystack.match_indices(needle.as_str()))
                .map(|(at, matched)| at..at + matched.len())
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|hit| (hit.start, hit.end));
    let mut windows: Vec<LineWindow> = Vec::new();
    for hit in found {
        let from = text.floor_char_boundary(hit.start.saturating_sub(MATCH_MARGIN));
        let to = text.ceil_char_boundary(hit.end.saturating_add(MATCH_MARGIN).min(text.len()));
        match windows.last_mut() {
            Some((before, _)) if from <= before.end => before.end = before.end.max(to),
            _ => windows.push((from..to, Some(hit.start))),
        }
    }
    if windows.is_empty() {
        windows.push((0..text.ceil_char_boundary(MATCH_MARGIN), None));
    }
    let whole = matches!(windows.as_slice(), [(one, _)] if *one == (0..text.len()));
    (!whole).then_some(windows)
}
