//! Languages that plugins declare, looked up before the built-in table.

use std::path::Path;
use std::sync::Arc;

use tiny_plugin::LanguageDecl;

use super::{Language, builtin_shared, keys, language};

/// The languages the loaded plugins declare, checked before the built-in table. The app
/// holds one and makes a new one when the plugins load; dropping it frees its languages, so
/// reloading plugins does not grow memory.
#[derive(Debug, Default)]
pub struct Registry {
    /// Each key (an extension or a whole file name) with its language; a key appears once.
    by_key: Vec<(String, Arc<Language>)>,
}

impl Registry {
    /// The registry of these declarations, in plugin load order: the first that names a key
    /// keeps it.
    pub fn new<'a>(declarations: impl IntoIterator<Item = &'a LanguageDecl>) -> Self {
        let mut by_key: Vec<(String, Arc<Language>)> = Vec::new();
        for declaration in declarations {
            let language = Arc::new(Language::from(declaration));
            for key in &declaration.extensions {
                if !by_key.iter().any(|(known, _)| known == key) {
                    by_key.push((key.clone(), Arc::clone(&language)));
                }
            }
        }
        Self { by_key }
    }

    /// The language of a file: a declared one by whole name or extension, then the built-in
    /// one.
    pub fn lookup(&self, path: &Path) -> Option<&Language> {
        keys(path)
            .find_map(|key| {
                self.by_key
                    .iter()
                    .find(|(known, _)| known.eq_ignore_ascii_case(key))
                    .map(|(_, language)| language.as_ref())
            })
            .or_else(|| language(path))
    }

    /// As [`Registry::lookup`], as a value a cache or another thread can keep.
    pub fn shared(&self, path: &Path) -> Option<Arc<Language>> {
        keys(path)
            .find_map(|key| {
                self.by_key
                    .iter()
                    .find(|(known, _)| known.eq_ignore_ascii_case(key))
                    .map(|(_, language)| Arc::clone(language))
            })
            .or_else(|| builtin_shared(path))
    }
}

impl From<&LanguageDecl> for Language {
    fn from(declaration: &LanguageDecl) -> Self {
        let mut keywords = declaration.keywords.clone();
        keywords.sort_unstable();
        keywords.dedup();
        Self {
            brackets: declaration.brackets.clone(),
            line_comments: declaration.line_comments.clone(),
            block_comment: declaration.block_comment.clone(),
            quotes: declaration.quotes.clone(),
            short_single_quote: declaration.short_single_quote,
            long_strings: declaration.long_strings.clone(),
            keywords,
        }
    }
}
