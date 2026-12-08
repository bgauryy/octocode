//! Multi-language symbol extraction and bounded parallel workspace symbol scanning.

use std::path::{Component, Path, PathBuf};

use super::{MAX_SYMBOLS, SymbolScanMeta, WorkspaceSymbol};

pub(super) const MAX_SCANNED_FILES: usize = 20_000;
const MAX_SYMBOL_FILE_BYTES: u64 = 256 << 10;
const PARALLEL_THRESHOLD: usize = 128;
const SCAN_THREADS: usize = 4;

pub(super) fn is_symbol_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "ts"
            | "tsx"
            | "mts"
            | "cts"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "py"
            | "pyi"
            | "go"
            | "c"
            | "h"
            | "cc"
            | "cpp"
            | "cxx"
            | "hh"
            | "hpp"
            | "hxx"
            | "m"
            | "mm"
            | "cs"
            | "java"
            | "kt"
            | "kts"
            | "scala"
            | "swift"
            | "rb"
            | "php"
            | "lua"
            | "zig"
            | "ex"
            | "exs"
            | "hs"
            | "dart"
            | "sh"
            | "bash"
            | "zsh"
            | "sql"
            | "proto"
            | "graphql"
            | "gql"
            | "svelte"
            | "vue"
            | "astro"
            | "md"
    )
}

fn has_hidden_dir_component(rel: &Path) -> bool {
    let mut components = rel.components().peekable();
    while let Some(comp) = components.next() {
        if components.peek().is_none() {
            break;
        }
        if let Component::Normal(name) = comp
            && name.to_str().is_some_and(|s| s.starts_with('.'))
        {
            return true;
        }
    }
    false
}

fn ident_prefix(rest: &str) -> Option<&str> {
    let trimmed = rest.trim_start();
    let after_recv = if trimmed.starts_with('(')
        && let Some(close) = trimmed.find(')')
    {
        trimmed[close + 1..].trim_start()
    } else {
        trimmed
    };
    let len = after_recv
        .bytes()
        .enumerate()
        .take_while(|(i, b)| {
            if *i == 0 {
                b.is_ascii_alphabetic() || *b == b'_' || *b == b'$'
            } else {
                b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$' || *b == b'.'
            }
        })
        .count();
    (len >= 2).then(|| &after_recv[..len])
}

const SYMBOL_PREFIXES: &[(&str, &str)] = &[
    ("fn ", "fn"),
    ("function ", "fn"),
    ("def ", "def"),
    ("func ", "func"),
    ("struct ", "struct"),
    ("record ", "struct"),
    ("enum ", "enum"),
    ("trait ", "trait"),
    ("protocol ", "trait"),
    ("defprotocol ", "trait"),
    ("interface ", "interface"),
    ("class ", "class"),
    ("actor ", "class"),
    ("object ", "class"),
    ("type ", "type"),
    ("mod ", "mod"),
    ("defmodule ", "mod"),
    ("namespace ", "mod"),
    ("extension ", "ext"),
    ("message ", "message"),
    ("service ", "service"),
];

/// Extracts `(kind, symbol_name)` from one source line if it declares a named symbol.
pub fn extract_line_symbol(line: &str, is_markdown: bool) -> Option<(&'static str, String)> {
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("/*") {
        return None;
    }
    if is_markdown {
        let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
        if (1..=3).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
            let heading = trimmed[hashes + 1..].trim();
            if !heading.is_empty() {
                return Some(("heading", heading.to_owned()));
            }
        }
        return None;
    }
    let mut s = trimmed;
    loop {
        if let Some(rest) = s.strip_prefix("pub(")
            && let Some(close) = rest.find(')')
        {
            s = rest[close + 1..].trim_start();
            continue;
        }
        let mut stripped = false;
        for kw in [
            "pub ",
            "public ",
            "private ",
            "protected ",
            "internal ",
            "local ",
            "export ",
            "default ",
            "async ",
            "unsafe ",
            "extern \"C\" ",
            "static ",
            "final ",
            "sealed ",
            "open ",
            "data ",
            "abstract ",
        ] {
            if let Some(rest) = s.strip_prefix(kw) {
                s = rest.trim_start();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    for &(kw, kind) in SYMBOL_PREFIXES {
        if let Some(rest) = s.strip_prefix(kw)
            && let Some(name) = ident_prefix(rest)
        {
            return Some((kind, name.to_owned()));
        }
    }
    None
}

/// Extracts all symbols declared inside `text` for `full_path` (used by incremental save updates
/// and Quick Open `@symbol` document outline).
pub fn extract_file_symbols(
    full_path: &Path,
    rel_display: &str,
    text: &str,
) -> Vec<WorkspaceSymbol> {
    let ext = full_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if !is_symbol_ext(ext) {
        return Vec::new();
    }
    let is_md = ext.eq_ignore_ascii_case("md");
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if let Some((kind, name)) = extract_line_symbol(line, is_md) {
            out.push(WorkspaceSymbol {
                name,
                kind,
                rel_path: rel_display.to_owned(),
                full_path: full_path.to_path_buf(),
                line: u32::try_from(idx + 1).unwrap_or(1),
            });
            if out.len() >= MAX_SYMBOLS {
                break;
            }
        }
    }
    out
}

fn read_and_extract(full: &Path, rel_display: &str) -> Option<Vec<WorkspaceSymbol>> {
    let meta = std::fs::metadata(full).ok()?;
    if meta.len() > MAX_SYMBOL_FILE_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(full).ok()?;
    Some(extract_file_symbols(full, rel_display, &text))
}

/// Scans `roots` respecting `exclude_globs`, prioritizing source code before Markdown files,
/// skipping hidden dot-directories, and reporting scan/truncation metadata.
pub fn scan_workspace_symbols_with_meta(
    roots: &[(PathBuf, String)],
    exclude_globs: &[String],
) -> (Vec<WorkspaceSymbol>, SymbolScanMeta) {
    let multi = roots.len() > 1;
    let mut code_candidates: Vec<(PathBuf, String)> = Vec::new();
    let mut md_candidates: Vec<(PathBuf, String)> = Vec::new();

    for (root, root_name) in roots {
        let Ok(files) = tiny_search::files_filtered(root, exclude_globs) else {
            continue;
        };
        for rel in files {
            if has_hidden_dir_component(&rel) {
                continue;
            }
            let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !is_symbol_ext(ext) {
                continue;
            }
            let full = root.join(&rel);
            let rel_display = if multi {
                format!("{root_name}/{}", rel.to_string_lossy())
            } else {
                rel.to_string_lossy().into_owned()
            };
            if ext.eq_ignore_ascii_case("md") {
                md_candidates.push((full, rel_display));
            } else {
                code_candidates.push((full, rel_display));
            }
        }
    }

    code_candidates.extend(md_candidates);
    let total_candidates = code_candidates.len();
    let unread_from_file_cap = total_candidates.saturating_sub(MAX_SCANNED_FILES);
    code_candidates.truncate(MAX_SCANNED_FILES);

    let per_file: Vec<Option<Vec<WorkspaceSymbol>>> = if code_candidates.len() < PARALLEL_THRESHOLD
    {
        code_candidates
            .iter()
            .map(|(full, rel)| read_and_extract(full, rel))
            .collect()
    } else {
        let chunk_size = code_candidates.len().div_ceil(SCAN_THREADS).max(1);
        std::thread::scope(|s| {
            let handles: Vec<_> = code_candidates
                .chunks(chunk_size)
                .map(|chunk| {
                    s.spawn(move || {
                        chunk
                            .iter()
                            .map(|(full, rel)| read_and_extract(full, rel))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect()
        })
    };

    let mut symbols = Vec::new();
    let mut scanned_files = 0usize;
    let mut unconsumed_after_symbol_cap = 0usize;
    let mut symbol_cap_hit = false;

    for (idx, maybe_syms) in per_file.into_iter().enumerate() {
        let Some(file_syms) = maybe_syms else {
            continue;
        };
        scanned_files += 1;
        for sym in file_syms {
            if symbols.len() >= MAX_SYMBOLS {
                symbol_cap_hit = true;
                unconsumed_after_symbol_cap = code_candidates.len().saturating_sub(idx + 1);
                break;
            }
            symbols.push(sym);
        }
        if symbol_cap_hit {
            break;
        }
    }

    let meta = SymbolScanMeta {
        scanned_files,
        unread_files: unread_from_file_cap + unconsumed_after_symbol_cap,
        symbol_cap_hit,
    };
    (symbols, meta)
}
