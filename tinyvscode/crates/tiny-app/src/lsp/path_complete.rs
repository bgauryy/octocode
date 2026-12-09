//! Built-in zero-server relative Path Intellisense (`./` and `../`) for JS/TS, CSS, HTML,
//! Markdown and JSON files. Replaces the heavy Path Intellisense extension natively.

use std::path::Path;

use crate::lsp::text::byte_at;
use tiny_core::lsp::{Completion, Completions, Insert};

const MAX_PATH_ITEMS: usize = 64;
const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".venv",
    "venv",
    ".next",
    "dist",
    ".cache",
    "__pycache__",
];

pub fn supports_path_intellisense(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "js" | "jsx"
            | "ts"
            | "tsx"
            | "mjs"
            | "cjs"
            | "css"
            | "scss"
            | "less"
            | "html"
            | "htm"
            | "md"
            | "mdx"
            | "json"
            | "vue"
            | "svelte"
    )
}

/// Extracts `(segment_start_char, dir_prefix, partial_name)` when `caret_char` sits inside a
/// relative `./` or `../` specifier on the current line (inside quotes or Markdown `](...)`).
pub fn extract_relative_path_context(
    text: &str,
    caret_char: usize,
) -> Option<(usize, String, String)> {
    let caret_byte = byte_at(text, caret_char);
    let before = &text[..caret_byte];
    let line_start_byte = before.rfind('\n').map_or(0, |n| n + 1);
    let line_before = &before[line_start_byte..];

    // Look for the most recent unclosed quote (`"`, `'`, `` ` ``) or Markdown link `](` on this line.
    let spec_start_in_line = find_open_specifier(line_before)?;
    let raw_spec = &line_before[spec_start_in_line..];
    if !(raw_spec.starts_with("./")
        || raw_spec.starts_with("../")
        || raw_spec == "."
        || raw_spec == "..")
    {
        return None;
    }
    let slash_pos = raw_spec.rfind('/')?;
    let dir_prefix = raw_spec[..=slash_pos].to_owned();
    let partial = raw_spec[slash_pos + 1..].to_owned();
    let partial_chars = partial.chars().count();
    let seg_start_char = caret_char.saturating_sub(partial_chars);
    Some((seg_start_char, dir_prefix, partial))
}

fn find_open_specifier(line_before: &str) -> Option<usize> {
    // Check Markdown `[label](./path` first when `](` has no closing `)`.
    if let Some(md_open) = line_before.rfind("](") {
        let after = &line_before[md_open + 2..];
        if !after.contains(')') && !after.contains(' ') {
            return Some(md_open + 2);
        }
    }
    // Check CSS `url(./path` without quotes.
    if let Some(url_open) = line_before.rfind("url(") {
        let after = &line_before[url_open + 4..];
        if !after.contains(')') && !after.starts_with('"') && !after.starts_with('\'') {
            return Some(url_open + 4);
        }
    }
    // Check string literal quotes `"`, `'`, `` ` ``.
    for quote in ['"', '\'', '`'] {
        let count = line_before.chars().filter(|&c| c == quote).count();
        if count % 2 == 1
            && let Some(pos) = line_before.rfind(quote)
        {
            return Some(pos + 1);
        }
    }
    None
}

/// The last directory listed for a completion, so typing inside a path reads it once rather than
/// on every key; read again after [`DirCache::FRESH`].
#[derive(Debug, Default)]
pub struct DirCache {
    dir: std::path::PathBuf,
    read_at: Option<std::time::Instant>,
    /// Names, and whether each is a directory.
    entries: Vec<(String, bool)>,
}

impl DirCache {
    const FRESH: std::time::Duration = std::time::Duration::from_secs(2);

    fn entries(&mut self, dir: &Path) -> Option<&[(String, bool)]> {
        let fresh = self.dir == dir && self.read_at.is_some_and(|at| at.elapsed() < Self::FRESH);
        if !fresh {
            self.entries = std::fs::read_dir(dir)
                .ok()?
                .flatten()
                .filter_map(|e| {
                    let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
                    Some((e.file_name().into_string().ok()?, is_dir))
                })
                .collect();
            dir.clone_into(&mut self.dir);
            self.read_at = Some(std::time::Instant::now());
        }
        Some(&self.entries)
    }
}

/// Completes sibling files and subdirectories for a relative specifier relative to `file_path`.
pub fn complete_relative_paths(
    file_path: &Path,
    text: &str,
    caret_char: usize,
    cache: &mut DirCache,
) -> Option<(usize, String, Completions)> {
    let ext = file_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if !supports_path_intellisense(ext) {
        return None;
    }
    let (seg_start, dir_prefix, partial) = extract_relative_path_context(text, caret_char)?;
    let base_dir = file_path.parent()?.join(&dir_prefix);
    let entries = cache.entries(&base_dir)?;
    let self_name = (dir_prefix == "./")
        .then(|| file_path.file_name().and_then(|n| n.to_str()))
        .flatten();
    let strip_code_ext = matches!(
        ext.to_ascii_lowercase().as_str(),
        "ts" | "tsx" | "js" | "jsx"
    );

    let mut items: Vec<Completion> = Vec::new();
    for (name, is_dir) in entries {
        let (name, is_dir) = (name.clone(), *is_dir);
        if items.len() >= MAX_PATH_ITEMS {
            break;
        }
        if name.starts_with('.') || Some(name.as_str()) == self_name {
            continue;
        }
        if is_dir && IGNORED_DIRS.contains(&name.as_str()) {
            continue;
        }
        let insert = if is_dir {
            format!("{name}/")
        } else if strip_code_ext {
            strip_ts_js_ext(&name)
        } else {
            name.clone()
        };
        let label = if is_dir { format!("{name}/") } else { name };
        let mut item = Completion::new(label);
        // LSP CompletionItemKind: 17 = File, 19 = Folder.
        item.kind = Some(if is_dir { 19 } else { 17 });
        item.detail = Some(if is_dir {
            "folder".to_owned()
        } else {
            "file".to_owned()
        });
        item.insert = Insert::Text(insert);
        items.push(item);
    }
    items.sort_by(|a, b| a.label.cmp(&b.label));
    (!items.is_empty()).then_some((
        seg_start,
        partial,
        Completions {
            incomplete: false,
            items,
        },
    ))
}

fn strip_ts_js_ext(name: &str) -> String {
    for suffix in [".tsx", ".ts", ".jsx", ".js"] {
        if let Some(stem) = name.strip_suffix(suffix)
            && !Path::new(stem)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("d"))
        {
            return stem.to_owned();
        }
    }
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_intellisense_completes_ts_css_and_markdown_relative_imports() {
        let dir = tempfile::TempDir::new().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(src.join("components")).unwrap();
        std::fs::create_dir_all(src.join("node_modules/Hidden")).unwrap();
        std::fs::write(src.join("index.ts"), "").unwrap();
        std::fs::write(src.join("utils.ts"), "export const x = 1;\n").unwrap();
        std::fs::write(src.join("styles.css"), "body {}\n").unwrap();

        let ts_code = "import { x } from \"./u";
        let (start, prefix, comps) = complete_relative_paths(
            &src.join("index.ts"),
            ts_code,
            ts_code.chars().count(),
            &mut DirCache::default(),
        )
        .unwrap();
        assert_eq!(prefix, "u");
        assert_eq!(start, ts_code.chars().count() - 1);
        let labels: Vec<&str> = comps.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, vec!["components/", "styles.css", "utils.ts"]);
        let utils = comps.items.iter().find(|i| i.label == "utils.ts").unwrap();
        assert_eq!(utils.insert, Insert::Text("utils".to_owned()));

        let md_code = "See [Architecture](./components/";
        let md_file = src.join("README.md");
        std::fs::write(src.join("components/Button.tsx"), "").unwrap();
        let (_, md_prefix, md_comps) = complete_relative_paths(
            &md_file,
            md_code,
            md_code.chars().count(),
            &mut DirCache::default(),
        )
        .unwrap();
        assert_eq!(md_prefix, "");
        assert_eq!(md_comps.items[0].label, "Button.tsx");
        assert_eq!(
            md_comps.items[0].insert,
            Insert::Text("Button.tsx".to_owned())
        );
    }
}
