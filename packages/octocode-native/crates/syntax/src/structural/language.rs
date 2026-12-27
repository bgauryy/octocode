use std::borrow::Cow;

use tree_sitter::Language;

use crate::signatures::languages::{LanguageEntry, PatternExpando};

/// Name of the synthetic class (C#) or function (C family) a pattern is
/// parsed inside when it needs member or statement context. Real code
/// essentially never declares this name, so `effective_pattern_root` can
/// unwrap the wrapper by name without swallowing a user's own declaration.
pub(super) const WRAP_MARKER: &str = "__OctoWrap";

/// `statement` as the sole statement of the synthetic C-family function.
pub(super) fn wrap_in_function_body(statement: &str) -> String {
    format!("void {WRAP_MARKER}(void) {{ {statement} }}")
}

/// `member` as the sole member of the synthetic class.
pub(super) fn wrap_in_class_body(member: &str) -> String {
    format!("class {WRAP_MARKER} {{ {member} }}")
}

/// Stand-in identifier sigil substituted for `$`-sigil metavars so the
/// selected Tree-sitter grammar accepts the pattern as valid source.
#[derive(Clone, Copy)]
pub(super) struct Expando(PatternExpando);

impl Expando {
    pub(super) fn matches_leading(self, c: char) -> bool {
        match self.0 {
            PatternExpando::Char(ch) => c == ch,
            PatternExpando::Prefix { .. } => false,
        }
    }

    pub(super) fn starts_with_sigil(self, text: &str) -> bool {
        match self.0 {
            PatternExpando::Char(ch) => text.starts_with(ch),
            PatternExpando::Prefix { single, multi } => {
                text.starts_with(multi) || text.starts_with(single)
            }
        }
    }

    /// The text before and after the first `$$$` of `text`, spelled with this
    /// sigil.
    pub(super) fn split_multi(self, text: &str) -> Option<(&str, &str)> {
        match self.0 {
            PatternExpando::Char(ch) => {
                let sigil = ch.to_string().repeat(3);
                text.split_once(&sigil)
            }
            PatternExpando::Prefix { multi, .. } => text.split_once(multi),
        }
    }

    /// Append a `$$$` spelled with this sigil.
    pub(super) fn push_multi(self, out: &mut String) {
        match self.0 {
            PatternExpando::Char(ch) => out.extend(std::iter::repeat_n(ch, 3)),
            PatternExpando::Prefix { multi, .. } => out.push_str(multi),
        }
    }

    /// Append a single `$` spelled with this sigil.
    fn push_single(self, out: &mut String) {
        match self.0 {
            PatternExpando::Char(ch) => out.push(ch),
            PatternExpando::Prefix { single, .. } => out.push_str(single),
        }
    }

    /// `text` with this sigil spelled `$` again, as the caller wrote it.
    pub(super) fn restore(self, text: &str) -> String {
        match self.0 {
            PatternExpando::Char(ch) => text.replace(ch, "$"),
            PatternExpando::Prefix { single, multi } => {
                text.replace(multi, "$$$").replace(single, "$")
            }
        }
    }

    /// Strip this expando's prefix from `text`, returning `(is_multi, rest)`.
    pub(super) fn strip(self, text: &str) -> Option<(bool, &str)> {
        match self.0 {
            PatternExpando::Char(ch) => {
                let leading = text.chars().next()?;
                if leading != ch {
                    return None;
                }
                let count = text.chars().take_while(|c| *c == ch).count();
                let rest = text.get(count * ch.len_utf8()..)?;
                match count {
                    1 => Some((false, rest)),
                    3 => Some((true, rest)),
                    _ => None,
                }
            }
            PatternExpando::Prefix { single, multi } => {
                if let Some(rest) = text.strip_prefix(multi) {
                    Some((true, rest))
                } else {
                    text.strip_prefix(single).map(|rest| (false, rest))
                }
            }
        }
    }
}

/// Shared tree-sitter wrapper with grammar-specific identifier substitutions
/// and parsing contexts for patterns that are not complete source documents.
#[derive(Clone)]
pub(super) struct AgLanguage {
    ts: Language,
    expando: Expando,
    /// C# has no top-level method/member syntax: a modifier like `public` is
    /// only valid inside a `class`/`struct`/`interface` body, so a bare
    /// pattern like `public int $NAME(...) { ... }` parsed standalone lands
    /// on the wrong top-level construct (`global_statement` /
    /// `local_function_statement`, a C# 9+ top-level-statements artifact —
    /// never a real candidate kind for a class method) instead of
    /// `method_declaration`. Wrapping in a throwaway class gives the parser
    /// real member context. `true` for `.cs` only.
    class_wrap: bool,
    /// A C-family grammar (C, C++, CUDA). Its statements are only valid
    /// inside a function body. At top level the grammars reject some outright
    /// and reshape others through error recovery: a CUDA launch
    /// `k<<<g, b>>>(x);` becomes a `parameter_pack_expansion` with a MISSING
    /// `...`, which matches no real launch. A pattern that does not parse
    /// cleanly alone is reparsed as the sole statement of a synthetic
    /// function. Its `#define` bodies are re-parsed as source too (see
    /// `macro_bodies`).
    c_family: bool,
    /// Optional terminator context for fragments whose grammar otherwise treats
    /// a bare call/declaration as an error or a selector. The compiler accepts
    /// the contextual parse only when it produces this exact node kind.
    terminated_fragment_kind: Option<&'static str>,
    single_quote_strings: bool,
}

impl AgLanguage {
    pub(super) fn new(entry: &LanguageEntry) -> Self {
        Self {
            ts: entry.language.clone(),
            expando: Expando(entry.pattern_syntax.expando),
            class_wrap: entry.pattern_syntax.member_context,
            c_family: entry.pattern_syntax.function_context,
            terminated_fragment_kind: entry.pattern_syntax.terminated_fragment_kind,
            single_quote_strings: entry.pattern_syntax.single_quote_strings,
        }
    }

    pub(super) fn tree_sitter_language(&self) -> Language {
        self.ts.clone()
    }

    pub(super) fn expando(&self) -> Expando {
        self.expando
    }

    /// Whether patterns are first parsed inside a synthetic class body.
    pub(super) fn class_wraps(&self) -> bool {
        self.class_wrap
    }

    /// Whether this is a C-family grammar (see `c_family`).
    pub(super) fn is_c_family(&self) -> bool {
        self.c_family
    }

    pub(super) fn terminated_fragment_kind(&self) -> Option<&'static str> {
        self.terminated_fragment_kind
    }

    pub(super) fn preprocess_metavariables<'query>(&self, query: &'query str) -> Cow<'query, str> {
        pre_process_pattern(self.expando, query, self.single_quote_strings)
    }

    pub(super) fn preprocess_pattern<'query>(&self, query: &'query str) -> Cow<'query, str> {
        match self.preprocess_metavariables(query) {
            Cow::Borrowed(text) => self.wrap_class(text),
            Cow::Owned(text) => Cow::Owned(self.wrap_class(&text).into_owned()),
        }
    }

    /// `text` inside the synthetic class, when this grammar parses patterns
    /// in one (see `class_wrap`).
    fn wrap_class<'text>(&self, text: &'text str) -> Cow<'text, str> {
        if self.class_wrap {
            Cow::Owned(wrap_in_class_body(text))
        } else {
            Cow::Borrowed(text)
        }
    }
}

/// Rewrites the `$` sigil of capturing/anonymous-multiple metavars (`$UPPER`,
/// `$_`, `$$$`, `$$$UPPER`) to the language's expando representation. Literal
/// `$` inside quoted strings (`"..."`, and `'...'` when `single_quote_strings`
/// holds) and non-metavariable runs (`$$X`, `$$$$X`, `$lower`) stay untouched.
fn pre_process_pattern(expando: Expando, query: &str, single_quote_strings: bool) -> Cow<'_, str> {
    if matches!(expando.0, PatternExpando::Char('$')) {
        return Cow::Borrowed(query);
    }
    let mut ret = String::with_capacity(query.len());
    let mut chars = query.chars().peekable();
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if let Some(quote) = in_quote {
            ret.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                in_quote = None;
            }
            continue;
        }
        if c == '"' || (single_quote_strings && c == '\'') {
            in_quote = Some(c);
            ret.push(c);
            continue;
        }
        if c != '$' {
            ret.push(c);
            continue;
        }
        let mut dollar_count = 1usize;
        while chars.peek() == Some(&'$') {
            chars.next();
            dollar_count += 1;
        }
        let next = chars.peek().copied();
        let next_is_upper_or_underscore = next.is_some_and(|ch| matches!(ch, 'A'..='Z' | '_'));
        if dollar_count == 1 && next_is_upper_or_underscore {
            expando.push_single(&mut ret);
        } else if dollar_count == 3 {
            expando.push_multi(&mut ret);
        } else {
            ret.extend(std::iter::repeat_n('$', dollar_count));
        }
    }
    Cow::Owned(ret)
}
