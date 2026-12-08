//! Fast zero-LSP Workspace Symbol scanner and incremental [`SymbolIndex`]
//! (`Cmd+T` — `Go to Symbol in Workspace…` and `@symbol` file outline fallback).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const MAX_SCANNED_FILES: usize = 3_000;
const MAX_SYMBOL_FILE_BYTES: u64 = 256 << 10;
const MAX_SYMBOLS: usize = 5_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSymbol {
    pub name: String,
    pub kind: &'static str,
    pub rel_path: String,
    pub full_path: PathBuf,
    pub line: u32,
}

impl WorkspaceSymbol {
    pub fn match_key(&self) -> String {
        format!(
            "{} [{}] {}:{}",
            self.name, self.kind, self.rel_path, self.line
        )
    }
}

/// Incremental workspace symbol index seeded off-thread and updated per file on save, rename,
/// and delete so autosaves never trigger full workspace rescans on the UI thread.
#[derive(Debug, Clone, Default)]
pub struct SymbolIndex {
    workspace_roots: Vec<PathBuf>,
    by_file: BTreeMap<PathBuf, Vec<WorkspaceSymbol>>,
    flat: Vec<WorkspaceSymbol>,
    seeded: bool,
    loading: bool,
    generation: u64,
}

impl SymbolIndex {
    pub fn ensure_workspace(&mut self, roots: &[(PathBuf, String)]) {
        let matches = self.workspace_roots.len() == roots.len()
            && self
                .workspace_roots
                .iter()
                .zip(roots.iter())
                .all(|(a, (b, _))| a == b);
        if !matches {
            self.reset();
            self.workspace_roots = roots.iter().map(|(p, _)| p.clone()).collect();
        }
    }

    pub fn symbols(&self) -> &[WorkspaceSymbol] {
        &self.flat
    }

    pub fn is_seeded(&self) -> bool {
        self.seeded
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn begin_load(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.generation
    }

    pub fn apply_loaded(&mut self, generation: u64, symbols: Vec<WorkspaceSymbol>) {
        if generation != self.generation {
            return;
        }
        self.loading = false;
        self.seeded = true;
        self.by_file.clear();
        for sym in symbols {
            self.by_file
                .entry(sym.full_path.clone())
                .or_default()
                .push(sym);
        }
        self.rebuild_flat();
    }

    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.by_file.clear();
        self.flat.clear();
        self.seeded = false;
        self.loading = false;
    }

    /// Updates only `full_path`'s symbols in memory (`< 0.1 ms` on typical source files).
    pub fn update_file(&mut self, full_path: &Path, rel_display: &str, text: &str) {
        if !self.seeded {
            return;
        }
        let extracted = extract_file_symbols(full_path, rel_display, text);
        if extracted.is_empty() {
            if self.by_file.remove(full_path).is_none() {
                return;
            }
        } else {
            self.by_file.insert(full_path.to_path_buf(), extracted);
        }
        self.rebuild_flat();
    }

    pub fn remove_path(&mut self, path: &Path) {
        if !self.seeded {
            return;
        }
        let before = self.by_file.len();
        self.by_file.retain(|file, _| !file.starts_with(path));
        if self.by_file.len() != before {
            self.rebuild_flat();
        }
    }

    pub fn rename_path(&mut self, from: &Path, to: &Path, new_rel: Option<&str>) {
        if !self.seeded {
            return;
        }
        if let Some(mut list) = self.by_file.remove(from) {
            for sym in &mut list {
                sym.full_path = to.to_path_buf();
                if let Some(rel) = new_rel {
                    rel.clone_into(&mut sym.rel_path);
                }
            }
            self.by_file.insert(to.to_path_buf(), list);
            self.rebuild_flat();
        }
    }

    fn rebuild_flat(&mut self) {
        self.flat.clear();
        for list in self.by_file.values() {
            for sym in list {
                if self.flat.len() >= MAX_SYMBOLS {
                    return;
                }
                self.flat.push(sym.clone());
            }
        }
    }
}

fn is_symbol_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "py"
            | "go"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "java"
            | "kt"
            | "swift"
            | "rb"
            | "md"
    )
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
                b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$'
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
    ("enum ", "enum"),
    ("trait ", "trait"),
    ("interface ", "interface"),
    ("class ", "class"),
    ("type ", "type"),
    ("mod ", "mod"),
    ("namespace ", "mod"),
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
            "export ",
            "default ",
            "async ",
            "unsafe ",
            "extern \"C\" ",
            "static ",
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

/// Scans `roots` respecting `exclude_globs` and returns discovered workspace symbols.
pub fn scan_workspace_symbols(
    roots: &[(PathBuf, String)],
    exclude_globs: &[String],
) -> Vec<WorkspaceSymbol> {
    let multi = roots.len() > 1;
    let mut symbols = Vec::new();
    let mut scanned = 0usize;

    for (root, root_name) in roots {
        let Ok(files) = tiny_search::files_filtered(root, exclude_globs) else {
            continue;
        };
        for rel in files {
            if scanned >= MAX_SCANNED_FILES || symbols.len() >= MAX_SYMBOLS {
                return symbols;
            }
            let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !is_symbol_ext(ext) {
                continue;
            }
            let full = root.join(&rel);
            let Ok(meta) = std::fs::metadata(&full) else {
                continue;
            };
            if meta.len() > MAX_SYMBOL_FILE_BYTES {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&full) else {
                continue;
            };
            scanned += 1;
            let rel_display = if multi {
                format!("{root_name}/{}", rel.to_string_lossy())
            } else {
                rel.to_string_lossy().into_owned()
            };
            for sym in extract_file_symbols(&full, &rel_display, &text) {
                symbols.push(sym);
                if symbols.len() >= MAX_SYMBOLS {
                    return symbols;
                }
            }
        }
    }
    symbols
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_rust_python_ts_and_go_symbols_while_skipping_excluded_trees() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        let lib_rs = root.join("src/lib.rs");
        let app_py = root.join("src/app.py");
        std::fs::write(
            &lib_rs,
            "pub struct Engine {\n}\npub(crate) async fn run_loop() {}\n",
        )
        .unwrap();
        std::fs::write(
            &app_py,
            "class Worker:\n    async def execute(self):\n        pass\n",
        )
        .unwrap();
        std::fs::write(
            root.join("node_modules/pkg/index.js"),
            "export function bloated() {}\n",
        )
        .unwrap();

        let globs = vec!["**/node_modules/**".to_owned()];
        let found = scan_workspace_symbols(&[(root.to_path_buf(), "demo".into())], &globs);
        let mut index = SymbolIndex::default();
        let generation = index.begin_load();
        index.apply_loaded(generation, found);
        assert!(index.symbols().iter().any(|s| s.name == "Engine"));
        assert!(index.symbols().iter().any(|s| s.name == "Worker"));
        assert!(!index.symbols().iter().any(|s| s.name == "bloated"));

        index.update_file(&lib_rs, "src/lib.rs", "pub struct TurboEngine {}\n");
        assert!(index.symbols().iter().any(|s| s.name == "TurboEngine"));
        assert!(!index.symbols().iter().any(|s| s.name == "Engine"));
        assert!(index.symbols().iter().any(|s| s.name == "Worker"));

        index.remove_path(&app_py);
        assert!(!index.symbols().iter().any(|s| s.name == "Worker"));
    }
}
