//! The entries of interface 4 that are data: `[[language]]` and `[[server]]`. The app reads
//! them without running the plugin's module.
//!
//! Each is checked while the manifest is deserialized, so a malformed entry fails with the
//! line and column of its table, as other manifest errors do.

use serde::Deserialize;

/// A `[[language]]` entry: how to highlight files with its extensions. The same fields as the
/// app's built-in languages, owned.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "LanguageEntry")]
pub struct LanguageDecl {
    /// Lowercase, without the dot; at least one.
    pub extensions: Vec<String>,
    /// Markers that start a comment running to the end of the line.
    pub line_comments: Vec<String>,
    pub block_comment: Option<(String, String)>,
    /// Quote characters of strings that end on the line they start on.
    pub quotes: Vec<char>,
    /// A single quote starts a character literal only when it closes within a few
    /// characters; otherwise it is something else (a Rust lifetime, an apostrophe).
    pub short_single_quote: bool,
    /// Opening and closing delimiters of strings that may run over several lines.
    pub long_strings: Vec<(String, String)>,
    pub keywords: Vec<String>,
    /// Structural delimiter pairs used by selection and folding.
    pub brackets: Vec<(char, char)>,
}

/// A `[[language]]` entry as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageEntry {
    extensions: Vec<String>,
    #[serde(default)]
    line_comments: Vec<String>,
    block_comment: Option<(String, String)>,
    #[serde(default)]
    quotes: Vec<char>,
    #[serde(default)]
    short_single_quote: bool,
    #[serde(default)]
    long_strings: Vec<(String, String)>,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default = "default_brackets")]
    brackets: Vec<(char, char)>,
}

/// `Ok` when `extension` is a lowercase extension without the dot.
fn check_extension(extension: &str) -> Result<(), String> {
    if extension.is_empty()
        || extension.starts_with('.')
        || extension.chars().any(char::is_whitespace)
        || extension != extension.to_lowercase()
    {
        return Err(format!(
            "`{extension}` is not a lowercase extension without a dot"
        ));
    }
    Ok(())
}

fn check_words(field: &str, words: &[String]) -> Result<(), String> {
    match words.iter().find(|word| word.trim().is_empty()) {
        Some(_) => Err(format!("`{field}` has an empty entry")),
        None => Ok(()),
    }
}

fn check_pairs(field: &str, pairs: &[(String, String)]) -> Result<(), String> {
    match pairs
        .iter()
        .find(|(open, close)| open.is_empty() || close.is_empty())
    {
        Some(_) => Err(format!("`{field}` has an empty delimiter")),
        None => Ok(()),
    }
}

pub fn default_brackets() -> Vec<(char, char)> {
    vec![('(', ')'), ('[', ']'), ('{', '}')]
}

impl TryFrom<LanguageEntry> for LanguageDecl {
    type Error = String;

    fn try_from(entry: LanguageEntry) -> Result<Self, String> {
        let context = |err: String| format!("`[[language]]`: {err}");
        if entry.extensions.is_empty() {
            return Err(context("`extensions` is empty".to_owned()));
        }
        for extension in &entry.extensions {
            check_extension(extension).map_err(context)?;
        }
        check_words("line_comments", &entry.line_comments).map_err(context)?;
        check_words("keywords", &entry.keywords).map_err(context)?;
        check_pairs("block_comment", entry.block_comment.as_slice()).map_err(context)?;
        check_pairs("long_strings", &entry.long_strings).map_err(context)?;
        if let Some(quote) = entry.quotes.iter().find(|quote| quote.is_whitespace()) {
            return Err(context(format!("{quote:?} is not a quote character")));
        }
        let mut delimiters = std::collections::HashSet::new();
        for &(open, close) in &entry.brackets {
            if open.is_whitespace()
                || close.is_whitespace()
                || open.is_control()
                || close.is_control()
                || !delimiters.insert(open)
                || !delimiters.insert(close)
            {
                return Err(context(
                    "`brackets` requires distinct, non-whitespace delimiters".into(),
                ));
            }
        }
        Ok(Self {
            brackets: entry.brackets,
            extensions: entry.extensions,
            line_comments: entry.line_comments,
            block_comment: entry.block_comment,
            quotes: entry.quotes,
            short_single_quote: entry.short_single_quote,
            long_strings: entry.long_strings,
            keywords: entry.keywords,
        })
    }
}

/// A `[[server]]` entry: a language server in the shape of the app's server catalog. Only the
/// fields every server needs are checked here; the app checks the whole table with the
/// catalog's parser, which this crate does not depend on.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "toml::Table")]
pub struct ServerDecl {
    pub name: String,
    /// The extensions it serves: lowercase, without the dot; at least one.
    pub languages: Vec<String>,
    /// The stdio launch line: the program, then its arguments, separated by spaces.
    pub command: String,
    /// The whole table as written, `name`, `languages` and `command` included.
    pub table: toml::Table,
}

impl TryFrom<toml::Table> for ServerDecl {
    type Error = String;

    fn try_from(table: toml::Table) -> Result<Self, String> {
        let text = |key: &str| match table.get(key) {
            Some(toml::Value::String(text)) if !text.trim().is_empty() => Ok(text.clone()),
            Some(toml::Value::String(_)) => Err(format!("`[[server]]`: `{key}` is empty")),
            Some(_) => Err(format!("`[[server]]`: `{key}` is not a string")),
            None => Err(format!("`[[server]]`: missing `{key}`")),
        };
        let name = text("name")?;
        let command = text("command")?;
        let context = |err: String| format!("`[[server]]` {name}: {err}");
        let languages = match table.get("languages") {
            Some(toml::Value::Array(items)) => items
                .iter()
                .map(|item| match item {
                    toml::Value::String(key) => {
                        check_extension(key).map(|()| key.clone()).map_err(context)
                    }
                    _ => Err(context(
                        "`languages` holds a value that is not a string".to_owned(),
                    )),
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err(context("`languages` is not an array".to_owned())),
            None => return Err(context("missing `languages`".to_owned())),
        };
        if languages.is_empty() {
            return Err(context("`languages` is empty".to_owned()));
        }
        Ok(Self {
            name,
            languages,
            command,
            table,
        })
    }
}

const MAX_SNIPPET_PREFIX_BYTES: usize = 48;
const MAX_SNIPPET_BODY_BYTES: usize = 16_384;

/// A declarative `[[snippet]]` entry in a `manifest_version = 1` plugin (`0 B` Wasm overhead).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "SnippetEntry")]
pub struct SnippetDecl {
    /// Lowercase file extensions without dot, or `["*"]` for global scope.
    pub extensions: Vec<String>,
    /// Trigger word (`1..=48` non-whitespace bytes).
    pub prefix: String,
    /// LSP snippet body (`$1`, `${1:default}`, `$0`, `$TM_FILENAME_BASE`, …).
    pub body: String,
    /// Optional single-line description displayed beside the trigger in completions.
    pub description: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SnippetEntry {
    extensions: Vec<String>,
    prefix: String,
    body: String,
    #[serde(default)]
    description: Option<String>,
}

impl TryFrom<SnippetEntry> for SnippetDecl {
    type Error = String;

    fn try_from(entry: SnippetEntry) -> Result<Self, String> {
        let context = |err: String| format!("`[[snippet]]`: {err}");
        if entry.extensions.is_empty() {
            return Err(context("`extensions` is empty".to_owned()));
        }
        for ext in &entry.extensions {
            if ext != "*" {
                check_extension(ext).map_err(context)?;
            }
        }
        let prefix = entry.prefix.trim();
        if prefix.is_empty()
            || prefix.len() > MAX_SNIPPET_PREFIX_BYTES
            || prefix.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(context(
                "`prefix` must be 1..=48 non-whitespace characters".to_owned(),
            ));
        }
        if entry.body.is_empty() || entry.body.len() > MAX_SNIPPET_BODY_BYTES {
            return Err(context("`body` must be 1..=16384 bytes".to_owned()));
        }
        let description = entry
            .description
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty() && !d.chars().any(char::is_control));
        Ok(Self {
            extensions: entry.extensions,
            prefix: prefix.to_owned(),
            body: entry.body,
            description,
        })
    }
}

/// External Debug Adapter Protocol process. It never runs inside the Wasm sandbox.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "ServerDecl")]
pub struct AdapterDecl {
    pub name: String,
    pub languages: Vec<String>,
    pub command: String,
}
impl TryFrom<ServerDecl> for AdapterDecl {
    type Error = String;
    fn try_from(server: ServerDecl) -> Result<Self, String> {
        if server
            .table
            .keys()
            .any(|key| !matches!(key.as_str(), "name" | "languages" | "command"))
        {
            return Err("`[[adapter]]` accepts name, languages and command only".into());
        }
        Ok(Self {
            name: server.name,
            languages: server.languages,
            command: server.command,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_brackets_are_checked() {
        let parse = |pairs: &str| {
            serde_json::from_str::<LanguageDecl>(&format!(
                r#"{{"extensions":["x"],"brackets":{pairs}}}"#
            ))
        };
        assert!(parse(r#"[["«","»"]]"#).is_ok());
        assert!(parse(r#"[["x","x"]]"#).is_err());
        assert!(parse(r#"[["(",")"],["(","]"]]"#).is_err());
    }
    #[test]
    fn adapter_manifest_is_data_only() {
        let text = r#"
manifest_version = 1
id = "python-debug"
name = "Python Debug"
version = "1.0.0"
description = "External adapter"
[[adapter]]
name = "debugpy"
languages = ["py"]
command = "python3 -m debugpy.adapter"
"#;
        let manifest = crate::PluginManifest::parse_v1(text).unwrap();
        assert_eq!(manifest.adapters.len(), 1);
        assert!(manifest.module_entries().is_empty());
        assert!(crate::PluginManifest::parse_v1(&format!("{text}\n{text}")).is_err());
    }
}
