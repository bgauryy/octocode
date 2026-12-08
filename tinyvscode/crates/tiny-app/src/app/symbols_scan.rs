//! Multi-language symbol extraction and bounded parallel workspace symbol scanning.

#[path = "symbols_cache.rs"]
pub(crate) mod symbols_cache;

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use self::symbols_cache::{CachedSymbols, FileStamp, ScanCacheStats, SymbolIndexCache, file_stamp};
use super::{MAX_SYMBOLS, SymbolScanMeta, WorkspaceSymbol};

pub(super) const MAX_SCANNED_FILES: usize = 20_000;
const MAX_QUERY_SCANNED_FILES: usize = 150_000;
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

pub(super) fn has_hidden_dir_component(rel: &Path) -> bool {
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
    extract_compact_symbols(full_path, text)
        .iter()
        .map(|(line, kind, name)| WorkspaceSymbol {
            name: name.clone(),
            kind,
            rel_path: rel_display.to_owned(),
            full_path: full_path.to_path_buf(),
            line: *line,
        })
        .collect()
}

fn extract_compact_symbols(full_path: &Path, text: &str) -> CachedSymbols {
    let ext = full_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if !is_symbol_ext(ext) {
        return Arc::from([]);
    }
    let is_md = ext.eq_ignore_ascii_case("md");
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if let Some((kind, name)) = extract_line_symbol(line, is_md) {
            out.push((u32::try_from(idx + 1).unwrap_or(1), kind, name));
            if out.len() >= MAX_SYMBOLS {
                break;
            }
        }
    }
    Arc::from(out)
}

fn map_bounded_parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < PARALLEL_THRESHOLD {
        return items.iter().map(&f).collect();
    }
    let chunk_size = items.len().div_ceil(SCAN_THREADS).max(1);
    let f_ref = &f;
    std::thread::scope(|s| {
        let handles: Vec<_> = items
            .chunks(chunk_size)
            .map(|chunk| s.spawn(move || chunk.iter().map(f_ref).collect::<Vec<_>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    })
}

fn stat_candidate(path: &Path) -> Option<FileStamp> {
    let stamp = file_stamp(path)?;
    (stamp.byte_len <= MAX_SYMBOL_FILE_BYTES).then_some(stamp)
}

fn read_and_extract_compact(full: &Path) -> Option<CachedSymbols> {
    let text = std::fs::read_to_string(full).ok()?;
    Some(extract_compact_symbols(full, &text))
}

fn assemble_symbols(
    candidates: &[(PathBuf, String)],
    per_file: Vec<Option<CachedSymbols>>,
    needle: Option<&str>,
    unread_from_file_cap: usize,
) -> (Vec<WorkspaceSymbol>, SymbolScanMeta) {
    let mut symbols = Vec::new();
    let mut scanned_files = 0usize;
    let mut unconsumed_after_symbol_cap = 0usize;
    let mut symbol_cap_hit = false;

    for (idx, maybe_syms) in per_file.into_iter().enumerate() {
        let Some(file_syms) = maybe_syms else {
            continue;
        };
        scanned_files += 1;
        let (full, rel) = &candidates[idx];
        let rel_matches = needle.is_some_and(|q| rel.to_ascii_lowercase().contains(q));
        for (line, kind, name) in file_syms.as_ref() {
            if let Some(q) = needle
                && !rel_matches
                && !name.to_ascii_lowercase().contains(q)
            {
                continue;
            }
            if symbols.len() >= MAX_SYMBOLS {
                symbol_cap_hit = true;
                unconsumed_after_symbol_cap = candidates.len().saturating_sub(idx + 1);
                break;
            }
            symbols.push(WorkspaceSymbol {
                name: name.clone(),
                kind,
                rel_path: rel.clone(),
                full_path: full.clone(),
                line: *line,
            });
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

/// Scans `roots` respecting `exclude_globs`, consulting `cache` keyed by `(mtime_ns, byte_len)`
/// and returning exact cache hit / disk read counters.
pub(crate) fn scan_workspace_symbols_cached(
    roots: &[(PathBuf, String)],
    exclude_globs: &[String],
    needle: Option<&str>,
    cache: &SymbolIndexCache,
) -> (Vec<WorkspaceSymbol>, SymbolScanMeta, ScanCacheStats) {
    let needle = needle
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let file_cap = if needle.is_some() {
        MAX_QUERY_SCANNED_FILES
    } else {
        MAX_SCANNED_FILES
    };
    let all_candidates = cache.collect_candidates(roots, exclude_globs);
    let slice = all_candidates.as_slice();
    let total_candidates = slice.len();
    let unread_from_file_cap = total_candidates.saturating_sub(file_cap);
    let candidates = &slice[..total_candidates.min(file_cap)];

    let stamps = map_bounded_parallel(candidates, |(full, _)| stat_candidate(full));
    let (mut per_file, misses, cache_hits) = cache.lookup_batch(candidates, &stamps);
    let disk_reads = misses.len();
    if !misses.is_empty() {
        let fetched = map_bounded_parallel(&misses, |&(idx, stamp)| {
            (idx, stamp, read_and_extract_compact(&candidates[idx].0))
        });
        let mut to_insert = Vec::with_capacity(fetched.len());
        for (idx, stamp, maybe_syms) in fetched {
            if let Some(syms) = maybe_syms {
                to_insert.push((candidates[idx].0.clone(), stamp, Arc::clone(&syms)));
                per_file[idx] = Some(syms);
            }
        }
        cache.insert_batch(to_insert);
    }

    let (symbols, meta) = assemble_symbols(
        candidates,
        per_file,
        needle.as_deref(),
        unread_from_file_cap,
    );
    (
        symbols,
        meta,
        ScanCacheStats {
            cache_hits,
            disk_reads,
        },
    )
}

/// Scans `roots` respecting `exclude_globs`, prioritizing source code before Markdown files,
/// skipping hidden dot-directories, and reporting scan/truncation metadata.
pub fn scan_workspace_symbols_with_meta(
    roots: &[(PathBuf, String)],
    exclude_globs: &[String],
) -> (Vec<WorkspaceSymbol>, SymbolScanMeta) {
    scan_workspace_symbols_filtered(roots, exclude_globs, None)
}

/// Like [`scan_workspace_symbols_with_meta`], optionally filtering by `needle` (ASCII lowercase)
/// during extraction so targeted symbol queries never hit `MAX_SYMBOLS` on unrelated files.
pub fn scan_workspace_symbols_filtered(
    roots: &[(PathBuf, String)],
    exclude_globs: &[String],
    needle: Option<&str>,
) -> (Vec<WorkspaceSymbol>, SymbolScanMeta) {
    let (symbols, meta, _stats) =
        scan_workspace_symbols_cached(roots, exclude_globs, needle, SymbolIndexCache::global());
    (symbols, meta)
}
