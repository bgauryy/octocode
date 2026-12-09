//! Pure UI-free syntax tokenizer, plugin language [`Registry`], installable `grammars.toml`
//! catalog, and `.vsix` theme archive reader.

mod registry;
pub mod snippets;
pub mod structure;
mod table;
#[cfg(test)]
mod tests;
mod tokenize;
pub mod vsix;

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use tiny_plugin::LanguageDecl;

pub use registry::Registry;
pub use snippets::SnippetRegistry;
use table::LANGUAGES;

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
    pub brackets: Vec<(char, char)>,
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

    #[cfg(test)]
    pub(crate) fn keywords_sorted_and_unique(&self) -> bool {
        self.keywords.windows(2).all(|pair| pair[0] < pair[1])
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

/// The state at the start of every line of `text`, for dense equivalence tests.
#[cfg(any(test, feature = "test-support"))]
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

/// A grammar tinyeditor can offer for a language its built-in table lacks: an entry of
/// `grammars.toml`.
#[derive(Debug)]
pub struct Grammar {
    /// The plugin folder is `lang-<name>`.
    pub name: String,
    /// What the offer calls the language.
    pub title: String,
    pub language: LanguageDecl,
}

/// A TOML basic string: quoted, with quotes, backslashes and control characters escaped.
fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            '\r' => quoted.push_str("\\r"),
            c if c.is_control() => {
                // Writing to a `String` cannot fail.
                let _ = write!(quoted, "\\u{:04X}", u32::from(c));
            }
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// Every grammar of `grammars.toml`, read on first use.
pub fn grammars() -> &'static [Grammar] {
    static PARSED: OnceLock<Vec<Grammar>> = OnceLock::new();
    PARSED.get_or_init(|| {
        // The file is compiled in and its test reads it, so a failure here is a build defect.
        parse_grammars(include_str!("grammars.toml"))
            .expect("invariant: grammars.toml is compiled in and its test parses it")
    })
}

/// The grammar for a file by its whole name or extension, with the key that matched;
/// `None` when there is none.
pub fn grammar_for(path: &Path) -> Option<(&'static Grammar, &'static str)> {
    grammars().iter().find_map(|grammar| {
        grammar
            .language
            .extensions
            .iter()
            .find(|key| keys(path).any(|cand| cand.eq_ignore_ascii_case(key)))
            .map(|key| (grammar, key.as_str()))
    })
}

pub fn parse_grammars(text: &str) -> anyhow::Result<Vec<Grammar>> {
    let mut root: toml::Table = toml::from_str(text)?;
    let raw_langs = match root.remove("language") {
        Some(toml::Value::Array(items)) => items,
        None => Vec::new(),
        Some(_) => anyhow::bail!("`language` must be an array of tables"),
    };
    if let Some((extra, _)) = root.into_iter().next() {
        anyhow::bail!("unknown field `{extra}`, expected `language`");
    }
    raw_langs
        .into_iter()
        .map(|item| {
            let toml::Value::Table(mut table) = item else {
                anyhow::bail!("each `[[language]]` entry must be a table");
            };
            let mut take = |key: &str| match table.remove(key) {
                Some(toml::Value::String(value)) if !value.is_empty() => Ok(value),
                _ => Err(anyhow::anyhow!("a grammar has no `{key}`")),
            };
            let (name, title) = (take("name")?, take("title")?);
            if !name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                anyhow::bail!("grammar `{name}`: a name is lowercase letters, digits and `-`");
            }
            let json = grammar_toml_to_json(toml::Value::Table(table))
                .map_err(|err| anyhow::anyhow!("grammar `{name}`: {err}"))?;
            let language: LanguageDecl = serde_json::from_value(json)
                .map_err(|err| anyhow::anyhow!("grammar `{name}`: {err}"))?;
            Ok(Grammar {
                name,
                title,
                language,
            })
        })
        .collect()
}

fn grammar_toml_to_json(val: toml::Value) -> anyhow::Result<serde_json::Value> {
    Ok(match val {
        toml::Value::String(s) => serde_json::Value::String(s),
        toml::Value::Integer(n) => serde_json::Value::Number(n.into()),
        toml::Value::Float(f) => serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .ok_or_else(|| anyhow::anyhow!("non-finite float"))?,
        toml::Value::Boolean(b) => serde_json::Value::Bool(b),
        toml::Value::Datetime(dt) => serde_json::Value::String(dt.to_string()),
        toml::Value::Array(items) => serde_json::Value::Array(
            items
                .into_iter()
                .map(grammar_toml_to_json)
                .collect::<anyhow::Result<Vec<_>>>()?,
        ),
        toml::Value::Table(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k, grammar_toml_to_json(v)?);
            }
            serde_json::Value::Object(out)
        }
    })
}

impl Grammar {
    /// The plugin folder's name.
    pub fn plugin_name(&self) -> String {
        format!("lang-{}", self.name)
    }

    /// The `plugin.toml` of a data-only plugin that adds this grammar.
    /// Written by hand: the TOML serializer would add about 48 KB to the binary for this one
    /// small file. The round-trip test reads it back through the plugin loader.
    pub fn plugin_toml(&self) -> String {
        let language = &self.language;
        let words = |items: &[String]| {
            let quoted: Vec<String> = items.iter().map(|item| toml_string(item)).collect();
            format!("[{}]", quoted.join(", "))
        };
        let pair = |(open, close): &(String, String)| {
            format!("[{}, {}]", toml_string(open), toml_string(close))
        };
        let mut text = format!(
            "# {} highlighting, written by tinyeditor from its grammar list. Edit it freely;\n\
             # delete this folder to remove it.\n\
             name = {}\napi = {}\n\n[[language]]\nextensions = {}\n",
            self.title,
            toml_string(&self.plugin_name()),
            tiny_plugin::LANGUAGE_API,
            words(&language.extensions),
        );
        // Writing to a `String` cannot fail.
        if !language.line_comments.is_empty() {
            let _ = writeln!(text, "line_comments = {}", words(&language.line_comments));
        }
        if let Some(block) = &language.block_comment {
            let _ = writeln!(text, "block_comment = {}", pair(block));
        }
        if !language.quotes.is_empty() {
            let quotes: Vec<String> = language
                .quotes
                .iter()
                .map(|quote| toml_string(&quote.to_string()))
                .collect();
            let _ = writeln!(text, "quotes = [{}]", quotes.join(", "));
        }
        if language.short_single_quote {
            text += "short_single_quote = true\n";
        }
        if !language.long_strings.is_empty() {
            let pairs: Vec<String> = language.long_strings.iter().map(pair).collect();
            let _ = writeln!(text, "long_strings = [{}]", pairs.join(", "));
        }
        let brackets: Vec<_> = language
            .brackets
            .iter()
            .map(|(a, b)| pair(&(a.to_string(), b.to_string())))
            .collect();
        let _ = writeln!(text, "brackets = [{}]", brackets.join(", "));
        let _ = writeln!(text, "keywords = {}", words(&language.keywords));
        text
    }

    /// Writes the plugin folder into `plugins_dir` and returns it. Never replaces a
    /// `plugin.toml` that is already there: that one may be the user's.
    pub fn write_plugin(&self, plugins_dir: &Path) -> std::io::Result<PathBuf> {
        let dir = plugins_dir.join(self.plugin_name());
        std::fs::create_dir_all(&dir)?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join("plugin.toml"))?;
        file.write_all(self.plugin_toml().as_bytes())?;
        Ok(dir)
    }
}
