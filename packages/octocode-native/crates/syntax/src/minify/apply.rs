//! `view:"compact"`: code without comments and spare whitespace, each kept
//! line under its source number. Only a grammar can say where a language's
//! comments and strings are. When no grammar can do that safely, even
//! trailing spaces may be literal content, so return the source unchanged.

use super::data_lines::{self, Data};
use super::grammars::Spacing;
pub use super::layout::Comments;
use super::layout::{Indent, Region, lay_out};
use super::syntax;
use octocode_engine::text::extension_of;

/// Documents whose whitespace and `#` or `//` lines can all be content.
pub(crate) const STAYS_AS_IT_IS: &[&str] =
    &["md", "markdown", "mdx", "yaml", "yml", "toml", "json5"];

/// One line of a compact view. `text` keeps its line ending, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptLine {
    /// 1-based line of the source this text is from.
    pub line: usize,
    pub text: String,
}

/// Why a requested compact view kept its exact source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactFallback {
    /// No grammar for this file type in this build.
    NoGrammar,
    /// The grammar could not read most of the source.
    SyntaxErrors,
    /// The request was cancelled or ran out of time during the parse.
    Interrupted,
}

impl CompactFallback {
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::NoGrammar => "no-grammar",
            Self::SyntaxErrors => "syntax-errors",
            Self::Interrupted => "interrupted",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactView {
    pub lines: Vec<KeptLine>,
    pub fallback: Option<CompactFallback>,
    /// The source is a document that stays as it is: `lines` are its lines,
    /// byte for byte, so the view is no smaller by design, not by content.
    pub as_is: bool,
}

/// Why a compact read of a document that stays as it is serves its content
/// ([`CompactView::as_is`]), as the readers report it.
pub const AS_IS_REASON: &str = "as-is-format";

/// How a source is laid out: where its comments and literals are, as byte
/// offsets. It holds none of the source's text, so it can be kept for the
/// later pages of the same source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lexing(Layout);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Layout {
    AsIs,
    /// `.json` or `.jsonc`: no grammar, only leading and trailing spaces go.
    Data(Data),
    Fallback(CompactFallback),
    Grammar(Vec<Region>, Indent, Spacing),
}

impl Lexing {
    /// Visit rows in source order without retaining a copy of each line.
    /// The caller supplies the same whole source used for lexing. One lexing
    /// serves either `comments` choice: it holds where comments are, not
    /// what becomes of them.
    pub fn visit_lines(
        &self,
        content: &str,
        comments: Comments,
        mut emit: impl FnMut(usize, &str),
    ) {
        match &self.0 {
            Layout::AsIs | Layout::Fallback(_) => {
                for (index, line) in content.split_inclusive('\n').enumerate() {
                    emit(index + 1, line);
                }
            }
            Layout::Data(data) => data_lines::visit(content, *data, emit),
            Layout::Grammar(regions, indent, spacing) => {
                lay_out(content, regions, *indent, *spacing, comments, emit);
            }
        }
    }

    #[must_use]
    pub fn as_is(&self) -> bool {
        matches!(self.0, Layout::AsIs)
    }

    #[must_use]
    pub fn fallback(&self) -> Option<CompactFallback> {
        match self.0 {
            Layout::Fallback(reason) => Some(reason),
            _ => None,
        }
    }

    /// Whether a later page of the same source may reuse it: an interrupted
    /// parse is about that request only.
    #[must_use]
    pub fn reusable(&self) -> bool {
        self.0 != Layout::Fallback(CompactFallback::Interrupted)
    }

    /// The heap it holds, for a store's weight.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        match &self.0 {
            Layout::Grammar(regions, _, _) => std::mem::size_of_val(regions.as_slice()),
            _ => 0,
        }
    }
}

/// Find where `content`'s comments and literals are, `content` being a whole
/// source file at `file_path`. The parse ends when `stop` says its request is
/// over.
#[must_use]
pub fn lex(content: &str, file_path: &str, stop: &dyn Fn() -> bool) -> Lexing {
    let extension = extension_of(file_path, true, "txt");
    if let Some(data) = Data::of(&extension) {
        return Lexing(Layout::Data(data));
    }
    if STAYS_AS_IT_IS.contains(&extension.as_str()) {
        return Lexing(Layout::AsIs);
    }
    let grammar_ext = crate::grammar::grammar_extension(content, &extension);
    Lexing(match syntax::lex(content, grammar_ext, stop) {
        Ok(lexed) => Layout::Grammar(lexed.regions, lexed.indent, lexed.spacing),
        Err(reason) => Layout::Fallback(reason),
    })
}

/// The compact view of `content` as `lexing` (of this same text) lays it out.
#[must_use]
pub fn compact_view(content: &str, lexing: &Lexing) -> CompactView {
    let mut lines = Vec::new();
    lexing.visit_lines(content, Comments::Drop, |line, text| {
        lines.push(KeptLine {
            line,
            text: text.to_owned(),
        });
    });
    CompactView {
        lines,
        as_is: lexing.as_is(),
        fallback: lexing.fallback(),
    }
}

/// The compact view of `content`, a whole source file at `file_path`.
#[must_use]
pub fn apply_content_view_minification(content: &str, file_path: &str) -> CompactView {
    compact_view(content, &lex(content, file_path, &|| false))
}

/// Whether an outline or compact view might parse this source. Include
/// compact-only languages without initializing the parser on dense input.
#[must_use]
pub fn has_grammar(extension: &str) -> bool {
    super::grammars::has_grammar(extension)
}

#[cfg(test)]
pub(super) mod tests;
