//! Native Linked Editing & Auto-Close Tags (`linked_editing = true`) for HTML/JSX/TSX/XML/SVG/Vue/Svelte.
//! Replaces Auto Rename Tag and Auto Close Tag extensions natively with single-step undo.

use std::cell::RefCell;
use std::ops::Range;
use std::path::Path;

const VOID_HTML_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

pub fn supports_linked_tags(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "html" | "htm" | "jsx" | "tsx" | "xml" | "svg" | "vue" | "svelte" | "astro"
            )
        })
}

fn is_tag_name_char(ch: char, first: bool) -> bool {
    if first {
        ch.is_ascii_alphabetic() || ch == '_' || ch == ':'
    } else {
        ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':')
    }
}

fn is_valid_tag_name(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_tag_name_char(first, true) && chars.all(|c| is_tag_name_char(c, false))
}

fn is_void_tag(name: &str) -> bool {
    VOID_HTML_TAGS
        .iter()
        .any(|void| void.eq_ignore_ascii_case(name))
}

fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(b, _)| b)
}

#[derive(Debug, Clone)]
struct ParsedTag {
    name: String,
    name_chars: Range<usize>,
    closing: bool,
    self_closing: bool,
}

struct CachedTagPairs {
    len: usize,
    hash: u64,
    total_chars: usize,
    pairs: Vec<(Range<usize>, Range<usize>)>,
}

thread_local! {
    static TAG_PAIR_CACHE: RefCell<Option<CachedTagPairs>> = const { RefCell::new(None) };
    #[cfg(test)]
    static TAG_PARSE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn parse_tags(text: &str) -> (usize, Vec<ParsedTag>) {
    #[cfg(test)]
    TAG_PARSE_COUNT.with(|c| c.set(c.get() + 1));

    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut iter = text.char_indices().enumerate().peekable();
    let mut total_chars = 0usize;

    while let Some((char_idx, (byte_idx, ch))) = iter.next() {
        total_chars = char_idx + 1;
        if ch != '<' {
            continue;
        }
        let next_b = bytes.get(byte_idx + 1).copied();
        if matches!(next_b, Some(b'!' | b'?')) {
            if let Some((ci, _)) = iter.next() {
                total_chars = ci + 1;
            }
            continue;
        }
        let closing = next_b == Some(b'/');
        if closing && let Some((ci, _)) = iter.next() {
            total_chars = ci + 1;
        }
        let Some(&(name_start_char, (name_start_byte, first_ch))) = iter.peek() else {
            break;
        };
        if !is_tag_name_char(first_ch, true) {
            continue;
        }
        let _ = iter.next();
        total_chars = name_start_char + 1;
        let mut name_end_char = name_start_char + 1;
        let mut name_end_byte = name_start_byte + first_ch.len_utf8();
        while let Some(&(ci, (bi, c))) = iter.peek() {
            if !is_tag_name_char(c, false) {
                break;
            }
            let _ = iter.next();
            total_chars = ci + 1;
            name_end_char = ci + 1;
            name_end_byte = bi + c.len_utf8();
        }
        let mut quote: Option<char> = None;
        let mut prev_slash = false;
        let mut found_gt = false;
        while let Some(&(ci, (_, c))) = iter.peek() {
            if let Some(q) = quote {
                let _ = iter.next();
                total_chars = ci + 1;
                if c == q {
                    quote = None;
                }
                prev_slash = false;
            } else if matches!(c, '"' | '\'') {
                let _ = iter.next();
                total_chars = ci + 1;
                quote = Some(c);
                prev_slash = false;
            } else if c == '<' {
                break;
            } else if c == '>' {
                let _ = iter.next();
                total_chars = ci + 1;
                found_gt = true;
                break;
            } else {
                let _ = iter.next();
                total_chars = ci + 1;
                prev_slash = c == '/';
            }
        }
        if found_gt {
            out.push(ParsedTag {
                name: text[name_start_byte..name_end_byte].to_owned(),
                name_chars: name_start_char..name_end_char,
                closing,
                self_closing: !closing && prev_slash,
            });
        }
    }
    (total_chars, out)
}

/// Snapshot captured right before `TextEdit` runs when the caret sits inside a paired HTML/JSX tag name.
#[derive(Debug, Clone)]
pub struct LinkedAnchor {
    old_len: usize,
    edited: Range<usize>,
    partner: Range<usize>,
}

impl LinkedAnchor {
    pub fn capture(text: &str, caret: Option<usize>) -> Option<Self> {
        let caret = caret?;
        let hash = fnv1a64(text.as_bytes());
        TAG_PAIR_CACHE.with_borrow_mut(|slot| {
            let valid = slot
                .as_ref()
                .is_some_and(|c| c.len == text.len() && c.hash == hash);
            if !valid {
                let (total_chars, tags) = parse_tags(text);
                let mut stack: Vec<usize> = Vec::new();
                let mut pairs: Vec<(Range<usize>, Range<usize>)> = Vec::new();
                for (idx, tag) in tags.iter().enumerate() {
                    if tag.self_closing || (!tag.closing && is_void_tag(&tag.name)) {
                        continue;
                    }
                    if !tag.closing {
                        stack.push(idx);
                    } else if let Some(pos) = stack
                        .iter()
                        .rposition(|&open_i| tags[open_i].name == tag.name)
                    {
                        let open_i = stack[pos];
                        stack.truncate(pos);
                        pairs.push((tags[open_i].name_chars.clone(), tag.name_chars.clone()));
                    }
                }
                *slot = Some(CachedTagPairs {
                    len: text.len(),
                    hash,
                    total_chars,
                    pairs,
                });
            }
            let cached = slot.as_ref()?;
            for (open_r, close_r) in &cached.pairs {
                if (open_r.start..=open_r.end).contains(&caret) {
                    return Some(Self {
                        old_len: cached.total_chars,
                        edited: open_r.clone(),
                        partner: close_r.clone(),
                    });
                }
                if (close_r.start..=close_r.end).contains(&caret) {
                    return Some(Self {
                        old_len: cached.total_chars,
                        edited: close_r.clone(),
                        partner: open_r.clone(),
                    });
                }
            }
            None
        })
    }
}

/// If the user just typed `>` to finish an opening `<tag ...>`, returns the closing `</tag>`
/// string to insert immediately after `caret_char` while keeping `caret_char` unchanged.
pub fn auto_close_on_gt(text: &str, caret_char: usize) -> Option<String> {
    if caret_char == 0 {
        return None;
    }
    let byte_pos = char_to_byte(text, caret_char);
    let before = &text[..byte_pos];
    let after = &text[byte_pos..];
    if !before.ends_with('>') || before.ends_with("/>") || before.ends_with("-->") {
        return None;
    }
    let lt = before.rfind('<')?;
    let inside = &before[lt + 1..before.len() - 1];
    if inside.is_empty()
        || inside.starts_with('/')
        || inside.starts_with('!')
        || inside.starts_with('?')
    {
        return None;
    }
    // Ignore `<` inside an expression if another `>` appeared between `lt` and the end.
    if inside.contains('>') {
        return None;
    }
    let tag_name: String = inside
        .chars()
        .enumerate()
        .take_while(|(idx, c)| is_tag_name_char(*c, *idx == 0))
        .map(|(_, c)| c)
        .collect();
    if !is_valid_tag_name(&tag_name) || is_void_tag(&tag_name) {
        return None;
    }
    let close_tag = format!("</{tag_name}>");
    if after.trim_start().starts_with(&close_tag) {
        return None;
    }
    Some(close_tag)
}

/// Applies either auto-close `>` or linked `<tag>` ↔ `</tag>` rename to `text`, returning the
/// updated caret character position when a companion edit was applied.
pub fn apply_after_edit(
    text: &mut String,
    caret_char: usize,
    typed: &str,
    anchor: Option<&LinkedAnchor>,
) -> Option<usize> {
    if typed == ">"
        && let Some(closing) = auto_close_on_gt(text, caret_char)
    {
        let byte_at = char_to_byte(text, caret_char);
        text.insert_str(byte_at, &closing);
        return Some(caret_char);
    }

    let anchor = anchor?;
    let new_total = text.chars().count();
    let shift = |val: usize, add: usize, sub: usize| -> Option<usize> {
        val.checked_add(add)?.checked_sub(sub)
    };
    let new_end = shift(anchor.edited.end, new_total, anchor.old_len)?;
    if new_end < anchor.edited.start || new_end > new_total {
        return None;
    }
    let new_name: String = text
        .chars()
        .skip(anchor.edited.start)
        .take(new_end - anchor.edited.start)
        .collect();
    if !is_valid_tag_name(&new_name) {
        return None;
    }
    let (partner_start, partner_end) = if anchor.partner.start > anchor.edited.start {
        (
            shift(anchor.partner.start, new_total, anchor.old_len)?,
            shift(anchor.partner.end, new_total, anchor.old_len)?,
        )
    } else {
        (anchor.partner.start, anchor.partner.end)
    };
    if partner_end > new_total || partner_start > partner_end {
        return None;
    }
    let p_from = char_to_byte(text, partner_start);
    let p_to = char_to_byte(text, partner_end);
    if text.get(p_from..p_to) == Some(new_name.as_str()) {
        return None;
    }
    text.replace_range(p_from..p_to, &new_name);
    let updated_caret = if anchor.partner.start < anchor.edited.start {
        shift(
            caret_char,
            new_name.chars().count(),
            partner_end - partner_start,
        )
        .unwrap_or(caret_char)
    } else {
        caret_char
    };
    Some(updated_caret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_close_inserts_matching_closing_tag_and_skips_void_or_self_closing() {
        let mut html = "<section class=\"hero\">".to_owned();
        let caret = html.chars().count();
        let next = apply_after_edit(&mut html, caret, ">", None).unwrap();
        assert_eq!(html, "<section class=\"hero\"></section>");
        assert_eq!(next, caret);

        let mut void_tag = "<img src=\"a.png\">".to_owned();
        let v_caret = void_tag.chars().count();
        assert!(apply_after_edit(&mut void_tag, v_caret, ">", None).is_none());

        let mut self_closed = "<Card />".to_owned();
        let s_caret = self_closed.chars().count();
        assert!(apply_after_edit(&mut self_closed, s_caret, ">", None).is_none());
    }

    #[test]
    fn linked_tag_editing_renames_opening_and_closing_in_both_directions() {
        // Rename opening `<div` -> `<article`
        let before = "<div class=\"x\"><span>hi</span></div>";
        let anchor = LinkedAnchor::capture(before, Some(4)).unwrap();
        let mut edited = "<article class=\"x\"><span>hi</span></div>".to_owned();
        let new_caret = apply_after_edit(&mut edited, 8, "e", Some(&anchor)).unwrap();
        assert_eq!(edited, "<article class=\"x\"><span>hi</span></article>");
        assert_eq!(new_caret, 8);

        // Rename closing `</article>` -> `</main>`
        let close_caret = edited.rfind("article").unwrap() + 7;
        let anchor2 = LinkedAnchor::capture(&edited, Some(close_caret)).unwrap();
        let mut edited2 = "<article class=\"x\"><span>hi</span></main>".to_owned();
        let caret_in_close = edited2.rfind("main").unwrap() + 4;
        let shifted = apply_after_edit(&mut edited2, caret_in_close, "n", Some(&anchor2)).unwrap();
        assert_eq!(edited2, "<main class=\"x\"><span>hi</span></main>");
        assert_eq!(
            edited2
                .chars()
                .skip(shifted - 4)
                .take(4)
                .collect::<String>(),
            "main"
        );

        // Unchanged JSX/HTML buffers reuse cached tag pairs across repeated frames and caret moves.
        let large_jsx = "<div><span>item</span></div>\n".repeat(256);
        TAG_PARSE_COUNT.with(|c| c.set(0));
        for caret in 0..32 {
            let _ = LinkedAnchor::capture(&large_jsx, Some(caret));
        }
        assert_eq!(TAG_PARSE_COUNT.with(std::cell::Cell::get), 1);
    }
}
