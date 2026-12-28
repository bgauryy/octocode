//! Whether a matched line's first match is the name a declaration
//! introduces, which marks a row `declaration: true`: the keyword, modifier and statement word sets, and the
//! lexical walk over a line's words.

/// Words that introduce a declared name.
const DECLARATION_KEYWORDS: &[&[u8]] = &[
    b"fn",
    b"def",
    b"class",
    b"struct",
    b"enum",
    b"trait",
    b"impl",
    b"interface",
    b"type",
    b"typedef",
    b"const",
    b"let",
    b"var",
    b"val",
    b"func",
    b"function",
    b"module",
    b"mod",
    b"namespace",
    b"union",
    b"record",
    b"object",
    b"macro_rules!",
    b"#define",
];

/// The name a declaration head introduces as its last word: `fn merge`,
/// `pub(crate) fn merge`, `export default class Merge`, `let mut merge`,
/// `@Override public String merge`, a Go method `func (r *T) merge`. One walk
/// (`declares_at`) both marks a matched line `declaration` and reads a
/// search such as `pub fn merge` as a declaration, so the two agree. A head
/// written up to its signature's opening (`fn merge(`, `fn merge<T>`)
/// names the identifier its last word starts with. `None` for any other
/// text, a lone word among them.
pub fn declared_name(text: &str) -> Option<&str> {
    let head = text.trim_ascii();
    let (_, word) = head.rsplit_once(|c: char| c.is_ascii_whitespace())?;
    if !declares_at(head.as_bytes(), 0, head.len() - word.len()) {
        return None;
    }
    let first = word.chars().next()?;
    let end = word
        .char_indices()
        .skip(1)
        .find(|(_, c)| !crate::text::is_ident_char(*c))
        .map_or(word.len(), |(at, _)| at);
    word.get(..end.max(first.len_utf8()))
}

/// Whether `line` declares `name`: an occurrence of it there, as a whole
/// identifier, is the name a declaration introduces in code (the row flag a
/// search hit on it carries, `line_rank`), not a use, a comment or a
/// string. What a read takes to stand for a misremembered declaration head
/// (`fn apply(` for `pub(crate) fn apply<T>(`).
pub fn declares_name(line: &str, name: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(crate::text::is_ident_char);
    if name.is_empty() {
        return false;
    }
    let mut ranker = LineRank::new(line.as_bytes());
    line.match_indices(name).any(|(at, _)| {
        let (before, after) = (line.get(..at), line.get(at + name.len()..));
        !word(before.and_then(|text| text.chars().next_back()))
            && !word(after.and_then(|text| text.chars().next()))
            && ranker.rank(at) == DECLARATION_RANK
    })
}

/// Whether `line`, which opens the one declaration `name`, says by itself
/// which of its words that is: the word its head introduces
/// (`pub fn name(`, `class Name extends Base`), or the only identifier it
/// holds (`name() {`, `# A title`). `impl Trait for Name`, `typedef struct Tag
/// Name;` and `export { other as name }` spell the name beside another word
/// the declaration could be.
pub fn tells_name(line: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let indent = line.len() - line.trim_ascii_start().len();
    let introduced = introduced_at(line.as_bytes(), indent)
        .and_then(|(start, end)| line.get(start..end))
        .and_then(|word| {
            let end = word
                .find(|c: char| !crate::text::is_ident_char(c))
                .unwrap_or(word.len());
            word.get(..end)
        });
    introduced == Some(name)
        || line.split_once(name).is_some_and(|(before, after)| {
            !before.contains(crate::text::is_ident_char)
                && !after.contains(crate::text::is_ident_char)
        })
}

/// Words that may precede a declaration keyword, or its name (`let mut x`).
const DECLARATION_MODIFIERS: &[&[u8]] = &[
    b"pub",
    b"export",
    b"default",
    b"public",
    b"private",
    b"protected",
    b"internal",
    b"static",
    b"async",
    b"abstract",
    b"final",
    b"override",
    b"extern",
    b"unsafe",
    b"inline",
    b"virtual",
    b"open",
    b"sealed",
    b"data",
    b"declare",
    b"readonly",
    b"synchronized",
    b"native",
    b"transient",
    b"volatile",
    b"mut",
];

/// Whether the byte `first_match` falls on the name a declaration introduces:
/// `pub fn name`, `export default class Name`, `let mut name`, `#define NAME`,
/// a Go method `func (r *T) name`, or a C-family member led by modifiers and a
/// type (`public static <T> T name(`, `private final long name =`).
pub(crate) fn declares_at(line: &[u8], indent: usize, first_match: usize) -> bool {
    introduced_at(line, indent).is_some_and(|(start, end)| (start..end).contains(&first_match))
}

/// Where the name the declaration opening at `indent` introduces sits: the
/// word after a keyword, or the identifier opening the word after modifiers
/// and a type. `None` when the words there declare nothing.
fn introduced_at(line: &[u8], indent: usize) -> Option<(usize, usize)> {
    let words = Words { line, at: indent };
    let mut lead = Lead::Start;
    // `<K, V>` type parameters and `(r *T)` receivers span several words.
    let mut group: Option<u8> = None;
    for (start, end) in words.take(10) {
        let word = &line[start..end];
        if let Some(close) = group {
            if word.ends_with(&[close]) {
                group = None;
            }
            continue;
        }
        match lead {
            Lead::Keyword { .. } if word == b"mut" => {}
            Lead::Keyword { func: true } if word.starts_with(b"(") => {
                group = (!word.ends_with(b")")).then_some(b')');
            }
            Lead::Keyword { .. } => return Some((start, end)),
            Lead::Typed => return Some((start, start + ident_len(word))),
            Lead::Start | Lead::Modified => {
                // `pub(crate)` and `pub(super)` are the `pub` modifier.
                let bare = word.split(|byte| *byte == b'(').next().unwrap_or(word);
                if DECLARATION_KEYWORDS.contains(&word) {
                    lead = Lead::Keyword {
                        func: word == b"func",
                    };
                } else if DECLARATION_MODIFIERS.contains(&bare) || is_annotation(word) {
                    lead = Lead::Modified;
                } else if lead == Lead::Start {
                    return None;
                } else if word.starts_with(b"<") {
                    group = (!word.ends_with(b">")).then_some(b'>');
                } else if ident_len(word) == 0 || STATEMENT_WORDS.contains(&bare) {
                    return None;
                } else if names_here(line, start, word) {
                    return Some((start, start + ident_len(word)));
                } else {
                    lead = Lead::Typed;
                }
            }
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lead {
    /// No word yet.
    Start,
    /// Only modifiers and annotations so far: a type or a name follows.
    Modified,
    /// A declaration keyword: the next word is the name (after a Go
    /// method's receiver when the keyword is `func`).
    Keyword { func: bool },
    /// Modifiers and a type: the next word is the name.
    Typed,
}

/// Words that open a statement rather than name a type after modifiers
/// (`pub use x;`, `export default new X()`).
const STATEMENT_WORDS: &[&[u8]] = &[
    b"use",
    b"import",
    b"return",
    b"new",
    b"await",
    b"throw",
    b"yield",
    b"extends",
    b"implements",
    b"in",
    b"of",
    b"as",
    b"is",
];

/// `@Override`, `@Nullable`, `@Component(...)`.
fn is_annotation(word: &[u8]) -> bool {
    word.len() > 1 && word[0] == b'@' && (word[1].is_ascii_alphabetic() || word[1] == b'_')
}

/// Length of the identifier prefix of `word` (`name` in `name(`, `name;`).
fn ident_len(word: &[u8]) -> usize {
    if word.first().is_none_or(u8::is_ascii_digit) {
        return 0;
    }
    word.iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$'))
        .count()
}

/// Whether the identifier opening `word` (at `start`) is itself the declared
/// name rather than a type: a parameter list, initializer, type annotation, or
/// terminator follows it (`name(`, `name =`, `name:`, `name;`, `name,`).
fn names_here(line: &[u8], start: usize, word: &[u8]) -> bool {
    let after = start + ident_len(word);
    let next = line[after..]
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .map(|offset| after + offset);
    match next.map(|at| (line[at], line.get(at + 1).copied())) {
        Some((b'=', Some(b'=' | b'>'))) => false,
        Some((b'(' | b'=' | b':' | b';' | b',', _)) => true,
        _ => false,
    }
}

/// Whitespace-separated `(start, end)` word spans from `at`.
struct Words<'a> {
    line: &'a [u8],
    at: usize,
}

impl Iterator for Words<'_> {
    type Item = (usize, usize);

    fn next(&mut self) -> Option<Self::Item> {
        let line = self.line;
        let start = self.at
            + line[self.at..]
                .iter()
                .take_while(|byte| byte.is_ascii_whitespace())
                .count();
        let end = start
            + line[start..]
                .iter()
                .take_while(|byte| !byte.is_ascii_whitespace())
                .count();
        #[cfg(test)]
        count_stepped(end - self.at);
        self.at = end;
        (end > start).then_some((start, end))
    }
}

use crate::types::DECLARATION_RANK;

#[cfg(test)]
thread_local! {
    /// Bytes of line text this thread's declaration checks stepped over (tests).
    static STEPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn count_stepped(bytes: usize) {
    STEPPED.with(|stepped| stepped.set(stepped.get() + bytes));
}

/// Bytes of line text this thread's declaration checks have stepped over.
#[cfg(test)]
pub(in crate::search) fn stepped() -> usize {
    STEPPED.with(std::cell::Cell::get)
}

/// State of the one declaration span a line introduces, carried across hits so
/// `k` windows on a line cost `O(line + k)` rather than `O(line · k)`.
struct DeclaredSpan {
    span: std::ops::Range<usize>,
    cursor: usize,
    quote: Option<u8>,
}

/// Resolves whether hits on one line land on the name its declaration
/// introduces, reading the line's head once and advancing quote/comment state
/// monotonically only when a hit falls inside the introduced word.
pub(crate) struct LineRank<'a> {
    line: &'a [u8],
    indent: usize,
    declared: Option<DeclaredSpan>,
}

impl<'a> LineRank<'a> {
    pub(crate) fn new(line: &'a [u8]) -> Self {
        let indent = line
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count();
        #[cfg(test)]
        count_stepped(indent);
        let declared = if starts_comment(&line[indent..]) {
            None
        } else {
            introduced_at(line, indent).and_then(|(start, end)| {
                let (cursor, quote, commented) =
                    advance_string_or_comment(line, indent, start, None);
                (!commented).then_some(DeclaredSpan {
                    span: start..end,
                    cursor,
                    quote,
                })
            })
        };
        Self {
            line,
            indent,
            declared,
        }
    }

    pub(crate) fn rank(&mut self, first_match: usize) -> u32 {
        let first_match = first_match.min(self.line.len());
        let Some(decl) = &mut self.declared else {
            return 0;
        };
        if !decl.span.contains(&first_match) {
            return 0;
        }
        let (from, start_quote) = if first_match >= decl.cursor {
            (decl.cursor, decl.quote)
        } else {
            (self.indent, None)
        };
        let (cursor, quote, commented) =
            advance_string_or_comment(self.line, from, first_match, start_quote);
        if commented {
            self.declared = None;
            return 0;
        }
        decl.cursor = cursor;
        decl.quote = quote;
        if quote.is_some() { 0 } else { DECLARATION_RANK }
    }
}

/// Class of one matched line: [`DECLARATION_RANK`] when its first match
/// (starting at byte `first_match`) is the name a declaration introduces
/// in code, `0` otherwise, including inside a comment or a string literal.
/// Only the row's `declaration` flag reads it; nothing orders by it.
pub(crate) fn line_rank(line: &[u8], first_match: usize) -> u32 {
    LineRank::new(line).rank(first_match)
}

fn starts_comment(text: &[u8]) -> bool {
    let next_is_blank = |at: usize| text.get(at).is_none_or(u8::is_ascii_whitespace);
    text.starts_with(b"//")
        || text.starts_with(b"/*")
        || text.starts_with(b"<!--")
        || (text.starts_with(b"*") && (next_is_blank(1) || text.get(1) == Some(&b'/')))
        || (text.starts_with(b"#") && (next_is_blank(1) || text.get(1) == Some(&b'#')))
        || (text.starts_with(b"--") && next_is_blank(2))
}

/// Advances quote (`"` / `` ` ``) and line/block comment (`//` / `/*`) state
/// from `start` up to `end`, returning `(next_cursor, quote, saw_comment)`.
/// Single quotes are not tracked: they are Rust lifetimes and char literals as
/// often as strings.
fn advance_string_or_comment(
    line: &[u8],
    start: usize,
    end: usize,
    mut quote: Option<u8>,
) -> (usize, Option<u8>, bool) {
    let mut at = start;
    while at < end {
        let byte = line[at];
        match quote {
            Some(_) if byte == b'\\' => at += 1,
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'`' => quote = Some(byte),
            None if byte == b'/' && matches!(line.get(at + 1), Some(b'/' | b'*')) => {
                #[cfg(test)]
                count_stepped(at + 1 - start);
                return (at, quote, true);
            }
            None => {}
        }
        at += 1;
    }
    #[cfg(test)]
    count_stepped(at.saturating_sub(start));
    (at, quote, false)
}

#[cfg(test)]
mod tests;
