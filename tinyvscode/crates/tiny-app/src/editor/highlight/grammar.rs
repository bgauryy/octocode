//! Grammars tinyeditor can offer as data-only plugins: the entries of `grammars.toml`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize as _;
use tiny_plugin::LanguageDecl;

use super::matches;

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
        parse_grammars(include_str!("../grammars.toml"))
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
            .find(|key| matches(path, key))
            .map(|key| (grammar, key.as_str()))
    })
}

pub(super) fn parse_grammars(text: &str) -> anyhow::Result<Vec<Grammar>> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        #[serde(rename = "language")]
        languages: Vec<toml::Table>,
    }
    let file: File = toml::from_str(text)?;
    file.languages
        .into_iter()
        .map(|mut table| {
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
            let language = LanguageDecl::deserialize(toml::Value::Table(table))
                .map_err(|err| anyhow::anyhow!("grammar `{name}`: {err}"))?;
            Ok(Grammar {
                name,
                title,
                language,
            })
        })
        .collect()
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
