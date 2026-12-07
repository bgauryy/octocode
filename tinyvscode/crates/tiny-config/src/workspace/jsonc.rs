//! VS Code-compatible `.code-workspace` (`JSONC`) parsing and serialization.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::{MAX_WORKSPACE_ROOTS, WorkspaceFolderSpec, WorkspaceSpec};

#[derive(Debug, Serialize, Deserialize)]
struct RawWorkspaceFile {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    folders: Vec<RawFolderEntry>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    settings: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RawFolderEntry {
    path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

impl WorkspaceSpec {
    /// Loads a `.code-workspace` (`JSONC`) file from disk.
    pub fn load_workspace_file(path: &Path) -> Result<Self> {
        let resolved = crate::store::canonical_or_clean(path);
        let text = std::fs::read_to_string(&resolved)
            .with_context(|| format!("could not read workspace {}", resolved.display()))?;
        let base_dir = resolved.parent().unwrap_or_else(|| Path::new("."));
        Self::parse_workspace_jsonc(base_dir, Some(resolved.clone()), &text)
            .with_context(|| format!("invalid workspace file {}", resolved.display()))
    }

    /// Parses `.code-workspace` `JSONC` content relative to `base_dir`.
    pub fn parse_workspace_jsonc(
        base_dir: &Path,
        file: Option<PathBuf>,
        text: &str,
    ) -> Result<Self> {
        let cleaned = strip_jsonc(text);
        let raw: RawWorkspaceFile = serde_json::from_str(&cleaned)?;
        if raw.folders.len() > MAX_WORKSPACE_ROOTS {
            bail!(
                "workspace defines {} folders (maximum is {MAX_WORKSPACE_ROOTS})",
                raw.folders.len()
            );
        }
        let mut folders = Vec::with_capacity(raw.folders.len());
        let mut seen = Vec::new();
        for entry in raw.folders {
            let candidate = Path::new(&entry.path);
            let full = if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                base_dir.join(candidate)
            };
            let clean = crate::store::canonical_or_clean(&full);
            let k = crate::store::key(&clean);
            if !seen.contains(&k) {
                seen.push(k);
                folders.push(WorkspaceFolderSpec {
                    path: clean,
                    name: entry.name,
                });
            }
        }
        Ok(Self::MultiRoot {
            file,
            name: raw.name,
            folders,
        })
    }

    /// Writes this workspace's folders as a `.code-workspace` file at `dest` and returns the bound spec.
    pub fn save_workspace_file(&self, dest: &Path) -> Result<Self> {
        if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        let clean_dest = crate::store::canonical_or_clean(dest);
        let base_dir = clean_dest.parent().unwrap_or_else(|| Path::new("."));
        let folders = self.roots();
        let raw_folders = folders
            .iter()
            .map(|f| {
                let rel = f.path.strip_prefix(base_dir).ok().map_or_else(
                    || f.path.to_string_lossy().into_owned(),
                    |sub| {
                        if sub.as_os_str().is_empty() {
                            ".".to_owned()
                        } else {
                            sub.to_string_lossy().into_owned()
                        }
                    },
                );
                RawFolderEntry {
                    path: rel,
                    name: f.name.clone(),
                }
            })
            .collect();
        let name = match self {
            Self::MultiRoot { name, .. } => name.clone(),
            Self::NoWorkspace | Self::SingleFolder(_) => None,
        };
        let doc = RawWorkspaceFile {
            name: name.clone(),
            folders: raw_folders,
            settings: serde_json::Map::new(),
        };
        let mut json = serde_json::to_string_pretty(&doc)?;
        json.push('\n');
        std::fs::write(&clean_dest, json)
            .with_context(|| format!("could not write {}", clean_dest.display()))?;
        Ok(Self::MultiRoot {
            file: Some(clean_dest),
            name,
            folders,
        })
    }
}

/// Strips `//` comments, `/* ... */` comments, and trailing commas outside JSON string literals.
pub fn strip_jsonc(input: &str) -> String {
    let mut no_comments = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escape = false;
    while let Some(ch) = chars.next() {
        if in_string {
            no_comments.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            no_comments.push(ch);
        } else if ch == '/' && chars.peek() == Some(&'/') {
            chars.next();
            for c in chars.by_ref() {
                if c == '\n' {
                    no_comments.push('\n');
                    break;
                }
            }
        } else if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            while let Some(c) = chars.next() {
                if c == '\n' {
                    no_comments.push('\n');
                } else if c == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
        } else {
            no_comments.push(ch);
        }
    }
    strip_trailing_commas(&no_comments)
}

fn strip_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escape = false;
    let mut idx = 0;
    while idx < bytes.len() {
        let ch = input[idx..].chars().next().unwrap_or('\0');
        let next_idx = idx + ch.len_utf8();
        if in_string {
            out.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
            out.push(ch);
        } else if ch == ',' {
            let rest = input[next_idx..].trim_start();
            if !rest.starts_with(']') && !rest.starts_with('}') {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
        idx = next_idx;
    }
    out
}
