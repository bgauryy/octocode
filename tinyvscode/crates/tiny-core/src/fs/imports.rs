//! Built-in relative import & link rewriting on file rename/move (`update_imports_on_rename = true`).
//! Covers JS/TS (`import`/`export`/`require`), CSS (`@import`/`url()`), HTML (`src`/`href`) and Markdown links.

use std::path::{Component, Path, PathBuf};

const CODE_EXTS: &[&str] = &["ts", "tsx", "js", "jsx", "mjs", "cjs"];
const ALL_IMPORTER_EXTS: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "css", "scss", "html", "htm", "md", "mdx", "vue",
    "svelte",
];

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn relative_path_from(from_dir: &Path, to_file: &Path) -> Option<String> {
    let from = normalize_lexical(from_dir);
    let to = normalize_lexical(to_file);
    let from_comps: Vec<_> = from.components().collect();
    let to_comps: Vec<_> = to.components().collect();
    let common = from_comps
        .iter()
        .zip(to_comps.iter())
        .take_while(|(a, b)| a == b)
        .count();
    if common == 0 {
        return None;
    }
    let mut rel = String::new();
    let ups = from_comps.len() - common;
    if ups == 0 {
        rel.push_str("./");
    } else {
        for _ in 0..ups {
            rel.push_str("../");
        }
    }
    for (idx, comp) in to_comps[common..].iter().enumerate() {
        if idx > 0 {
            rel.push('/');
        }
        rel.push_str(&comp.as_os_str().to_string_lossy());
    }
    Some(rel)
}

fn matches_moved_target(resolved: &Path, old_path: &Path) -> (bool, bool) {
    if resolved == old_path {
        return (true, true);
    }
    if let Some(ext) = old_path.extension().and_then(|e| e.to_str())
        && CODE_EXTS.iter().any(|c| c.eq_ignore_ascii_case(ext))
    {
        let stem_path = old_path.with_extension("");
        if resolved == stem_path {
            return (true, false);
        }
    }
    (false, false)
}

/// Rewrites relative `./` and `../` specifiers in `content` (located at `importer_old`, moving to
/// `importer_new`) when a workspace file/directory moves from `old_target` to `new_target`.
pub fn rewrite_imports_in_text(
    content: &str,
    importer_old: &Path,
    importer_new: &Path,
    old_target: &Path,
    new_target: &Path,
) -> Option<String> {
    let old_dir = importer_old.parent()?;
    let new_dir = importer_new.parent()?;
    let mut out = String::with_capacity(content.len());
    let bytes = content.as_bytes();
    let mut i = 0usize;
    let mut changed = false;

    while i < bytes.len() {
        // Match quoted relative specifiers `"./..."`, `'./...'`, `"../..."`, `'../...'`
        // or Markdown link `](./...)` / `](../...)`.
        let Some(ch) = content[i..].chars().next() else {
            break;
        };
        let delim = match bytes[i] {
            b'"' | b'\'' => Some((bytes[i] as char, bytes[i] as char, 1usize)),
            b']' if bytes.get(i + 1) == Some(&b'(') => Some(('(', ')', 2usize)),
            _ => None,
        };
        let Some((_open_ch, close_ch, prefix_len)) = delim else {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        };
        let spec_start = i + prefix_len;
        let rest = &content[spec_start..];
        let Some(end_rel) = rest.find([close_ch, '\n']) else {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        };
        if rest.as_bytes().get(end_rel).copied() != Some(close_ch as u8) {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let raw_spec = &rest[..end_rel];
        let (path_part, suffix_anchor) = match raw_spec.find(['#', '?']) {
            Some(at) => (&raw_spec[..at], &raw_spec[at..]),
            None => (raw_spec, ""),
        };
        if (path_part.starts_with("./") || path_part.starts_with("../")) && !path_part.contains(' ')
        {
            let resolved = normalize_lexical(&old_dir.join(path_part));
            let target_after =
                if resolved == old_target || matches_moved_target(&resolved, old_target).0 {
                    let (_, keep_ext) = matches_moved_target(&resolved, old_target);
                    Some((
                        if keep_ext {
                            new_target.to_path_buf()
                        } else {
                            new_target.with_extension("")
                        },
                        true,
                    ))
                } else if let Ok(inside) = resolved.strip_prefix(old_target) {
                    Some((new_target.join(inside), true))
                } else if importer_old != importer_new {
                    // The importer file itself moved: update its existing relative links!
                    Some((resolved, true))
                } else {
                    None
                };
            if let Some((dest, _)) = target_after
                && let Some(new_rel) = relative_path_from(new_dir, &dest)
            {
                let rebuilt = format!("{new_rel}{suffix_anchor}");
                if rebuilt != raw_spec {
                    changed = true;
                }
                out.push_str(&content[i..spec_start]);
                out.push_str(&rebuilt);
                out.push(close_ch);
                i = spec_start + end_rel + close_ch.len_utf8();
                continue;
            }
        }
        out.push_str(&content[i..=spec_start + end_rel]);
        i = spec_start + end_rel + 1;
    }
    changed.then_some(out)
}

/// Scans workspace files under `roots` and returns `(file_path, updated_text)` for every file
/// whose relative imports/links change when `old_path` moves to `new_path`.
pub fn collect_workspace_import_updates(
    roots: &[PathBuf],
    exclude_globs: &[String],
    old_path: &Path,
    new_path: &Path,
) -> Vec<(PathBuf, String)> {
    let mut updates = Vec::new();
    for root in roots {
        let Ok(rel_files) = tiny_search::files_filtered(root, exclude_globs) else {
            continue;
        };
        for rel in rel_files {
            let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !ALL_IMPORTER_EXTS
                .iter()
                .any(|k| k.eq_ignore_ascii_case(ext))
            {
                continue;
            }
            let full = root.join(&rel);
            let importer_old = if full == new_path {
                old_path.to_path_buf()
            } else if let Ok(sub) = full.strip_prefix(new_path) {
                old_path.join(sub)
            } else {
                full.clone()
            };
            let Ok(text) = std::fs::read_to_string(&full) else {
                continue;
            };
            if let Some(rewritten) =
                rewrite_imports_in_text(&text, &importer_old, &full, old_path, new_path)
            {
                updates.push((full, rewritten));
            }
        }
    }
    updates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_ts_and_markdown_relative_imports_on_file_move() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src/ui")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();

        let old_util = root.join("src/helpers.ts");
        let new_util = root.join("src/ui/helpers.ts");
        std::fs::write(&new_util, "export const fmt = () => 'ok';\n").unwrap();
        std::fs::write(
            root.join("src/index.ts"),
            "import { fmt } from \"./helpers\";\n",
        )
        .unwrap();
        std::fs::write(
            root.join("docs/guide.md"),
            "See [Helpers](../src/helpers.ts#L1) for details.\n",
        )
        .unwrap();

        let updates =
            collect_workspace_import_updates(&[root.to_path_buf()], &[], &old_util, &new_util);
        assert_eq!(updates.len(), 2);
        let ts_up = updates
            .iter()
            .find(|(p, _)| p.ends_with("src/index.ts"))
            .unwrap();
        assert_eq!(ts_up.1, "import { fmt } from \"./ui/helpers\";\n");
        let md_up = updates
            .iter()
            .find(|(p, _)| p.ends_with("docs/guide.md"))
            .unwrap();
        assert_eq!(
            md_up.1,
            "See [Helpers](../src/ui/helpers.ts#L1) for details.\n"
        );
    }
}
