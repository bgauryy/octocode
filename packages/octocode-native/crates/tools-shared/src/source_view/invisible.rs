//! Characters a reader cannot see in text a read or search shows: bidi
//! controls that reorder what is displayed, zero-width characters and tag
//! characters that carry hidden text. The text stays byte-exact; one warning
//! names the kinds and where they are.
//!
//! Ordinary emoji are no warning: a ZWJ between pictographs, a variation
//! selector, a flag's tag sequence. Nor are the joiners a script needs, or a
//! byte order mark at the start of a file.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Locations listed per kind before the rest are counted.
const LISTED: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Bidi,
    ZeroWidth,
    Tag,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Bidi => "bidirectional controls",
            Self::ZeroWidth => "zero-width characters",
            Self::Tag => "tag characters",
        }
    }
}

/// The one warning for `rows`, each a file (when the rows come from several),
/// a 1-based source line and the text shown for it; `None` when the text is
/// clean. A row's text may span lines: pass each line on its own.
pub fn warning<'a>(
    rows: impl Iterator<Item = (Option<&'a str>, usize, &'a str)>,
) -> Option<String> {
    let mut found: BTreeMap<Kind, Vec<String>> = BTreeMap::new();
    for (file, line, text) in rows {
        // Every character this looks for starts with one of these bytes.
        if !text.bytes().any(|b| matches!(b, 0xE2 | 0xEF | 0xF3)) {
            continue;
        }
        for kind in scan(text, line == 1) {
            let place = file.map_or_else(|| line.to_string(), |file| format!("{file}:{line}"));
            let places = found.entry(kind).or_default();
            if places.last() != Some(&place) {
                places.push(place);
            }
        }
    }
    if found.is_empty() {
        return None;
    }
    let mut out = String::from("Hidden characters in the shown text (it is exact): ");
    for (index, (kind, places)) in found.iter().enumerate() {
        if index > 0 {
            out.push_str("; ");
        }
        let _ = write!(out, "{} at ", kind.name());
        out.push_str(&places[..places.len().min(LISTED)].join(", "));
        if places.len() > LISTED {
            let _ = write!(
                out,
                " and {} more ({} in all)",
                places.len() - LISTED,
                places.len()
            );
        }
    }
    out.push('.');
    Some(out)
}

/// The kinds of hidden character in one line's `text`.
fn scan(text: &str, first_line: bool) -> Vec<Kind> {
    let chars: Vec<char> = text.chars().collect();
    let mut kinds = Vec::new();
    let mut add = |kind| {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    };
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let prev = at.checked_sub(1).map(|i| chars[i]);
        let next = chars.get(at + 1).copied();
        match c {
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => add(Kind::Bidi),
            '\u{200B}' | '\u{2060}' => add(Kind::ZeroWidth),
            '\u{FEFF}' if !(first_line && at == 0) => add(Kind::ZeroWidth),
            '\u{200C}' | '\u{200D}' if !joins(c, prev, next) => add(Kind::ZeroWidth),
            '\u{1F3F4}' => {
                // A flag of a subdivision: the black flag, tag letters, cancel.
                let tags = chars[at + 1..]
                    .iter()
                    .take_while(|t| matches!(**t, '\u{E0061}'..='\u{E007A}'))
                    .count();
                if tags >= 2 && chars.get(at + 1 + tags) == Some(&'\u{E007F}') {
                    at += tags + 1;
                }
            }
            '\u{E0000}'..='\u{E007F}' => add(Kind::Tag),
            _ => {}
        }
        at += 1;
    }
    kinds
}

/// A joiner that does work: between pictographs, or next to a letter of a
/// script that is written with it.
fn joins(joiner: char, prev: Option<char>, next: Option<char>) -> bool {
    let emoji = |c: Option<char>| c.is_some_and(pictographic);
    (joiner == '\u{200D}' && emoji(prev) && emoji(next))
        || prev.is_some_and(needs_joiners)
        || next.is_some_and(needs_joiners)
}

fn pictographic(c: char) -> bool {
    matches!(c,
        '\u{1F000}'..='\u{1FAFF}' | '\u{2190}'..='\u{21FF}' | '\u{2300}'..='\u{23FF}'
        | '\u{2600}'..='\u{27BF}' | '\u{2B00}'..='\u{2BFF}' | '\u{FE0F}'
        | '\u{A9}' | '\u{AE}' | '\u{203C}' | '\u{2049}' | '\u{2122}' | '\u{2139}'
        | '\u{3030}' | '\u{303D}' | '\u{3297}' | '\u{3299}')
}

/// Scripts whose spelling uses ZWJ or ZWNJ: Indic, Myanmar, Khmer, Mongolian,
/// Arabic and its extensions.
fn needs_joiners(c: char) -> bool {
    matches!(c,
        '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' | '\u{08A0}'..='\u{08FF}'
        | '\u{0900}'..='\u{0DFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}'
        | '\u{1800}'..='\u{18AF}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}')
}

#[cfg(test)]
mod tests;
