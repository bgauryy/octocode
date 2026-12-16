//! The byte ranges a judge wrote into the text a file is searched as
//! ([`crate::types::ServedText::written`]), and the one rule every count of a
//! served file follows: a match the placeholder's own spelling makes is no
//! match ([`each_own`]). A read's range scans (localFetch, ghGetFileContent)
//! follow the same rule through [`each_own_in`].
use std::ops::Range;

/// Whether `found` (a match's byte range) takes a byte of `written`
/// (ascending, disjoint ranges of the same text). An empty match takes one
/// when it sits strictly inside a written range: between two of its bytes.
pub fn takes(written: &[Range<usize>], found: Range<usize>) -> bool {
    // The first range that ends after the match starts.
    let first = written.partition_point(|range| range.end <= found.start);
    written.get(first).is_some_and(|range| {
        if found.is_empty() {
            range.start < found.start
        } else {
            range.start < found.end
        }
    })
}

/// The written ranges that meet `block` (a range of the searched text), as
/// ranges of the block's own bytes: what a matcher run over the block alone
/// must not take.
pub(super) fn within(written: &[Range<usize>], block: Range<usize>) -> Vec<Range<usize>> {
    let first = written.partition_point(|range| range.end <= block.start);
    written[first..]
        .iter()
        .take_while(|range| range.start < block.end)
        .map(|range| {
            range.start.max(block.start) - block.start..range.end.min(block.end) - block.start
        })
        .collect()
}

/// Each match of `matcher` in `bytes` that the source's text makes, left to
/// right and non-overlapping, as `find_iter` yields them (`matched` returns
/// whether to go on); `hidden` are the ranges of `bytes` a judge wrote. A
/// match that takes none of them is the source's own text. One that takes
/// some counts only when it holds whatever was written there: it matches the
/// same bytes with every written byte made `FILLER`, a byte no placeholder
/// spells, so `.*` or `\S+` across a masked value still matches, as the
/// source does, while a match the placeholder's own spelling makes
/// (`REDACTED`, `\[`, `[A-Z]{5}`) is none. After one that is none, the search
/// goes on from the character after where it began, so a shorter or later
/// match it covered is still found (`\]?"` finds the `"` after a
/// placeholder's `]`). Neither text holds a byte the judge withheld.
pub fn each_own<M: grep_matcher::Matcher>(
    matcher: &M,
    bytes: &[u8],
    hidden: &[Range<usize>],
    mut matched: impl FnMut(grep_matcher::Match) -> bool,
) -> Result<(), M::Error> {
    if hidden.is_empty() {
        return matcher.find_iter(bytes, matched);
    }
    each_own_in(
        bytes,
        hidden,
        |text, at| Ok(matcher.find_at(text, at)?.map(|m| m.start()..m.end())),
        |found| matched(grep_matcher::Match::new(found.start, found.end)),
    )
}

/// A text a match rule runs over ([`each_own_in`]): bytes, as a file search
/// reads them, or UTF-8 text, as a read's range scan does.
pub trait Searched {
    /// The text with every byte of `hidden` made `FILLER`, each offset
    /// kept.
    type Filled: std::ops::Deref<Target = Self>;
    fn bytes(&self) -> &[u8];
    fn filled(&self, hidden: &[Range<usize>]) -> Self::Filled;
    /// Where the search goes on after an empty match at `at`.
    fn after_empty(&self, at: usize) -> usize;
}

impl Searched for [u8] {
    type Filled = Vec<u8>;
    fn bytes(&self) -> &[u8] {
        self
    }
    fn filled(&self, hidden: &[Range<usize>]) -> Vec<u8> {
        fill(self, hidden)
    }
    /// As `find_iter` over bytes: one byte on.
    fn after_empty(&self, at: usize) -> usize {
        at + 1
    }
}

impl Searched for str {
    type Filled = String;
    fn bytes(&self) -> &[u8] {
        self.as_bytes()
    }
    /// Every character with a byte in `hidden` is made `FILLER` bytes,
    /// one for each of its bytes: the text stays UTF-8 with every offset
    /// kept, whatever the ranges' edges.
    fn filled(&self, hidden: &[Range<usize>]) -> String {
        let mut filled = String::with_capacity(self.len());
        for (at, c) in self.char_indices() {
            if takes(hidden, at..at + c.len_utf8()) {
                filled.extend(std::iter::repeat_n(char::from(FILLER), c.len_utf8()));
            } else {
                filled.push(c);
            }
        }
        filled
    }
    /// As `find_iter` over text: the next character.
    fn after_empty(&self, at: usize) -> usize {
        next_char(self.as_bytes(), at)
    }
}

/// [`each_own`] for any finder: `find_at(text, at)` is the first match at or
/// after `at` in `text` (the searched text or its filled copy), its context
/// before `at` considered, as a matcher's `find_at` is. Every match the
/// source's own text makes, left to right and non-overlapping; `matched`
/// returns whether to go on.
pub fn each_own_in<T: Searched + ?Sized, E>(
    text: &T,
    hidden: &[Range<usize>],
    mut find_at: impl FnMut(&T, usize) -> Result<Option<Range<usize>>, E>,
    mut matched: impl FnMut(Range<usize>) -> bool,
) -> Result<(), E> {
    let bytes = text.bytes();
    let mut filled: Option<T::Filled> = None;
    let (mut at, mut last_end) = (0, None);
    while at <= bytes.len() {
        let Some(found) = find_at(text, at)? else {
            break;
        };
        if takes(hidden, found.clone()) {
            let filled = filled.get_or_insert_with(|| text.filled(hidden));
            let holds = find_at(filled, found.start)?.is_some_and(|again| again == found);
            if !holds {
                at = next_char(bytes, found.start);
                continue;
            }
        }
        // As `find_iter`: an empty match steps on, and one right where the
        // last match ended is none.
        if found.is_empty() {
            at = text.after_empty(found.end);
            if last_end == Some(found.end) {
                continue;
            }
        } else {
            at = found.end;
        }
        last_end = Some(found.end);
        if !matched(found) {
            break;
        }
    }
    Ok(())
}

/// What stands in for every written byte when a match is tried again
/// ([`each_own`]): a control byte, which no placeholder or blank a judge
/// writes holds, so a match that needs a placeholder's characters fails on
/// it, and one byte for one, so every offset stays.
const FILLER: u8 = 0x01;

/// `bytes` with each byte of `hidden` made [`FILLER`].
pub(super) fn fill(bytes: &[u8], hidden: &[Range<usize>]) -> Vec<u8> {
    let mut filled = bytes.to_vec();
    for range in hidden {
        if let Some(written) = filled.get_mut(range.clone()) {
            written.fill(FILLER);
        }
    }
    filled
}

/// The first byte of the character after the one at `at` in `bytes`.
fn next_char(bytes: &[u8], at: usize) -> usize {
    let mut next = at + 1;
    while bytes.get(next).is_some_and(|byte| byte & 0xC0 == 0x80) {
        next += 1;
    }
    next
}

#[cfg(test)]
mod tests;
