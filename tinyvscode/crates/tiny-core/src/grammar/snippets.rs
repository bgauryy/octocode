//! Declarative `[[snippet]]` registry built from enabled plugins (`0 B` Wasm memory).

use std::path::Path;
use std::sync::Arc;

use tiny_lsp::features::strip_snippet;
use tiny_lsp::{Completion, Insert};
use tiny_plugin::SnippetDecl;

use super::keys;

#[derive(Debug)]
struct CompiledSnippet {
    prefix: String,
    body: String,
    description: Option<String>,
}

/// Scoped and global `[[snippet]]` declarations from loaded plugins, rebuilt on plugin reload.
#[derive(Debug, Default)]
pub struct SnippetRegistry {
    by_ext: Vec<(String, Vec<Arc<CompiledSnippet>>)>,
    global: Vec<Arc<CompiledSnippet>>,
}

impl SnippetRegistry {
    pub fn new<'a>(declarations: impl IntoIterator<Item = &'a SnippetDecl>) -> Self {
        let mut by_ext: Vec<(String, Vec<Arc<CompiledSnippet>>)> = Vec::new();
        let mut global = Vec::new();
        for decl in declarations {
            let compiled = Arc::new(CompiledSnippet {
                prefix: decl.prefix.clone(),
                body: decl.body.clone(),
                description: decl.description.clone(),
            });
            for ext in &decl.extensions {
                if ext == "*" {
                    if !global
                        .iter()
                        .any(|s: &Arc<CompiledSnippet>| s.prefix == compiled.prefix)
                    {
                        global.push(Arc::clone(&compiled));
                    }
                    continue;
                }
                if let Some((_, bucket)) =
                    by_ext.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(ext))
                {
                    if !bucket.iter().any(|s| s.prefix == compiled.prefix) {
                        bucket.push(Arc::clone(&compiled));
                    }
                } else {
                    by_ext.push((ext.to_ascii_lowercase(), vec![Arc::clone(&compiled)]));
                }
            }
        }
        Self { by_ext, global }
    }

    pub fn is_empty(&self) -> bool {
        self.by_ext.is_empty() && self.global.is_empty()
    }

    /// Expands all snippets scoped to `path` (plus `"*"` globals) into `tiny_lsp::Completion` items.
    pub fn completions_for(&self, path: &Path, fence_tag: &str) -> Vec<Completion> {
        if self.is_empty() {
            return Vec::new();
        }
        let mut matched: Vec<&Arc<CompiledSnippet>> = Vec::new();
        for key in keys(path) {
            if let Some((_, list)) = self
                .by_ext
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
            {
                for s in list {
                    if !matched.iter().any(|m| m.prefix == s.prefix) {
                        matched.push(s);
                    }
                }
            }
        }
        for s in &self.global {
            if !matched.iter().any(|m| m.prefix == s.prefix) {
                matched.push(s);
            }
        }
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let file_stem = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or_default();

        matched
            .into_iter()
            .map(|snip| expand_completion(snip, file_name, file_stem, fence_tag))
            .collect()
    }
}

fn expand_completion(
    snip: &CompiledSnippet,
    file_name: &str,
    file_stem: &str,
    fence_tag: &str,
) -> Completion {
    let substituted = substitute_file_vars(&snip.body, file_name, file_stem);
    let (plain, caret) = strip_snippet(&substituted);
    let mut item = Completion::new(snip.prefix.clone());
    item.kind = Some(15);
    item.detail = Some(
        snip.description
            .clone()
            .unwrap_or_else(|| "snippet".to_owned()),
    );
    item.documentation = Some(format!(
        "```{fence_tag}\n{}\n```",
        plain.trim_end_matches('\n')
    ));
    item.insert = Insert::Text(plain);
    item.caret = caret;
    item
}

fn substitute_file_vars(body: &str, file_name: &str, file_stem: &str) -> String {
    if !body.contains("TM_FILENAME") {
        return body.to_owned();
    }
    body.replace("${TM_FILENAME_BASE}", file_stem)
        .replace("$TM_FILENAME_BASE", file_stem)
        .replace("${TM_FILENAME}", file_name)
        .replace("$TM_FILENAME", file_name)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use tiny_lsp::Insert;
    use tiny_plugin::PluginManifest;

    use super::*;

    #[test]
    fn manifest_v1_snippets_expand_tabstops_and_file_variables_with_zero_wasm() {
        let toml = r##"
manifest_version = 1
id = "rust-snips"
name = "Rust Snippets"
version = "1.0.0"
description = "Declarative Rust & global snippets"

[[snippet]]
extensions = ["rs"]
prefix = "tmod"
body = "#[cfg(test)]\nmod ${1:${TM_FILENAME_BASE}}_tests {\n    use super::*;\n\n    $0\n}"
description = "Unit test module"

[[snippet]]
extensions = ["*"]
prefix = "todo"
body = "// TODO($1): $0"
"##;
        let manifest = PluginManifest::parse_v1(toml).unwrap();
        assert_eq!(manifest.snippets.len(), 2);
        assert!(manifest.module_entries().is_empty());

        let reg = SnippetRegistry::new(&manifest.snippets);
        let items = reg.completions_for(Path::new("src/parser.rs"), "rs");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].label, "tmod");
        assert_eq!(items[0].detail.as_deref(), Some("Unit test module"));
        let Insert::Text(inserted) = &items[0].insert else {
            panic!("expected Insert::Text");
        };
        assert!(inserted.contains("mod parser_tests {"));
        // Caret lands at `$1` (`parser`).
        let stop = items[0].caret.unwrap();
        assert!(inserted[stop..].starts_with("parser_tests"));
    }
}
