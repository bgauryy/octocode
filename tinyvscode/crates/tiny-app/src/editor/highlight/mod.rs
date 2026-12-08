//! Syntax highlighting from a small tokenizer: comments, strings, numbers and keywords.
//!
//! A language is a row of data (comment markers, quotes, keywords) chosen by file extension;
//! there is no grammar. That is enough to make code readable at a glance and costs a few
//! kilobytes. A wrong guess only colors text wrongly; the text itself is never changed.
//!
//! Lines are tokenized one at a time. What carries over from one line to the next is a single
//! [`State`], so a view can draw any line once it knows the state at that line's start.
//!
//! Plugins add languages as data (`[[language]]`, interface 4): [`install`] a [`Registry`] of
//! them and [`language`] checks them before the built-in table. [`grammars`] lists the ones
//! tinyeditor can offer to add as such a plugin.

mod grammar;
mod registry;
mod table;
#[cfg(test)]
mod tests;
mod tokenize;

use std::path::Path;
use std::sync::{Arc, OnceLock};

use eframe::egui::text::LayoutJob;
use eframe::egui::{Color32, Context, FontId, Id, TextFormat, Ui};

use crate::look::theme::Theme;
pub use grammar::{grammar_for, grammars};
pub use registry::Registry;
use table::LANGUAGES;

/// The colors code is drawn in, taken from the theme's terminal palette so that every
/// theme, bundled or imported, has them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CodeColors {
    pub plain: Color32,
    pub comment: Color32,
    pub string: Color32,
    pub number: Color32,
    pub keyword: Color32,
    /// The palette's red, green, yellow, blue, magenta and cyan, for file icons.
    pub ansi: [Color32; 6],
}

impl CodeColors {
    pub fn of(theme: &Theme) -> Self {
        let ansi = |index: usize| {
            let color = theme.terminal.ansi[index];
            Color32::from_rgb(color.r, color.g, color.b)
        };
        Self {
            plain: theme.text,
            comment: theme.weak_text,
            string: ansi(2),
            number: ansi(3),
            keyword: ansi(5),
            ansi: [ansi(1), ansi(2), ansi(3), ansi(4), ansi(5), ansi(6)],
        }
    }

    fn of_kind(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Plain => self.plain,
            Kind::Comment => self.comment,
            Kind::Text => self.string,
            Kind::Number => self.number,
            Kind::Keyword => self.keyword,
        }
    }

    /// Makes the colors known to every view of this frame and the next ones.
    pub fn publish(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(Id::unique("code-colors"), self));
    }

    /// The colors last published; the dark theme's before the first frame.
    pub fn current(ui: &Ui) -> Self {
        ui.data(|data| data.get_temp(Id::unique("code-colors")))
            .unwrap_or_else(|| Self::of(&Theme::dark()))
    }
}

/// Appends one line of code to a layout job in its colors and returns the state at the
/// line's end. Without a language the line is plain.
pub fn append_line(
    job: &mut LayoutJob,
    language: Option<&Language>,
    line: &str,
    state: State,
    font: &FontId,
    colors: &CodeColors,
) -> State {
    let Some(language) = language else {
        job.append(line, 0.0, TextFormat::simple(font.clone(), colors.plain));
        return state;
    };
    let (spans, end) = language.line(line, state);
    for (range, kind) in spans {
        let format = TextFormat::simple(font.clone(), colors.of_kind(kind));
        job.append(&line[range], 0.0, format);
    }
    end
}

/// What a stretch of a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Comment,
    /// A string or character literal.
    Text,
    Number,
    Keyword,
}

/// Where a line starts: in code, inside a block comment, or inside a string that runs over
/// several lines (the index says which of the language's `long_strings` it is).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Code,
    BlockComment,
    LongString(usize),
}

/// A language: its comment markers, quotes and keywords.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    /// Markers that start a comment running to the end of the line.
    line_comments: Vec<String>,
    block_comment: Option<(String, String)>,
    /// Quote characters of strings that end on the line they start on.
    quotes: Vec<char>,
    /// A single quote starts a character literal only when it closes within a few
    /// characters; otherwise it is something else (a Rust lifetime, an apostrophe).
    short_single_quote: bool,
    /// Opening and closing delimiters of strings that may run over several lines.
    long_strings: Vec<(String, String)>,
    keywords: Vec<String>,
}

impl Language {
    /// The marker that comments out the rest of a line (`//`, `#`), if the language has one.
    pub fn line_comment(&self) -> Option<&str> {
        self.line_comments.first().map(String::as_str)
    }

    /// The quote characters of the language's one-line strings.
    pub fn quotes(&self) -> &[char] {
        &self.quotes
    }

    /// Whether a single quote can stand alone (a Rust lifetime), so it never closes itself.
    pub fn lone_single_quote(&self) -> bool {
        self.short_single_quote
    }

    /// The markers that open and close a block comment (`/*`, `*/`), if the language has them.
    pub fn block_comment(&self) -> Option<(&str, &str)> {
        self.block_comment
            .as_ref()
            .map(|(open, close)| (open.as_str(), close.as_str()))
    }
}

/// The built-in language of a file, by its extension; `None` for one that is drawn plain.
/// Views that also draw plugin languages ask a [`Registry`].
pub fn language(path: &Path) -> Option<&'static Language> {
    builtin(path).map(Arc::as_ref)
}

/// The built-in languages, made from [`LANGUAGES`] on first use.
fn builtins() -> &'static [Arc<Language>] {
    static MADE: OnceLock<Vec<Arc<Language>>> = OnceLock::new();
    MADE.get_or_init(|| {
        LANGUAGES
            .iter()
            .map(|(_, rules)| Arc::new(Language::from(rules)))
            .collect()
    })
}

/// As [`language`], as a value an editor or a background job can keep.
pub fn builtin_shared(path: &Path) -> Option<Arc<Language>> {
    builtin(path).cloned()
}

/// The built-in language of a file, by its extension.
fn builtin(path: &Path) -> Option<&'static Arc<Language>> {
    let extension = path.extension()?.to_str()?;
    let at = LANGUAGES
        .iter()
        .position(|(extensions, _)| extensions.iter().any(|e| e.eq_ignore_ascii_case(extension)))?;
    builtins().get(at)
}

/// The keys a plugin language or a grammar can match a file by, best first: its whole file
/// name and its extension, compared without case against the lowercase keys of the
/// declarations. A whole name covers files with no telling extension (`Dockerfile`,
/// `CMakeLists.txt`). Nothing is allocated: views look languages up as they draw.
fn keys(path: &Path) -> impl Iterator<Item = &str> {
    let name = path.file_name().and_then(|name| name.to_str());
    let extension = path.extension().and_then(|extension| extension.to_str());
    name.into_iter().chain(extension)
}

/// Whether one of the keys of `path` is `key`.
fn matches(path: &Path, key: &str) -> bool {
    keys(path).any(|candidate| candidate.eq_ignore_ascii_case(key))
}

/// The state at the start of every line of `text`, for dense equivalence tests.
#[cfg(test)]
pub fn line_states(language: &Language, text: &str) -> Vec<State> {
    let mut state = State::Code;
    text.lines()
        .map(|line| {
            let at_start = state;
            state = language.line(line, state).1;
            at_start
        })
        .collect()
}
