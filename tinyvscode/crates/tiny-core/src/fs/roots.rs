//! Shared workspace-root table (`SingleFolder` and `MultiRoot`) for workspace bridges and chat
//! links, providing symlink-confined path resolution and workspace-relative formatting.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};

#[derive(Clone, Debug)]
pub struct RootEntry {
    pub path: PathBuf,
    pub real_path: PathBuf,
    pub name: String,
    pub restricted: bool,
}

impl RootEntry {
    pub fn new(path: PathBuf, name: String, restricted: bool) -> Result<Self> {
        let real_path = path
            .canonicalize()
            .with_context(|| format!("resolving {}", path.display()))?;
        Ok(Self {
            path,
            real_path,
            name,
            restricted,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct WorkspaceRoots {
    pub entries: Vec<RootEntry>,
    pub exclude_globs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ResolvedPath {
    /// Display path relative to the workspace (`<root_name>/<rel>` in multi-root, else `<rel>`).
    pub shown: String,
    /// Owning workspace root folder.
    pub root: PathBuf,
    /// Path relative to `root` (for `fs::write_file`).
    pub root_rel: PathBuf,
    /// Full path (`root.join(&root_rel)`).
    pub full: PathBuf,
}

impl ResolvedPath {
    pub fn as_tracked(&self) -> tiny_agent::changeset::TrackedPath<'_> {
        tiny_agent::changeset::TrackedPath {
            root: &self.root,
            root_rel: &self.root_rel,
            full: &self.full,
            shown: &self.shown,
        }
    }
}

impl WorkspaceRoots {
    pub fn from_single(root: &Path, restricted: bool) -> Result<Self> {
        let name = root
            .file_name()
            .map_or_else(|| "root".to_owned(), |s| s.to_string_lossy().into_owned());
        Ok(Self {
            entries: vec![RootEntry::new(root.to_path_buf(), name, restricted)?],
            exclude_globs: tiny_config::DEFAULT_EXCLUDE_GLOBS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        })
    }

    pub fn single(root: &Path, exclude_globs: Vec<String>) -> Self {
        let name = root
            .file_name()
            .map_or_else(|| "root".to_owned(), |s| s.to_string_lossy().into_owned());
        let entries = RootEntry::new(root.to_path_buf(), name, false)
            .map(|e| vec![e])
            .unwrap_or_default();
        Self {
            entries,
            exclude_globs,
        }
    }

    pub fn is_multi(&self) -> bool {
        self.entries.len() > 1
    }

    pub fn socket_roots(&self) -> Vec<PathBuf> {
        self.entries.iter().map(|e| e.path.clone()).collect()
    }

    /// Resolves a relative `MCP` path against the workspace's root(s), enforcing `fs::confined`
    /// and canonical symlink containment inside the matched root.
    pub fn resolve(&self, raw: &str) -> Result<ResolvedPath> {
        let Some(primary) = self.entries.first() else {
            bail!("no folder is open in this window");
        };
        let rel_path = Path::new(raw);
        if self.is_multi() {
            let mut comps = rel_path.components();
            if let Some(Component::Normal(first)) = comps.next() {
                let first_str = first.to_string_lossy();
                if let Some(entry) = self.entries.iter().find(|e| e.name == first_str) {
                    let remainder: PathBuf = comps.collect();
                    if remainder.as_os_str().is_empty() {
                        return Ok(ResolvedPath {
                            shown: entry.name.clone(),
                            root: entry.path.clone(),
                            root_rel: PathBuf::new(),
                            full: entry.path.clone(),
                        });
                    }
                    return confine_in_entry(entry, &remainder, true, raw);
                }
            }
        }
        confine_in_entry(primary, rel_path, self.is_multi(), raw)
    }

    /// The tool form of an absolute `raw` path inside one of the roots (its path or its real
    /// path, the deepest match winning): root-relative, `<root name>/…` in a multi-root window.
    /// `..` components and paths outside every root are refused.
    pub fn relative_of(&self, raw: &str) -> Result<String> {
        let path = Path::new(raw);
        if path.components().any(|c| c == Component::ParentDir) {
            bail!("{raw} leaves the folder");
        }
        let mut best: Option<(&RootEntry, &Path, usize)> = None;
        for entry in &self.entries {
            for root in [&entry.path, &entry.real_path] {
                if let Ok(rest) = path.strip_prefix(root)
                    && best.is_none_or(|(.., depth)| root.as_os_str().len() > depth)
                {
                    best = Some((entry, rest, root.as_os_str().len()));
                }
            }
        }
        let canonical;
        if best.is_none() {
            // `/var/…` for `/private/var/…`: compare the real path of the deepest existing part.
            canonical = real_form(path);
            if let Some(real) = canonical.as_deref() {
                best = self.entries.iter().find_map(|entry| {
                    let rest = real.strip_prefix(&entry.real_path).ok()?;
                    Some((entry, rest, entry.real_path.as_os_str().len()))
                });
            }
        }
        let Some((entry, rest, _)) = best else {
            bail!("{raw} is outside the open folder; give a path inside it");
        };
        let rest = rest.to_string_lossy().replace('\\', "/");
        Ok(if self.is_multi() {
            format!("{}/{rest}", entry.name)
                .trim_end_matches('/')
                .to_owned()
        } else {
            rest
        })
    }

    /// Formats an absolute `full` path back into its workspace-relative display form.
    pub fn relative_shown(&self, full: &Path) -> Option<String> {
        let multi = self.is_multi();
        let mut best: Option<(&RootEntry, &Path)> = None;
        for entry in &self.entries {
            if let Ok(rel) = full.strip_prefix(&entry.path)
                && best.is_none_or(|(prev, _)| {
                    entry.path.as_os_str().len() > prev.path.as_os_str().len()
                })
            {
                best = Some((entry, rel));
            } else if let Ok(rel) = full.strip_prefix(&entry.real_path)
                && best.is_none_or(|(prev, _)| {
                    entry.real_path.as_os_str().len() > prev.real_path.as_os_str().len()
                })
            {
                best = Some((entry, rel));
            }
        }
        let (entry, rel) = best?;
        if multi {
            if rel.as_os_str().is_empty() {
                Some(entry.name.clone())
            } else {
                Some(format!("{}/{}", entry.name, rel.to_string_lossy()))
            }
        } else {
            Some(rel.to_string_lossy().into_owned())
        }
    }
}

/// `path` with its deepest existing ancestor replaced by that ancestor's real path.
fn real_form(path: &Path) -> Option<PathBuf> {
    let mut existing = path;
    let mut tail = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            let mut out = real;
            out.extend(tail.iter().rev());
            return Some(out);
        }
        tail.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

fn confine_in_entry(
    entry: &RootEntry,
    root_rel: &Path,
    multi: bool,
    raw_label: &str,
) -> Result<ResolvedPath> {
    let full = super::confined(&entry.path, root_rel)?;
    if let Ok(real) = full.canonicalize()
        && !real.starts_with(&entry.real_path)
    {
        bail!("{raw_label} is a link to outside the open folder");
    }
    let shown = if multi {
        format!("{}/{}", entry.name, root_rel.to_string_lossy())
    } else {
        root_rel.to_string_lossy().into_owned()
    };
    Ok(ResolvedPath {
        shown,
        root: entry.path.clone(),
        root_rel: root_rel.to_path_buf(),
        full,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_paths_map_to_the_deepest_root_and_name_it_in_a_multi_root_window() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let single = WorkspaceRoots::single(a.path(), Vec::new());
        let inside = a.path().join("src/lib.rs");
        assert_eq!(
            single.relative_of(&inside.to_string_lossy()).unwrap(),
            "src/lib.rs"
        );
        assert_eq!(single.relative_of(&a.path().to_string_lossy()).unwrap(), "");
        let escape = format!("{}/../x", a.path().display());
        assert!(
            single
                .relative_of(&escape)
                .unwrap_err()
                .to_string()
                .contains("leaves")
        );
        let outside = b.path().join("x").to_string_lossy().into_owned();
        assert!(
            single
                .relative_of(&outside)
                .unwrap_err()
                .to_string()
                .contains("outside")
        );
        let multi = WorkspaceRoots {
            entries: vec![
                RootEntry::new(a.path().to_owned(), "app".into(), false).unwrap(),
                RootEntry::new(b.path().to_owned(), "lib".into(), false).unwrap(),
            ],
            exclude_globs: Vec::new(),
        };
        assert_eq!(multi.relative_of(&outside).unwrap(), "lib/x");
        let resolved = multi
            .resolve(&multi.relative_of(&outside).unwrap())
            .unwrap();
        assert_eq!(resolved.root, b.path());
    }
}
