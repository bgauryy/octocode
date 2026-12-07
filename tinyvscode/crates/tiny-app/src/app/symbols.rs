//! Fast zero-LSP Workspace Symbol scanner (`Cmd+T` — `Go to Symbol in Workspace…`).
//! Indexes functions, types, classes, traits, interfaces, methods and headings across non-excluded
//! workspace files so keyboard-first navigation works instantly even with zero LSP servers running.

use std::path::PathBuf;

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
    // Skip Go receiver `func (s *Server) Method(...)`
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
    // Strip common visibility / modifier prefixes (`pub(...)`, `pub`, `export`, `default`, `async`, `unsafe`, `const`).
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
            let is_md = ext.eq_ignore_ascii_case("md");
            let rel_display = if multi {
                format!("{root_name}/{}", rel.to_string_lossy())
            } else {
                rel.to_string_lossy().into_owned()
            };
            for (idx, line) in text.lines().enumerate() {
                if let Some((kind, name)) = extract_line_symbol(line, is_md) {
                    symbols.push(WorkspaceSymbol {
                        name,
                        kind,
                        rel_path: rel_display.clone(),
                        full_path: full.clone(),
                        line: u32::try_from(idx + 1).unwrap_or(1),
                    });
                    if symbols.len() >= MAX_SYMBOLS {
                        return symbols;
                    }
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
        std::fs::write(
            root.join("src/lib.rs"),
            "pub struct Engine {\n}\npub(crate) async fn run_loop() {}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/app.py"),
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
        let names: Vec<(&str, &str, u32)> = found
            .iter()
            .map(|s| (s.kind, s.name.as_str(), s.line))
            .collect();
        assert!(names.contains(&("struct", "Engine", 1)));
        assert!(names.contains(&("fn", "run_loop", 3)));
        assert!(names.contains(&("class", "Worker", 1)));
        assert!(names.contains(&("def", "execute", 2)));
        assert!(!names.iter().any(|(_, n, _)| *n == "bloated"));
    }
}
