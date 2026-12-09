//! Fast zero-LSP Workspace Symbol scanner and incremental [`SymbolIndex`]
//! (`Cmd+T` / `#` — `Go to Symbol in Workspace…` and `@symbol` file outline fallback).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod scan;

pub use scan::symbols_cache::{FileStamp, ScanCacheStats, SymbolIndexCache};
pub use scan::{
    extract_file_symbols, extract_line_symbol, scan_workspace_symbols_cached,
    scan_workspace_symbols_filtered, scan_workspace_symbols_with_meta,
};

pub const MAX_SYMBOLS: usize = 30_000;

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

/// Coverage and truncation disclosure metadata for a workspace symbol scan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SymbolScanMeta {
    pub scanned_files: usize,
    pub unread_files: usize,
    pub symbol_cap_hit: bool,
}

impl SymbolScanMeta {
    pub fn truncated(&self) -> bool {
        self.unread_files > 0 || self.symbol_cap_hit
    }
}

/// Incremental workspace symbol index seeded off-thread and updated per file on save, rename,
/// and delete so autosaves never trigger full workspace rescans on the UI thread.
#[derive(Debug, Clone, Default)]
pub struct SymbolIndex {
    workspace_roots: Vec<PathBuf>,
    by_file: BTreeMap<PathBuf, Vec<WorkspaceSymbol>>,
    flat: Vec<WorkspaceSymbol>,
    meta: SymbolScanMeta,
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

    pub fn meta(&self) -> SymbolScanMeta {
        self.meta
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

    pub fn apply_loaded(
        &mut self,
        generation: u64,
        symbols: Vec<WorkspaceSymbol>,
        meta: SymbolScanMeta,
    ) {
        if generation != self.generation {
            return;
        }
        self.loading = false;
        self.seeded = true;
        self.meta = meta;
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
        self.meta = SymbolScanMeta::default();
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
                    self.meta.symbol_cap_hit = true;
                    return;
                }
                self.flat.push(sym.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_code_before_markdown_and_skips_excluded_and_hidden_dirs() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(root.join(".cursor/rules")).unwrap();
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
        std::fs::write(root.join("docs/guide.md"), "# Architecture\n").unwrap();
        std::fs::write(root.join(".cursor/rules/secret.md"), "# HiddenRule\n").unwrap();
        std::fs::write(
            root.join("node_modules/pkg/index.js"),
            "export function bloated() {}\n",
        )
        .unwrap();

        let globs = vec!["**/node_modules/**".to_owned()];
        let (found, meta) =
            scan_workspace_symbols_with_meta(&[(root.to_path_buf(), "demo".into())], &globs);
        assert!(!meta.truncated());
        assert_eq!(meta.scanned_files, 3);
        // Code symbols come before Markdown headings during scan order.
        assert_ne!(found[0].kind, "heading");
        assert!(found.iter().any(|s| s.name == "Architecture"));
        assert!(!found.iter().any(|s| s.name == "HiddenRule"));

        let mut index = SymbolIndex::default();
        let generation = index.begin_load();
        index.apply_loaded(generation, found, meta);
        assert!(index.symbols().iter().any(|s| s.name == "Engine"));
        assert!(index.symbols().iter().any(|s| s.name == "Worker"));
        assert!(!index.symbols().iter().any(|s| s.name == "bloated"));

        index.update_file(&lib_rs, "src/lib.rs", "pub struct TurboEngine {}\n");
        assert!(index.symbols().iter().any(|s| s.name == "TurboEngine"));
        assert!(!index.symbols().iter().any(|s| s.name == "Engine"));

        index.remove_path(&app_py);
        assert!(!index.symbols().iter().any(|s| s.name == "Worker"));
    }
}
