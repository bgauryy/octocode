//! A collapsed `<details>` block that only repeats what the body already
//! shows (a review bot's prompt for AI agents restating its finding) folds
//! to one marker naming it. A block whose text adds anything stays whole.
use super::markdown::{Scan, in_code, part};
use std::borrow::Cow;
use std::ops::Range;

/// What a folded block leaves, after its summary: the block's text is the
/// body's visible text again.
const FOLDED: &str = "folded: it repeats this body's visible text";

/// One top-level `<details>` block outside code.
struct Block {
    /// The block from `<details` through `</details>`.
    whole: Range<usize>,
    /// The text inside its `<summary>`, which a collapsed block still shows.
    summary: Option<Range<usize>>,
    /// What the block hides until opened: after its summary, before
    /// `</details>`.
    content: Range<usize>,
}

/// `text` with each top-level `<details>` block whose text (its fence lines
/// and whitespace aside) appears word for word in the text the body shows
/// outside every such block folded to a marker: `[details "<summary>"
/// folded: …]`. An empty block, and one the marker would not shorten, stay.
pub(super) fn fold_repeats(text: &str) -> Cow<'_, str> {
    if !contains_ignoring_case(text.as_bytes(), b"<details") {
        return Cow::Borrowed(text);
    }
    let scan = Scan::of(text);
    let blocks = blocks(text, &scan.code);
    if blocks.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut visible = String::new();
    let mut at = 0;
    for block in &blocks {
        visible.push_str(part(text, at..block.whole.start));
        if let Some(summary) = &block.summary {
            visible.push(' ');
            visible.push_str(part(text, summary.clone()));
        }
        visible.push(' ');
        at = block.whole.end;
    }
    visible.push_str(part(text, at..text.len()));
    let visible = format!(" {} ", words(&visible));
    let mut out = String::new();
    let mut at = 0;
    for block in &blocks {
        let hidden = words(&without_fences(text, block.content.clone(), &scan.fences));
        if hidden.is_empty() || !visible.contains(&format!(" {hidden} ")) {
            continue;
        }
        let marker = match &block.summary {
            Some(summary) => format!(
                "[details \"{}\" {FOLDED}]",
                words(part(text, summary.clone()))
            ),
            None => format!("[details {FOLDED}]"),
        };
        if marker.len() >= block.whole.len() {
            continue;
        }
        out.push_str(part(text, at..block.whole.start));
        out.push_str(&marker);
        at = block.whole.end;
    }
    if at == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(part(text, at..text.len()));
    Cow::Owned(out)
}

/// `text`'s words, one space apart.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of `range` without the fence lines that open and close its
/// code blocks: markup, not text.
fn without_fences(text: &str, range: Range<usize>, fences: &[Range<usize>]) -> String {
    let mut kept = String::with_capacity(range.len());
    let mut at = range.start;
    for line in part(text, range).split_inclusive('\n') {
        if fences.iter().any(|fence| fence.start == at) {
            kept.push('\n');
        } else {
            kept.push_str(line);
        }
        at += line.len();
    }
    kept
}

/// The top-level `<details>` blocks of `text` outside `code`, each closed.
fn blocks(text: &str, code: &[Range<usize>]) -> Vec<Block> {
    const CLOSE: &[u8] = b"</details>";
    let bytes = text.as_bytes();
    let mut blocks = Vec::new();
    let mut depth = 0usize;
    let mut open = 0..0;
    let mut at = 0;
    while let Some(offset) = memchr::memchr(b'<', &bytes[at..]) {
        let tag = at + offset;
        at = tag + 1;
        if in_code(code, tag) {
            continue;
        }
        if let Some(end) = tag_end(bytes, tag, b"details") {
            if depth == 0 {
                open = tag..end;
            }
            depth += 1;
            at = end;
        } else if starts_ignoring_case(&bytes[tag..], CLOSE) && depth > 0 {
            depth -= 1;
            if depth == 0 {
                let (summary, content_start) = summary(bytes, open.end, tag, code);
                blocks.push(Block {
                    whole: open.start..tag + CLOSE.len(),
                    summary,
                    content: content_start..tag,
                });
            }
            at = tag + CLOSE.len();
        }
    }
    blocks
}

/// The `<summary>` right after a block's opening tag (`from`), before `to`:
/// the text inside it and where the block's content starts after it.
fn summary(
    bytes: &[u8],
    from: usize,
    to: usize,
    code: &[Range<usize>],
) -> (Option<Range<usize>>, usize) {
    const CLOSE: &[u8] = b"</summary>";
    let tag = from
        + bytes[from..to]
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count();
    let Some(inner) = tag_end(&bytes[..to], tag, b"summary").filter(|_| !in_code(code, tag)) else {
        return (None, from);
    };
    let Some(close) = (inner..to).find(|at| starts_ignoring_case(&bytes[*at..to], CLOSE)) else {
        return (None, from);
    };
    (Some(inner..close), close + CLOSE.len())
}

/// The end (past `>`) of the opening tag `<name …>` at `at`.
fn tag_end(bytes: &[u8], at: usize, name: &[u8]) -> Option<usize> {
    let rest = bytes.get(at + 1..)?;
    if bytes.get(at) != Some(&b'<') || !starts_ignoring_case(rest, name) {
        return None;
    }
    let after = rest.get(name.len()..)?;
    if !after
        .first()
        .is_some_and(|byte| *byte == b'>' || byte.is_ascii_whitespace())
    {
        return None;
    }
    memchr::memchr(b'>', after).map(|close| at + 1 + name.len() + close + 1)
}

fn starts_ignoring_case(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn contains_ignoring_case(bytes: &[u8], needle: &[u8]) -> bool {
    bytes
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}
